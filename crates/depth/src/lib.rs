//! Works out how near or far everything in a picture is, using Depth Anything V2 Small
//! on the CPU. It runs once per picture, so simplicity beats speed here.
mod model;

use candle_core::{DType, Device, Result, Tensor};
use image::{ImageBuffer, Luma, RgbImage, imageops::FilterType};
use std::path::Path;

/// Pinned so everyone gets the same file, checked by hash after downloading.
pub const MODEL_URL: &str = "https://huggingface.co/depth-anything/Depth-Anything-V2-Small-hf/resolve/5426e4f0f36572d16453bbda7a8389317b1bef99/model.safetensors";
pub const MODEL_SHA256: &str = "3152477ce0d8d6978d76b995120de97cb5b928701fd0f817769f59e249a16b70";
pub const MODEL_BYTES: u64 = 99_173_660;

const PATCH: usize = 14;
/// Patches along the shorter side. More is sharper but much slower.
const SHORT_SIDE: usize = 28;
const LONGEST_SIDE: usize = 64;

pub type DepthImage = ImageBuffer<Luma<u16>, Vec<u16>>;

pub struct Estimator {
    model: model::Model,
}

/// Patch grid (rows, columns) with about the same shape as the picture.
fn grid(width: u32, height: u32) -> (usize, usize) {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let long = |ratio: f32| ((SHORT_SIDE as f32 * ratio).round() as usize).clamp(SHORT_SIDE, LONGEST_SIDE);
    if w >= h { (SHORT_SIDE, long(w / h)) } else { (long(h / w), SHORT_SIDE) }
}

impl Estimator {
    pub fn load(weights: &Path) -> Result<Self> {
        let tensors = candle_core::safetensors::load(weights, &Device::Cpu)?;
        let vb = candle_nn::VarBuilder::from_tensors(tensors, DType::F32, &Device::Cpu);
        Ok(Self { model: model::Model::new(vb)? })
    }

    /// White is near, black is far.
    pub fn estimate(&self, picture: &RgbImage) -> Result<DepthImage> {
        let (rows, cols) = grid(picture.width(), picture.height());
        let (h, w) = (rows * PATCH, cols * PATCH);
        let small = image::imageops::resize(picture, w as u32, h as u32, FilterType::CatmullRom);
        let mut planes = vec![0f32; 3 * w * h];
        for (i, p) in small.pixels().enumerate() {
            for c in 0..3 {
                planes[c * w * h + i] = (p[c] as f32 / 255.0 - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c];
            }
        }
        let input = Tensor::from_vec(planes, (1, 3, h, w), &Device::Cpu)?;
        let depth: Vec<f32> = self.model.forward(&input, rows, cols)?.flatten_all()?.to_vec1()?;
        Ok(finish(&depth, w, h))
    }
}

/// Stretches to the full range and grows near things slightly, which keeps their edges
/// whole when the picture shifts.
fn finish(depth: &[f32], w: usize, h: usize) -> DepthImage {
    let mut sorted: Vec<f32> = depth.iter().copied().step_by(7).collect();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f32| sorted[((sorted.len() - 1) as f32 * q) as usize];
    let (low, high) = (at(0.005), at(0.995));
    let range = (high - low).max(1e-6);
    let norm: Vec<f32> = depth.iter().map(|d| ((d - low) / range).clamp(0.0, 1.0)).collect();
    let grown = filter(&filter(&norm, w, h, 2, true), w, h, 1, false);
    ImageBuffer::from_fn(w as u32, h as u32, |x, y| Luma([(grown[y as usize * w + x as usize] * 65535.0) as u16]))
}

/// Largest or average value within `r`, one axis at a time.
fn filter(src: &[f32], w: usize, h: usize, r: usize, largest: bool) -> Vec<f32> {
    let pass = |src: &[f32], n: usize, m: usize, at: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![0.0; src.len()];
        for j in 0..m {
            for i in 0..n {
                let span = i.saturating_sub(r)..=(i + r).min(n - 1);
                let count = span.clone().count() as f32;
                let values = span.map(|k| src[at(k, j)]);
                out[at(i, j)] = if largest { values.fold(0.0, f32::max) } else { values.sum::<f32>() / count };
            }
        }
        out
    };
    let across = pass(src, w, h, &|i, j| j * w + i);
    pass(&across, h, w, &|i, j| i * w + j)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_keeps_the_shape_within_limits() {
        assert_eq!(grid(1920, 1080), (28, 50));
        assert_eq!(grid(1080, 1920), (50, 28));
        assert_eq!(grid(1000, 1000), (28, 28));
        assert_eq!(grid(10_000, 100), (28, 64));
    }

    #[test]
    fn output_uses_the_whole_range() {
        let (w, h) = (40, 30);
        let ramp: Vec<f32> = (0..w * h).map(|i| 3.0 + (i / w) as f32).collect();
        let d = finish(&ramp, w, h);
        assert!(d.get_pixel(5, 0)[0] < 9_000 && d.get_pixel(5, 29)[0] > 63_000);
        assert!(finish(&[2.0; 1200], w, h).pixels().all(|p| p[0] == 0));
    }
}
