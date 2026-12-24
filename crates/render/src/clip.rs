//! Records a wallpaper as a short video that loops without a jump, ready to share.
use crate::{Content, Renderer, Target, encode::Writer};
use std::{f32::consts::TAU, path::Path};

const FPS: usize = 30;
/// The end melts into the beginning over this many frames.
const SEAM: usize = 30;
const TICKS: i64 = 10_000_000 / FPS as i64;

/// `progress` gets 0..=1 and returns false to stop. `target` is only touched once the clip is
/// finished, so stopping keeps whatever was there before.
pub fn record(content: Content, size: (u32, u32), seconds: usize, target: &Path, progress: impl Fn(f32) -> bool) -> Result<(), String> {
    let partial = target.with_extension("saving.mp4");
    let result = draw(content, size, seconds.max(2), &partial, progress)
        .and_then(|()| std::fs::rename(&partial, target).map_err(|e| format!("Could not save the video: {e}")));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

fn draw(content: Content, size: (u32, u32), seconds: usize, target: &Path, progress: impl Fn(f32) -> bool) -> Result<(), String> {
    let write = |e: windows::core::Error| format!("Could not save the video: {}", e.message());
    let frames = seconds * FPS;
    let pace = content.effects().pace();
    let is_video = matches!(content, Content::Video { .. });
    // A renderer of our own, so the preview keeps moving meanwhile.
    let renderer = Renderer::start()?;
    renderer.add(1, Target::Offscreen, size);
    if is_video {
        // A video can't be asked for a moment before its start. So the clip begins a little way
        // in, and a second copy of the video plays the part before that for the end to melt into.
        renderer.add(2, Target::Offscreen, size);
        renderer.show(2, Some(content.clone()));
    }
    renderer.show(1, Some(content));
    let shot = |frame: i64, turn: usize| {
        // The view circles once per loop, which shows off the depth and ends where it began.
        let angle = turn as f32 / frames as f32 * TAU;
        let mouse = [0.55 * angle.sin(), 0.35 * angle.cos()];
        let copy = if is_video && frame < 0 { 2 } else { 1 };
        renderer.seek(copy, (frame + SEAM as i64) as f64 / FPS as f64);
        renderer.capture(copy, Some(20.0 + frame as f64 / FPS as f64 * pace), Some(mouse))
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
