//! Loads a picture and its depth map: decoding on any thread, uploading on the render thread.
use crate::{constants::cover, gpu::Gpu};
use image::{DynamicImage, ImageReader, RgbaImage, imageops::FilterType};
use std::{fs::File, io::BufReader, path::Path};
use windows::{
    Win32::Graphics::{Direct3D11::*, Dxgi::Common::*},
    core::Result,
};

/// Decoded and scaled for a particular screen, still in ordinary memory.
pub struct Decoded {
    color: RgbaImage,
    depth: (u32, u32, Vec<u16>),
    behind: Option<RgbaImage>,
    has_depth: bool,
    has_sky: bool,
    sun: [f32; 2],
}

pub struct Picture {
    pub color: ID3D11ShaderResourceView,
    pub depth: ID3D11ShaderResourceView,
    pub behind: Option<ID3D11ShaderResourceView>,
    pub size: (u32, u32),
    pub depth_size: (u32, u32),
    pub behind_width: u32,
    pub has_depth: bool,
    pub has_sky: bool,
    pub sun: [f32; 2],
}

/// Decodes any supported file, refusing absurd sizes, and applies photo rotation.
pub fn open_image(path: &Path) -> image::ImageResult<DynamicImage> {
    use image::ImageDecoder;
    let file = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut decoder = ImageReader::new(file).with_guessed_format()?.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

pub fn decode(path: &Path, depth: Option<&Path>, behind: Option<&Path>, screen: (u32, u32)) -> image::ImageResult<Decoded> {
    let mut color = open_image(path)?;
    // Keep just enough pixels to cover the screen, plus the margin that camera movement needs.
    let shown = cover((color.width(), color.height()), screen);
    let (w, h) = (screen.0 as f32 / shown[0] * 1.06, screen.1 as f32 / shown[1] * 1.06);
    if color.width() as f32 > w * 1.1 {
        color = color.resize_exact(w.ceil() as u32, h.ceil() as u32, FilterType::CatmullRom);
    }
    let color = color.into_rgba8();
    let sun = find_sun(&color);
    let real = depth.and_then(|p| open_image(p).ok()).map(|d| {
        let d = d.into_luma16();
        (d.width(), d.height(), d.into_raw())
    });
    let behind = behind.filter(|_| real.is_some()).and_then(|p| open_image(p).ok()).map(DynamicImage::into_rgba8);
    let has_sky = real.as_ref().is_some_and(|(w, h, d)| shows_sky(*w, *h, d));
    Ok(Decoded { behind, has_sky, has_depth: real.is_some(), depth: real.unwrap_or_else(|| guess_depth(&color)), color, sun })
}

/// Without a depth map, assume an ordinary outdoor view: the ground is near, the sky is far.
fn guess_depth(color: &RgbaImage) -> (u32, u32, Vec<u16>) {
    let small = image::imageops::thumbnail(color, 64, 36);
    let mut depth = Vec::with_capacity(64 * 36);
    for (_, y, p) in small.enumerate_pixels() {
        let v = y as f32 / 35.0;
        let light = (p[0] as f32 + p[1] as f32 + p[2] as f32) / 765.0;
        let d = (v * v * 0.75 + (1.0 - light) * 0.2 * v.sqrt()).clamp(0.0, 1.0);
        depth.push((d * 65535.0) as u16);
    }
    (64, 36, depth)
}

/// Outdoors, most of the top edge is as far away as anything gets. Indoors it is ceiling.
fn shows_sky(w: u32, h: u32, depth: &[u16]) -> bool {
    let top = &depth[..(w * (h / 10).max(1)) as usize];
    top.iter().filter(|d| **d < 4_000).count() * 2 > top.len()
}

/// Finds a sun, moon or lamp in the upper part of the picture for light rays to come from.
fn find_sun(color: &RgbaImage) -> [f32; 2] {
    const W: u32 = 48;
    const H: u32 = 27;
    let small = image::imageops::thumbnail(color, W, H);
    let light = |x: u32, y: u32| {
        let p = small.get_pixel(x, y);
        0.3 * p[0] as f32 + 0.6 * p[1] as f32 + 0.1 * p[2] as f32
    };
    let mean = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| light(x, y)).sum::<f32>() / (W * H) as f32;
    let (mut best, mut at) = (0.0, (0, 0));
    for y in 0..H * 2 / 3 {
        for x in 0..W {
            if light(x, y) > best {
                (best, at) = (light(x, y), (x, y));
            }
        }
    }
    if best > mean * 1.6 + 25.0 {
        [(at.0 as f32 + 0.5) / W as f32, (at.1 as f32 + 0.5) / H as f32]
    } else {
        [0.12, -0.12]
    }
}

impl Decoded {
    pub fn upload(self, gpu: &Gpu) -> Result<Picture> {
        let size = self.color.dimensions();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 0,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            ..Default::default()
        };
        let upload = |image: &RgbaImage| -> Result<ID3D11ShaderResourceView> {
            let texture = gpu.texture(&D3D11_TEXTURE2D_DESC { Width: image.width(), Height: image.height(), ..desc }, None)?;
            let view = gpu.view(&texture)?;
            unsafe {
                gpu.ctx.UpdateSubresource(&texture, 0, None, image.as_ptr().cast(), image.width() * 4, 0);
                gpu.ctx.GenerateMips(&view);
            }
            Ok(view)
        };
        let color = upload(&self.color)?;
        let behind = self.behind.as_ref().map(upload).transpose()?;
        let (w, h, data) = &self.depth;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: *w,
            Height: *h,
            Format: DXGI_FORMAT_R16_UNORM,
            ..desc
        };
        let texture = gpu.texture(&desc, None)?;
        let depth = gpu.view(&texture)?;
        unsafe {
            gpu.ctx.UpdateSubresource(&texture, 0, None, data.as_ptr().cast(), w * 2, 0);
            gpu.ctx.GenerateMips(&depth);
        }
        let behind_width = self.behind.as_ref().map_or(1, |b| b.width());
        Ok(Picture { color, depth, behind, size, depth_size: (*w, *h), behind_width, has_sky: self.has_sky, has_depth: self.has_depth, sun: self.sun })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn finds_a_moon_but_ignores_flat_skies() {
        let mut night = RgbaImage::from_pixel(480, 270, Rgba([12, 14, 30, 255]));
        for y in 40..70 {
            for x in 350..380 {
                night.put_pixel(x, y, Rgba([250, 245, 230, 255]));
            }
        }
        let sun = find_sun(&night);
        assert!((sun[0] - 0.76).abs() < 0.04 && (sun[1] - 0.2).abs() < 0.06, "{sun:?}");
        let flat = RgbaImage::from_pixel(480, 270, Rgba([200, 200, 200, 255]));
        assert!(find_sun(&flat)[1] < 0.0);
    }

    #[test]
    fn sky_is_only_seen_outdoors() {
        let ramp = |top: u16| (0..50).flat_map(|y| vec![top + y * 600; 80]).collect::<Vec<u16>>();
        assert!(shows_sky(80, 50, &ramp(0)));
        assert!(!shows_sky(80, 50, &ramp(20_000)));
    }

    #[test]
    fn guessed_depth_puts_the_ground_in_front() {
        let (w, h, d) = guess_depth(&RgbaImage::from_pixel(640, 360, Rgba([90, 90, 90, 255])));
        assert!(d[0] < d[(w * (h - 1)) as usize]);
    }
}
