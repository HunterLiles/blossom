pub mod assets;
mod gpu_timer;
mod presentation;

use std::{
    collections::BTreeMap,
    error::Error,
    sync::Arc,
    time::{Duration, Instant},
};

use vulkano::{
    Version, VulkanLibrary,
    buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, ClearColorImageInfo, CommandBufferUsage, CopyBufferToImageInfo,
        PrimaryAutoCommandBuffer, PrimaryCommandBufferAbstract,
        allocator::StandardCommandBufferAllocator,
    },
    descriptor_set::{
        DescriptorSet, WriteDescriptorSet,
        allocator::StandardDescriptorSetAllocator,
        layout::{
            DescriptorSetLayout, DescriptorSetLayoutBinding, DescriptorSetLayoutCreateInfo,
            DescriptorType,
        },
    },
    device::{
        Device, DeviceCreateInfo, DeviceExtensions, DeviceFeatures, QueueCreateInfo, QueueFlags,
    },
    format::{Format, FormatFeatures},
    image::{
        Image, ImageCreateInfo, ImageUsage,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::ImageView,
    },
    instance::{
        Instance, InstanceCreateInfo,
        debug::{
            DebugUtilsMessageSeverity, DebugUtilsMessageType, DebugUtilsMessenger,
            DebugUtilsMessengerCallback, DebugUtilsMessengerCreateInfo,
        },
    },
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter, StandardMemoryAllocator},
    pipeline::{
        ComputePipeline, Pipeline, PipelineBindPoint, PipelineLayout,
        PipelineShaderStageCreateInfo, compute::ComputePipelineCreateInfo,
        layout::PipelineLayoutCreateInfo,
    },
    shader::{ShaderModule, ShaderModuleCreateInfo, ShaderStages, spirv::bytes_to_words},
    swapchain::Surface,
    sync::GpuFuture,
};
use winit::{dpi::PhysicalSize, event_loop::ActiveEventLoop, window::Window};

use assets::RgbaImage;
use gpu_timer::GpuTimer;
use presentation::Presentation;
pub use vulkano::swapchain::PresentMode;

pub type Extent = [u32; 2];
pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy)]
pub enum BufferType {
    Uniform,
    Storage,
}

#[derive(Clone, Copy)]
pub enum ImageFormat {
    Rgba8,
    Rgba16f,
    Rgba32f,
}

pub struct BufferBinding {
    pub binding: u32,
    pub bytes: u64,
    pub kind: BufferType,
}

#[derive(Clone, Copy)]
pub struct TextureBinding<'a> {
    pub binding: u32,
    pub image: &'a RgbaImage,
    pub srgb: bool,
    pub linear_filter: bool,
}

pub struct TextureArray<'a> {
    pub binding: u32,
    pub sampler_binding: u32,
    pub capacity: u32,
    /// Each entry is an image and its sRGB flag.
    pub images: &'a [(&'a RgbaImage, bool)],
}

pub struct Config {
    pub title: String,
    pub window_size: Extent,
    pub output_binding: u32,
    pub output_format: ImageFormat,
    pub present_mode: PresentMode,
    pub device_index: usize,
    pub validation: bool,
    pub buffers: Vec<BufferBinding>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            title: "Compute renderer".into(),
            window_size: [1280, 720],
            output_binding: 0,
            output_format: ImageFormat::Rgba8,
            present_mode: PresentMode::Fifo,
            device_index: 0,
            validation: false,
            buffers: Vec::new(),
        }
    }
}

pub struct Kernel(Arc<ComputePipeline>);

pub struct FrameTiming {
    pub cpu: Duration,
    pub gpu: Option<Duration>,
}

type Commands = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;
type Buffers = BTreeMap<u32, Subbuffer<[u8]>>;

struct RenderTarget {
    image: Arc<Image>,
    descriptors: Arc<DescriptorSet>,
    needs_clear: bool,
}

