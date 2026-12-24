//! Draws real frames without a window. Needs a GPU or Windows' software renderer.
use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
use lw_core::effects::Effects;
use lw_render::{Content, Renderer, Target};
use std::{fs, path::PathBuf, time::Duration};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lw-render-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The colour in the middle column, `y` of the way down.
fn at((w, h, rgb): &(u32, u32, Vec<u8>), y: f32) -> [u8; 3] {
    let i = (((*h as f32 * y) as u32 * w + w / 2) * 3) as usize;
    [rgb[i], rgb[i + 1], rgb[i + 2]]
}

fn centre(shot: &(u32, u32, Vec<u8>)) -> [u8; 3] {
    at(shot, 0.5)
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 14)
}

fn picture(path: PathBuf) -> Option<Content> {
    Some(Content::Picture { image: path, depth: None, behind: None, effects: Effects::default() })
}

#[test]
fn a_capture_always_shows_the_newest_wallpaper() {
    let dir = folder("newest");
    let colors = [[200, 30, 30], [30, 180, 40], [40, 60, 210]];
    let renderer = Renderer::start().unwrap();
    renderer.add(1, Target::Offscreen, (320, 180));
    for (i, c) in colors.iter().cycle().take(9).enumerate() {
        let file = dir.join(format!("{}.png", i % 3));
        RgbaImage::from_pixel(1600, 900, Rgba([c[0], c[1], c[2], 255])).save(&file).unwrap();
        renderer.show(1, picture(file));
        let shot = renderer.capture(1, Some(0.0), None).unwrap();
        assert!(close(centre(&shot), *c), "round {i}: wanted {c:?}, got {:?}", centre(&shot));
    }
    // A broken file must report an error, not the picture before it.
    fs::write(dir.join("broken.png"), b"nope").unwrap();
    renderer.show(1, picture(dir.join("broken.png")));
    assert!(renderer.capture(1, None, None).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_gif_becomes_a_video_that_plays() {
    let dir = folder("gif");
    let (gif, video) = (dir.join("a.gif"), dir.join("a.mp4"));
    // Red above blue, so a picture that is upside down or cut wrongly is noticed.
    let paint = |_, y| Rgba(if y < 37 { [220, 40, 40, 255] } else { [40, 40, 220, 255] });
    let frame = || Frame::from_parts(RgbaImage::from_fn(101, 75, paint), 0, 0, Delay::from_saturating_duration(Duration::from_millis(80)));
    GifEncoder::new(fs::File::create(&gif).unwrap()).encode_frames((0..12).map(|_| frame())).unwrap();
    assert!(lw_render::gif::convert(&gif, &video).unwrap());

    let renderer = Renderer::start().unwrap();
    renderer.add(1, Target::Offscreen, (320, 180));
    renderer.show(1, Some(Content::Video { path: video, effects: Effects::default() }));
    let shot = renderer.capture(1, None, None).unwrap();
    assert!(close(at(&shot, 0.2), [220, 40, 40]) && close(at(&shot, 0.8), [40, 40, 220]), "{:?} {:?}", at(&shot, 0.2), at(&shot, 0.8));

    // One frame is a picture, not an animation.
    GifEncoder::new(fs::File::create(&gif).unwrap()).encode_frames([frame()]).unwrap();
    assert!(!lw_render::gif::convert(&gif, &dir.join("b.mp4")).unwrap() && !dir.join("b.mp4").exists());
    drop(renderer);
    fs::remove_dir_all(dir).unwrap();
}
