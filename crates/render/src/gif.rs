//! Turns an animated GIF into H.264 once, at import. A GIF is unpacked on the CPU and
//! kept as raw frames; a video is decoded by the GPU. Same picture, tiny fraction of the cost.
use crate::encode::Writer;
use image::{AnimationDecoder, codecs::gif::GifDecoder, imageops::FilterType};
use std::{fs::File, io::BufReader, path::Path};

/// Longest GIF we convert, so a broken file can't fill the disk.
const MAX_FRAMES: usize = 5_000;

/// Returns `false` without writing anything if the GIF has only one frame.
pub fn convert(source: &Path, target: &Path) -> Result<bool, String> {
    let read = |e: image::ImageError| format!("Could not read the GIF: {e}");
    let open = || -> Result<_, String> { Ok(BufReader::new(File::open(source).map_err(|e| e.to_string())?)) };
    if GifDecoder::new(open()?).map_err(read)?.into_frames().take(2).filter(Result::is_ok).count() < 2 {
        return Ok(false);
    }
    let write = |e: windows::core::Error| format!("Could not convert the GIF: {}", e.message());
    let mut writer: Option<(Writer, u32, u32)> = None;
    let mut time = 0i64;
    for frame in GifDecoder::new(open()?).map_err(read)?.into_frames().take(MAX_FRAMES) {
        let frame = frame.map_err(read)?;
        let (num, den) = frame.delay().numer_denom_ms();
        // Browsers treat near-zero delays as 100 ms, and GIFs are made to look right in browsers.
        let ms = num as f64 / den.max(1) as f64;
        let ticks = (if ms < 11.0 { 100.0 } else { ms } * 10_000.0) as i64;
        let mut picture = frame.into_buffer();
        if writer.is_none() {
            // Encoders want even sizes that aren't tiny.
            let scale = 128u32.div_ceil(picture.width().min(picture.height()).max(1)).max(1);
            let (w, h) = ((picture.width() * scale).next_multiple_of(2), (picture.height() * scale).next_multiple_of(2));
            writer = Some((Writer::new(target, w, h, ticks, 6).map_err(write)?, w, h));
        }
        let (writer, w, h) = writer.as_mut().unwrap();
        if picture.dimensions() != (*w, *h) {
            picture = image::imageops::resize(&picture, *w, *h, FilterType::Triangle);
        }
        for p in picture.pixels_mut() {
            let a = p[3] as u16;
            let on_black = |v: u8| (v as u16 * a / 255) as u8;
            *p = image::Rgba([on_black(p[2]), on_black(p[1]), on_black(p[0]), 255]); // BGRA
        }
        writer.add(&picture, time, ticks).map_err(write)?;
        time += ticks;
    }
    writer.ok_or("The GIF is empty.")?.0.finish().map_err(write)?;
    Ok(true)
}