pub struct Engine {
    presentation: Presentation,
    window: Arc<Window>,
    device: Arc<Device>,
    memory_allocator: Arc<StandardMemoryAllocator>,
    command_allocator: Arc<StandardCommandBufferAllocator>,
    descriptor_allocator: Arc<StandardDescriptorSetAllocator>,
    pipeline_layout: Arc<PipelineLayout>,
    buffers: Buffers,
    resource_writes: Vec<WriteDescriptorSet>,
    target: Option<RenderTarget>,
    output_binding: u32,
    output_format: Format,
    gpu_timer: Option<GpuTimer>,
    _debug: Option<DebugUtilsMessenger>,
}

impl Engine {
    pub fn new(event_loop: &ActiveEventLoop, config: Config) -> Result<Self> {
        Self::with_textures(event_loop, config, &[])
    }

    pub fn with_textures(
        event_loop: &ActiveEventLoop,
        config: Config,
        textures: &[(u32, RgbaImage)],
    ) -> Result<Self> {
        let textures: Vec<_> = textures
            .iter()
            .map(|(binding, image)| TextureBinding {
                binding: *binding,
                image,
                srgb: true,
                linear_filter: false,
            })
            .collect();

        Self::with_texture_bindings(event_loop, config, &textures)
    }

    pub fn with_texture_bindings(
        event_loop: &ActiveEventLoop,
        config: Config,
        textures: &[TextureBinding<'_>],
    ) -> Result<Self> {
        Self::create(event_loop, config, textures, None)
    }

    pub fn with_texture_array(
        event_loop: &ActiveEventLoop,
        config: Config,
        textures: TextureArray<'_>,
    ) -> Result<Self> {
        if textures.images.is_empty() || textures.images.len() > textures.capacity as usize {
            return Err("Texture list must fit the shader's texture array".into());
        }
        Self::create(event_loop, config, &[], Some(textures))
    }

    fn create(
        event_loop: &ActiveEventLoop,
        config: Config,
        textures: &[TextureBinding<'_>],
        texture_array: Option<TextureArray<'_>>,
    ) -> Result<Self> {
        if config.window_size.contains(&0) {
            return Err("Window dimensions must be nonzero".into());
        }

        let library = VulkanLibrary::new()?;
        let mut extensions = Surface::required_extensions(event_loop)?;
        let mut layers = Vec::new();
        if config.validation {
            const LAYER: &str = "VK_LAYER_KHRONOS_validation";
            if !library
                .layer_properties()?
                .any(|layer| layer.name() == LAYER)
            {
                return Err("Install VK_LAYER_KHRONOS_validation to enable validation".into());
            }
            layers.push(LAYER.to_owned());
            extensions.ext_debug_utils = true;
        }

        let instance = Instance::new(
            library,
            InstanceCreateInfo {
                application_name: Some(config.title.clone()),
                enabled_extensions: extensions,
                enabled_layers: layers,
                ..Default::default()
            },
        )?;
        let debug = if config.validation {
            let callback = unsafe {
                DebugUtilsMessengerCallback::new(|_, _, data| eprintln!("Vulkan: {}", data.message))
            };
            Some(DebugUtilsMessenger::new(
                instance.clone(),
                DebugUtilsMessengerCreateInfo {
                    message_severity: DebugUtilsMessageSeverity::WARNING
                        | DebugUtilsMessageSeverity::ERROR,
                    message_type: DebugUtilsMessageType::GENERAL
                        | DebugUtilsMessageType::VALIDATION
                        | DebugUtilsMessageType::PERFORMANCE,
                    ..DebugUtilsMessengerCreateInfo::user_callback(callback)
                },
            )?)
        } else {
            None
        };

        let [width, height] = config.window_size;
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title(config.title)
                    .with_inner_size(PhysicalSize::new(width, height)),
            )?,
        );
        let surface = Surface::from_window(instance.clone(), window.clone())?;
        let physical = instance
            .enumerate_physical_devices()?
            .nth(config.device_index)
            .ok_or("Vulkan device index is out of range")?;
        if physical.api_version() < Version::V1_3 {
            return Err("Vulkan 1.3 is required".into());
        }
        if !physical.supported_features().scalar_block_layout {
            return Err("The Vulkan device must support scalarBlockLayout".into());
        }
        if texture_array.is_some()
            && !physical
                .supported_features()
                .shader_sampled_image_array_dynamic_indexing
        {
            return Err("The Vulkan device must support sampled texture array indexing".into());
        }
        if !physical.supported_extensions().khr_swapchain {
            return Err("The Vulkan device must support swapchains".into());
        }

        let queue_flags = QueueFlags::GRAPHICS | QueueFlags::COMPUTE;
        let mut queue_family_index = None;
        for (index, properties) in physical.queue_family_properties().iter().enumerate() {
            if properties.queue_flags.contains(queue_flags)
                && physical.surface_support(index as u32, &surface)?
            {
                queue_family_index = Some(index as u32);
                break;
            }
        }
        let queue_family_index = queue_family_index
            .ok_or("A queue supporting compute, blits and presentation is required")?;
        let (device, mut queues) = Device::new(
            physical.clone(),
            DeviceCreateInfo {
                enabled_extensions: DeviceExtensions {
                    khr_swapchain: true,
                    ..DeviceExtensions::empty()
                },
                enabled_features: DeviceFeatures {
                    scalar_block_layout: true,
                    shader_sampled_image_array_dynamic_indexing: texture_array.is_some(),
                    maintenance4: physical.supported_features().maintenance4,
                    ..DeviceFeatures::empty()
                },
                queue_create_infos: vec![QueueCreateInfo {
                    queue_family_index,
                    ..Default::default()
                }],
                ..Default::default()
            },
        )?;
        let queue = queues
            .next()
            .ok_or("Vulkan did not create the requested queue")?;

        let format = match config.output_format {
            ImageFormat::Rgba8 => Format::R8G8B8A8_UNORM,
            ImageFormat::Rgba16f => Format::R16G16B16A16_SFLOAT,
            ImageFormat::Rgba32f => Format::R32G32B32A32_SFLOAT,
        };
        let output_features =
            FormatFeatures::STORAGE_IMAGE | FormatFeatures::BLIT_SRC | FormatFeatures::TRANSFER_DST;
        if !physical
            .format_properties(format)?
            .optimal_tiling_features
            .contains(output_features)
        {
            return Err(
                "The output format must support storage images, clearing and blitting".into(),
            );
        }
        let memory_allocator = Arc::new(StandardMemoryAllocator::new_default(device.clone()));
        let descriptor_allocator = Arc::new(StandardDescriptorSetAllocator::new(
            device.clone(),
            Default::default(),
        ));
        let command_allocator = Arc::new(StandardCommandBufferAllocator::new(
            device.clone(),
            Default::default(),
        ));

        let mut bindings = BTreeMap::new();
        bindings.insert(
            config.output_binding,
            compute_binding(DescriptorType::StorageImage),
        );
        let mut buffers = BTreeMap::new();
        for binding in config.buffers {
            let properties = physical.properties();
            let (ty, usage, max_range) = match binding.kind {
                BufferType::Uniform => (
                    DescriptorType::UniformBuffer,
                    BufferUsage::UNIFORM_BUFFER,
                    properties.max_uniform_buffer_range,
                ),
                BufferType::Storage => (
                    DescriptorType::StorageBuffer,
                    BufferUsage::STORAGE_BUFFER,
                    properties.max_storage_buffer_range,
                ),
            };

            if bindings
                .insert(binding.binding, compute_binding(ty))
                .is_some()
            {
                return Err("Descriptor bindings must be unique".into());
            }
            if binding.bytes == 0 || binding.bytes > max_range.into() {
                return Err("Buffer size is outside the device's supported range".into());
            }

            let buffer = Buffer::new_slice::<u8>(
                memory_allocator.clone(),
                BufferCreateInfo {
                    usage,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::HOST_SEQUENTIAL_WRITE
                        | MemoryTypeFilter::PREFER_DEVICE,
                    ..Default::default()
                },
                binding.bytes,
            )?;
            buffer.write()?.fill(0);
            buffers.insert(binding.binding, buffer);
        }

        let mut resource_writes: Vec<_> = buffers
            .iter()
            .map(|(&binding, buffer)| WriteDescriptorSet::buffer(binding, buffer.clone()))
            .collect();
        if !textures.is_empty() || texture_array.is_some() {
            let linear_sampler = || {
                Sampler::new(
                    device.clone(),
                    SamplerCreateInfo {
                        mag_filter: Filter::Linear,
                        min_filter: Filter::Linear,
                        address_mode: [SamplerAddressMode::ClampToEdge; 3],
                        ..Default::default()
                    },
                )
            };
            let mut upload = AutoCommandBufferBuilder::primary(
                command_allocator.clone(),
                queue_family_index,
                CommandBufferUsage::OneTimeSubmit,
            )?;
            for texture in textures {
                let descriptor_type = if texture.linear_filter {
                    DescriptorType::CombinedImageSampler
                } else {
                    DescriptorType::SampledImage
                };

                let binding = texture.binding;
                if bindings
                    .insert(binding, compute_binding(descriptor_type))
                    .is_some()
                {
                    return Err("Descriptor bindings must be unique".into());
                }

                let view = record_texture_upload(
                    &memory_allocator,
                    &mut upload,
                    texture.image,
                    texture.srgb,
                )?;
                let write = if texture.linear_filter {
                    WriteDescriptorSet::image_view_sampler(binding, view, linear_sampler()?)
                } else {
                    WriteDescriptorSet::image_view(binding, view)
                };
                resource_writes.push(write);
            }
            if let Some(array) = texture_array {
                let mut layout = compute_binding(DescriptorType::SampledImage);
                layout.descriptor_count = array.capacity;
                if bindings.insert(array.binding, layout).is_some()
                    || bindings
                        .insert(
                            array.sampler_binding,
                            compute_binding(DescriptorType::Sampler),
                        )
                        .is_some()
                {
                    return Err("Descriptor bindings must be unique".into());
                }

                let mut views = array
                    .images
                    .iter()
                    .map(|&(image, srgb)| {
                        record_texture_upload(&memory_allocator, &mut upload, image, srgb)
                    })
                    .collect::<Result<Vec<_>>>()?;
                views.resize(array.capacity as usize, views[0].clone());
                resource_writes.push(WriteDescriptorSet::image_view_array(
                    array.binding,
                    0,
                    views,
                ));
                resource_writes.push(WriteDescriptorSet::sampler(
                    array.sampler_binding,
                    linear_sampler()?,
                ));
            }

            upload
                .build()?
                .execute(queue.clone())?
                .then_signal_fence_and_flush()?
                .wait(None)?;
        }

        let layout = DescriptorSetLayout::new(
            device.clone(),
            DescriptorSetLayoutCreateInfo {
                bindings,
                ..Default::default()
            },
        )?;
        let pipeline_layout = PipelineLayout::new(
            device.clone(),
            PipelineLayoutCreateInfo {
                set_layouts: vec![layout],
                ..Default::default()
            },
        )?;
        Ok(Self {
            presentation: Presentation::new(queue, surface, config.present_mode),
            window,
            device,
            memory_allocator,
            command_allocator,
            descriptor_allocator,
            pipeline_layout,
            buffers,
            resource_writes,
            target: None,
            output_binding: config.output_binding,
            output_format: format,
            gpu_timer: None,
            _debug: debug,
        })
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn device_name(&self) -> &str {
        &self.device.physical_device().properties().device_name
    }

    pub fn enable_gpu_timing(&mut self) -> Result<()> {
        if self.gpu_timer.is_none() {
            self.gpu_timer = GpuTimer::new(&self.device, self.presentation.queue_family_index())?;
        }
        Ok(())
    }

    /// # Safety
    /// The module must contain valid SPIR-V for Vulkan.
    pub unsafe fn load_compute(&self, spirv: &[u8], entry: &str) -> Result<Kernel> {
        let words = bytes_to_words(spirv)?;
        let module =
            unsafe { ShaderModule::new(self.device.clone(), ShaderModuleCreateInfo::new(&words)) }?;
        let entry = module
            .entry_point(entry)
            .ok_or("Compute entry point was not found")?;
        let stage = PipelineShaderStageCreateInfo::new(entry);
        let pipeline = ComputePipeline::new(
            self.device.clone(),
            None,
            ComputePipelineCreateInfo::stage_layout(stage, self.pipeline_layout.clone()),
        )?;
        Ok(Kernel(pipeline))
    }

    pub fn render(&mut self, record: impl FnOnce(&mut Frame<'_>) -> Result<()>) -> Result<()> {
        self.render_measured(record).map(drop)
    }

    pub fn render_measured(
        &mut self,
        record: impl FnOnce(&mut Frame<'_>) -> Result<()>,
    ) -> Result<Option<FrameTiming>> {
        let window_size = self.window.inner_size().into();
        let Some(extent) = self.presentation.prepare(window_size)? else {
            return Ok(None);
        };

        let gpu = self
            .gpu_timer
            .as_mut()
            .map(GpuTimer::read)
            .transpose()?
            .flatten();
        let cpu_start = Instant::now();
        if self
            .target
            .as_ref()
            .is_none_or(|target| target.image.extent()[..2] != extent)
        {
            check_extent(&self.device, extent)?;
            self.target = Some(RenderTarget::new(
                &self.memory_allocator,
                &self.descriptor_allocator,
                self.pipeline_layout.set_layouts()[0].clone(),
                &self.resource_writes,
                self.output_binding,
                self.output_format,
                extent,
            )?);
        }
        let target = self.target.as_mut().expect("Render target was created");

        let mut commands = AutoCommandBufferBuilder::primary(
            self.command_allocator.clone(),
            self.presentation.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;
        if target.needs_clear {
            commands.clear_color_image(ClearColorImageInfo {
                clear_value: [0.0, 0.0, 0.0, 1.0].into(),
                ..ClearColorImageInfo::image(target.image.clone())
            })?;
        }

        if let Some(timer) = &self.gpu_timer {
            timer.begin(&mut commands)?;
        }

        record(&mut Frame {
            commands: &mut commands,
            buffers: &self.buffers,
            descriptors: &target.descriptors,
            extent,
            dispatched: false,
        })?;

        if let Some(timer) = &self.gpu_timer {
            timer.end(&mut commands)?;
        }

        let record_time = cpu_start.elapsed();
        let Some(submit_time) = self.presentation.present(commands, target.image.clone())? else {
            return Ok(None);
        };

        target.needs_clear = false;
        if let Some(timer) = &mut self.gpu_timer {
            timer.submitted();
        }
        Ok(Some(FrameTiming {
            cpu: record_time + submit_time,
            gpu,
        }))
    }
}

pub struct Frame<'a> {
    commands: &'a mut Commands,
    buffers: &'a Buffers,
    descriptors: &'a Arc<DescriptorSet>,
    extent: Extent,
    dispatched: bool,
}

impl Frame<'_> {
    pub fn extent(&self) -> Extent {
        self.extent
    }

    pub fn read<T: bytemuck::Pod>(&self, binding: u32) -> Result<T> {
        if self.dispatched {
            return Err("Readback must precede the first dispatch of a frame".into());
        }

        let buffer = self
            .buffers
            .get(&binding)
            .ok_or("Readback binding is not configured")?;
        let mapped = buffer.read()?;
        let bytes = mapped
            .get(..size_of::<T>())
            .ok_or("Readback exceeds the buffer size")?;
        Ok(bytemuck::pod_read_unaligned(bytes))
    }

    pub fn upload(&mut self, binding: u32, bytes: &[u8], offset: usize) -> Result<()> {
        if self.dispatched {
            return Err("Upload must precede the first dispatch of a frame".into());
        }
        let buffer = self
            .buffers
            .get(&binding)
            .ok_or("Upload binding is not a configured buffer")?;
        let mut mapped = buffer.write()?;
        let end = offset
            .checked_add(bytes.len())
            .ok_or("Upload range overflowed")?;
        mapped
            .get_mut(offset..end)
            .ok_or("Upload exceeds the configured buffer size")?
            .copy_from_slice(bytes);
        Ok(())
    }

    /// # Safety
    /// The kernel's resource accesses must be valid for the frame's bindings, data and group counts.
    pub unsafe fn dispatch(&mut self, kernel: &Kernel, groups: [u32; 3]) -> Result<()> {
        if groups.contains(&0) {
            return Err("Dispatch group counts must be nonzero".into());
        }

        let pipeline = &kernel.0;
        if !Arc::ptr_eq(
            &pipeline.layout().set_layouts()[0],
            self.descriptors.layout(),
        ) {
            return Err("The kernel belongs to a different engine".into());
        }
        self.commands
            .bind_pipeline_compute(pipeline.clone())?
            .bind_descriptor_sets(
                PipelineBindPoint::Compute,
                pipeline.layout().clone(),
                0,
                self.descriptors.clone(),
            )?;
        unsafe { self.commands.dispatch(groups) }?;
        self.dispatched = true;
        Ok(())
    }

    /// # Safety
    /// The kernel's resource accesses must be valid for the frame's bindings, data and rounded-up
    /// workgroups. `local_size` must match the kernel's workgroup size, with a depth of one.
    pub unsafe fn dispatch_image(&mut self, kernel: &Kernel, local_size: Extent) -> Result<()> {
        if local_size.contains(&0) {
            return Err("Workgroup dimensions must be nonzero".into());
        }

        let [width, height] = self.extent;
        let [local_width, local_height] = local_size;
        unsafe {
            self.dispatch(
                kernel,
                [
                    width.div_ceil(local_width),
                    height.div_ceil(local_height),
                    1,
                ],
            )
        }
    }
}

impl RenderTarget {
    fn new(
        memory_allocator: &Arc<StandardMemoryAllocator>,
        descriptor_allocator: &Arc<StandardDescriptorSetAllocator>,
        layout: Arc<DescriptorSetLayout>,
        resource_writes: &[WriteDescriptorSet],
        output_binding: u32,
        format: Format,
        [width, height]: Extent,
    ) -> Result<Self> {
        let image = Image::new(
            memory_allocator.clone(),
            ImageCreateInfo {
                format,
                extent: [width, height, 1],
                usage: ImageUsage::STORAGE | ImageUsage::TRANSFER_SRC | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )?;
        let view = ImageView::new_default(image.clone())?;
        let writes = std::iter::once(WriteDescriptorSet::image_view(output_binding, view))
            .chain(resource_writes.iter().cloned());
        let descriptors = DescriptorSet::new(descriptor_allocator.clone(), layout, writes, [])?;
        Ok(Self {
            image,
            descriptors,
            needs_clear: true,
        })
    }
}

fn record_texture_upload(
    allocator: &Arc<StandardMemoryAllocator>,
    commands: &mut Commands,
    texture: &RgbaImage,
    srgb: bool,
) -> Result<Arc<ImageView>> {
    let [width, height] = texture.extent;
    let texel_count = u64::from(width) * u64::from(height);
    if texel_count == 0 || texel_count.checked_mul(4) != Some(texture.pixels.len() as u64) {
        return Err("Texture dimensions do not match the RGBA8 data".into());
    }

    let format = if srgb {
        Format::R8G8B8A8_SRGB
    } else {
        Format::R8G8B8A8_UNORM
    };
    let image = Image::new(
        allocator.clone(),
        ImageCreateInfo {
            format,
            extent: [width, height, 1],
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )?;
    let staging = Buffer::from_iter(
        allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_SRC,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        texture.pixels.iter().copied(),
    )?;
    commands.copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(staging, image.clone()))?;
    Ok(ImageView::new_default(image)?)
}

fn check_extent(device: &Device, size: Extent) -> Result<()> {
    let limit = device.physical_device().properties().max_image_dimension2_d;
    if size.into_iter().any(|axis| axis == 0 || axis > limit) {
        return Err("Render dimensions must be nonzero and fit the device's image limits".into());
    }
    Ok(())
}

fn compute_binding(ty: DescriptorType) -> DescriptorSetLayoutBinding {
    DescriptorSetLayoutBinding {
        stages: ShaderStages::COMPUTE,
        ..DescriptorSetLayoutBinding::descriptor_type(ty)
    }
}
