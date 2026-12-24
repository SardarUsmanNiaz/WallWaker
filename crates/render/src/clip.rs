//! Records a wallpaper as a short video that loops without a jump, ready to share.
use crate::{Content, Renderer, Target, encode::Writer};
use std::{f32::consts::TAU, path::Path};

const FPS: usize = 30;
/// The end melts into the beginning over this many frames.
const SEAM: usize = 30;
const TICKS: i64 = 10_000_000 / FPS as i64;

/// `progress` gets 0..=1 and returns false to stop. A stopped or failed clip leaves no file.
pub fn record(content: Content, size: (u32, u32), seconds: usize, target: &Path, progress: impl Fn(f32) -> bool) -> Result<(), String> {
    let result = draw(content, size, seconds.max(2), target, progress);
    if result.is_err() {
        let _ = std::fs::remove_file(target);
    }
    result
}

fn draw(content: Content, size: (u32, u32), seconds: usize, target: &Path, progress: impl Fn(f32) -> bool) -> Result<(), String> {
    let write = |e: windows::core::Error| format!("Could not save the video: {}", e.message());
    let frames = seconds * FPS;
    let pace = content.effects().pace();
    // A renderer of our own, so the preview keeps moving meanwhile.
    let renderer = Renderer::start()?;
    renderer.add(1, Target::Offscreen, size);
    renderer.show(1, Some(content));
    let shot = |frame: i64, turn: usize| {
        // The view circles once per loop, which shows off the depth and ends where it began.
        let angle = turn as f32 / frames as f32 * TAU;
        let mouse = [0.55 * angle.sin(), 0.35 * angle.cos()];
        renderer.capture(1, Some(20.0 + frame as f64 / FPS as f64 * pace), Some(mouse))
    };
    let writer = Writer::new(target, size.0, size.1, TICKS, 9).map_err(write)?;
    let mut bgra = vec![255u8; (size.0 * size.1 * 4) as usize];
    for i in 0..frames {
        let (.., mut rgb) = shot(i as i64, i)?;
        if i + SEAM > frames {
            let (.., before) = shot(i as i64 - frames as i64, i)?;
            // Done a little early, so the encoder has settled by the time it starts over.
            let part = ((i + SEAM - frames) * 256 / (SEAM - 5)).min(256) as i32;
            for (now, then) in rgb.iter_mut().zip(before) {
                *now = (*now as i32 + (then as i32 - *now as i32) * part / 256) as u8;
            }
        }
        for (to, from) in bgra.as_chunks_mut::<4>().0.iter_mut().zip(rgb.as_chunks::<3>().0) {
            to[..3].copy_from_slice(&[from[2], from[1], from[0]]);
        }
        writer.add(&bgra, i as i64 * TICKS, TICKS).map_err(write)?;
        if !progress((i + 1) as f32 / frames as f32) {
            return Err("Stopped.".into());
        }
    }
    writer.finish().map_err(write)
}
