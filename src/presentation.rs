use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use vulkano::{
    Validated, VulkanError,
    command_buffer::BlitImageInfo,
    device::Queue,
    format::{Format, FormatFeatures},
    image::{Image, ImageUsage},
    swapchain::{
        ColorSpace, CompositeAlpha, PresentMode, Surface, SurfaceInfo, Swapchain,
        SwapchainCreateInfo, SwapchainPresentInfo, acquire_next_image,
    },
    sync::{
        self, GpuFuture,
        future::{FenceSignalFuture, SubmitAnyBuilder},
        semaphore::Semaphore,
    },
};

use crate::{Commands, Extent, Result};

pub(crate) struct Presentation {
    previous: Option<FenceSignalFuture<Box<dyn GpuFuture>>>,
    queue: Arc<Queue>,
    surface: Arc<Surface>,
    mode: PresentMode,
    swapchain: Option<Arc<Swapchain>>,
    images: Vec<Arc<Image>>,
    present_waits: Vec<Option<Arc<Semaphore>>>,
    old_present_wait: Option<Arc<Semaphore>>,
    window_size: Extent,
    dirty: bool,
}

impl Presentation {
    pub(crate) fn new(queue: Arc<Queue>, surface: Arc<Surface>, mode: PresentMode) -> Self {
        Self {
            previous: None,
            queue,
            surface,
            mode,
            swapchain: None,
            images: Vec::new(),
            present_waits: Vec::new(),
            old_present_wait: None,
            window_size: [0, 0],
            dirty: true,
        }
    }

    pub(crate) fn queue_family_index(&self) -> u32 {
        self.queue.queue_family_index()
    }

    pub(crate) fn prepare(&mut self, size: Extent) -> Result<Option<Extent>> {
        if size.contains(&0) {
            return Ok(None);
        }
        if let Some(previous) = self.previous.take() {
            previous.wait(None)?;
            self.old_present_wait = None;
        }
        if !self.dirty && self.window_size == size {
            return Ok(self.images.first().map(|image| {
                let [width, height, _] = image.extent();
                [width, height]
            }));
        }
        self.dirty = true;

        let device = self.queue.device();
        let physical = device.physical_device();
        let caps = physical.surface_capabilities(&self.surface, SurfaceInfo::default())?;
        let image_extent = caps.current_extent.unwrap_or_else(|| {
            std::array::from_fn(|axis| {
                size[axis].clamp(caps.min_image_extent[axis], caps.max_image_extent[axis])
            })
        });
        if image_extent.contains(&0) {
            return Ok(None);
        }
        if !caps
            .supported_usage_flags
            .contains(ImageUsage::TRANSFER_DST)
        {
            return Err("The window surface cannot receive a blitted image".into());
        }
        if !physical
            .surface_present_modes(&self.surface, SurfaceInfo::default())?
            .contains(&self.mode)
        {
            return Err("The requested present mode is unsupported".into());
        }

        let preferred = (Format::B8G8R8A8_SRGB, ColorSpace::SrgbNonLinear);
        let formats = physical.surface_formats(&self.surface, SurfaceInfo::default())?;
        let candidates = formats.iter().copied().map(|(format, space)| {
            if format == Format::UNDEFINED {
                (preferred.0, space)
            } else {
                (format, space)
            }
        });
        let mut chosen = None;
        for (format, space) in candidates {
            if physical
                .format_properties(format)?
                .optimal_tiling_features
                .contains(FormatFeatures::BLIT_DST)
            {
                chosen.get_or_insert((format, space));
                if (format, space) == preferred {
                    chosen = Some(preferred);
                    break;
                }
            }
        }
        let (image_format, image_color_space) =
            chosen.ok_or("No swapchain format supports blitting")?;
        let composite_alpha = [
            CompositeAlpha::Opaque,
            CompositeAlpha::PreMultiplied,
            CompositeAlpha::PostMultiplied,
            CompositeAlpha::Inherit,
        ]
        .into_iter()
        .find(|&alpha| caps.supported_composite_alpha.contains_enum(alpha))
        .ok_or("The window surface has no supported composite alpha mode")?;

        let min_image_count =
            (caps.min_image_count + 1).min(caps.max_image_count.unwrap_or(u32::MAX));
        let info = SwapchainCreateInfo {
            min_image_count,
            image_format,
            image_color_space,
            image_extent,
            image_usage: ImageUsage::TRANSFER_DST,
            pre_transform: caps.current_transform,
            composite_alpha,
            present_mode: self.mode,
            ..Default::default()
        };

        if self.swapchain.is_some() {
            self.queue.with(|mut queue| queue.wait_idle())?;
        }
        self.images.clear();
        self.present_waits.clear();
        self.old_present_wait = None;
        let next = match self.swapchain.take() {
            Some(old) => old.recreate(info),
            None => Swapchain::new(device.clone(), self.surface.clone(), info),
        };
        match next {
            Ok((swapchain, images)) => {
                self.swapchain = Some(swapchain);
                self.present_waits = vec![None; images.len()];
                self.images = images;
                self.window_size = size;
                self.dirty = false;
                Ok(Some(image_extent))
            }
            Err(Validated::Error(VulkanError::OutOfDate)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn present(
        &mut self,
        mut commands: Commands,
        source: Arc<Image>,
    ) -> Result<Option<Duration>> {
        let swapchain = self
            .swapchain
            .as_ref()
            .ok_or("Swapchain was not prepared")?;
        let (index, suboptimal, acquire) = match acquire_next_image(swapchain.clone(), None) {
            Ok(acquired) => acquired,
            Err(Validated::Error(VulkanError::OutOfDate)) => {
                self.dirty = true;
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };

        let cpu_start = Instant::now();
        self.dirty = true;
        let image = self.images[index as usize].clone();
        commands.blit_image(BlitImageInfo::images(source, image))?;
        let commands = commands.build()?;

        let signal = sync::now(self.queue.device().clone())
            .join(acquire)
            .then_execute(self.queue.clone(), commands)?
            .then_signal_semaphore();

        // Retain each present wait until the submission that reacquires its image completes.
        // Building the signal submission exposes its semaphore. The present future submits the wait.
        let SubmitAnyBuilder::SemaphoresWait(semaphores) = unsafe { signal.build_submission() }?
        else {
            unreachable!("a semaphore signal future always yields a semaphore wait");
        };
        self.old_present_wait = self.present_waits[index as usize].replace(semaphores[0].clone());

        let future = signal
            .then_swapchain_present(
                self.queue.clone(),
                SwapchainPresentInfo::swapchain_image_index(swapchain.clone(), index),
            )
            .boxed()
            .then_signal_fence_and_flush();

        match future {
            Ok(future) => {
                self.previous = Some(future);
                self.dirty = suboptimal;
                Ok(Some(cpu_start.elapsed()))
            }
            Err(Validated::Error(VulkanError::OutOfDate)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for Presentation {
    fn drop(&mut self) {
        if self.swapchain.is_some() {
            let _ = self.queue.with(|mut queue| queue.wait_idle());
        }
    }
}
