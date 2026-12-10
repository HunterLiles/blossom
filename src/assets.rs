use std::{
    fs, io,
    path::{Component, Path},
};

use glam::Vec3;
use stb_image::image::{LoadResult, load_from_memory_with_depth};

use crate::{Extent, Result};

pub struct RgbaImage {
    pub extent: Extent,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = fs::read(path).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Could not read {} ({error})", path.display()),
            )
        })?;
        if bytes.len() > i32::MAX as usize {
            return Err(format!("{} is too large for stb_image", path.display()).into());
        }

        match load_from_memory_with_depth(&bytes, 4, true) {
            LoadResult::ImageU8(image) => Ok(Self {
                extent: [image.width.try_into()?, image.height.try_into()?],
                pixels: image.data,
            }),
            LoadResult::Error(error) => {
                Err(format!("Could not decode {} ({error})", path.display()).into())
            }
            LoadResult::ImageF32(_) => {
                Err(format!("Expected RGBA8 data from {}", path.display()).into())
            }
        }
    }

    pub fn load_asset(name: &str) -> Result<Self> {
        let path = Path::new(name);
        if name.is_empty()
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(format!("Expected a texture path relative to assets/, got {name}").into());
        }
        Self::load(Path::new("assets").join(path))
    }

    pub fn bake_depth(&self, scale: f32) -> Self {
        let mut depth = self
            .pixels
            .chunks_exact(4)
            .map(|pixel| pixel[0])
            .collect::<Vec<_>>();
        smooth_depth(&mut depth, self.extent);
        taper_depth_edges(&mut depth, self.extent, [1.0; 2], scale);
        bake_relief(self.extent, &depth, [1.0; 2], scale)
    }
}

fn smooth_depth(depth: &mut [u8], extent: Extent) {
    const WEIGHTS: [u32; 5] = [1, 4, 6, 4, 1];
    const TOTAL_WEIGHT: u32 = 16 * 16;
    let [width, height] = extent.map(|axis| axis as usize);
    let mut horizontal = vec![0; depth.len()];

    for (row, filtered) in depth
        .chunks_exact(width)
        .zip(horizontal.chunks_exact_mut(width))
    {
        for (x, value) in filtered.iter_mut().enumerate() {
            *value = WEIGHTS
                .iter()
                .enumerate()
                .map(|(offset, &weight)| {
                    let column = (x + offset).saturating_sub(2).min(width - 1);
                    weight * u32::from(row[column])
                })
                .sum::<u32>();
        }
    }

    for (y, row) in depth.chunks_exact_mut(width).enumerate() {
        for (x, value) in row.iter_mut().enumerate() {
            let sum = WEIGHTS
                .iter()
                .enumerate()
                .map(|(offset, &weight)| {
                    let row = (y + offset).saturating_sub(2).min(height - 1);
                    weight * horizontal[row * width + x]
                })
                .sum::<u32>();
            *value = ((sum + TOTAL_WEIGHT / 2) / TOTAL_WEIGHT) as u8;
        }
    }
}

fn taper_depth_edges(depth: &mut [u8], extent: Extent, size: [f32; 2], relief_depth: f32) {
    if relief_depth == 0.0 {
        return;
    }

    let [width, height] = extent.map(|axis| axis as usize);
    let u_size = size[0] / width as f32;
    let v_size = size[1] / height as f32;
    let border = 1.25 * relief_depth;

    for (y, row) in depth.chunks_exact_mut(width).enumerate() {
        let v_edge = y.min(height - 1 - y) as f32 * v_size;
        for (x, texel) in row.iter_mut().enumerate() {
            let u_edge = x.min(width - 1 - x) as f32 * u_size;
            let t = (u_edge.min(v_edge) / border).min(1.0);
            let fade = t * t * (3.0 - 2.0 * t);
            *texel = (128.0 + (f32::from(*texel) - 128.0) * fade).round() as u8;
        }
    }
}

fn bake_relief(
    extent: Extent,
    depth: &[u8],
    surface_size: [f32; 2],
    relief_depth: f32,
) -> RgbaImage {
    let [width, height] = extent.map(|axis| axis as usize);
    let depth_at = |x, y| f32::from(depth[y * width + x]);
    let scale = relief_depth / 128.0;
    let u_scale = scale * width as f32 / surface_size[0];
    let v_scale = scale * height as f32 / surface_size[1];
    let mut pixels = Vec::with_capacity(depth.len() * 4);

    for y in 0..height {
        let top = y.saturating_sub(1);
        let bottom = (y + 1).min(height - 1);
        let v_step = (bottom - top).max(1) as f32;

        for x in 0..width {
            let left = x.saturating_sub(1);
            let right = (x + 1).min(width - 1);
            let u_step = (right - left).max(1) as f32;

            let du = (depth_at(right, y) - depth_at(left, y)) * u_scale / u_step;
            let dv = (depth_at(x, bottom) - depth_at(x, top)) * v_scale / v_step;
            let normal = Vec3::new(du, dv, 1.0).normalize();
            let rgb = normal
                .to_array()
                .map(|axis| (axis * 127.0 + 128.0).round() as u8);

            pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], depth[y * width + x]]);
        }
    }

    RgbaImage { extent, pixels }
}
