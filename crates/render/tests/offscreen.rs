//! Draws real frames, mostly without a window. Needs a GPU or Windows' software renderer.
use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
use lw_core::effects::Effects;
use lw_render::{Content, Renderer, Target};
use std::{fs, path::PathBuf, time::Duration};
use windows::{
    Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP},
    core::w,
};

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
fn a_slow_picture_cannot_replace_a_newer_one() {
    let dir = folder("slow");
    let file = |name: &str, size: (u32, u32), color| {
        RgbaImage::from_pixel(size.0, size.1, Rgba(color)).save(dir.join(name)).unwrap();
        picture(dir.join(name))
    };
    let (slow, quick) = (file("slow.png", (5000, 4000), [200, 30, 30, 255]), file("quick.png", (64, 36), [40, 60, 210, 255]));
    let renderer = Renderer::start().unwrap();
    renderer.add(1, Target::Offscreen, (320, 180));
    renderer.show(1, slow);
    renderer.add(1, Target::Offscreen, (640, 360)); // Same surface, set up again at another size.
    renderer.show(1, quick);
    for wait in [0, 1500] {
        std::thread::sleep(Duration::from_millis(wait));
        let shot = renderer.capture(1, Some(0.0), None).unwrap();
        assert!(close(centre(&shot), [40, 60, 210]), "after {wait} ms: {:?}", centre(&shot));
    }
    drop(renderer);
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

#[test]
fn resizing_keeps_the_wallpaper() {
    let dir = folder("resize");
    let file = dir.join("a.png");
    RgbaImage::from_pixel(640, 360, Rgba([200, 30, 30, 255])).save(&file).unwrap();
    let renderer = Renderer::start().unwrap();
    renderer.add(1, Target::Offscreen, (320, 180));
    renderer.show(1, picture(file));
    for size in [(500, 200), (64, 300), (320, 180)] {
        renderer.resize(1, size);
        let shot = renderer.capture(1, Some(0.0), None).unwrap();
        assert_eq!((shot.0, shot.1), size);
        assert!(close(centre(&shot), [200, 30, 30]));
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_clip_can_be_played_back() {
    let dir = folder("clip");
    let (file, video) = (dir.join("a.png"), dir.join("a.mp4"));
    RgbaImage::from_pixel(640, 360, Rgba([40, 60, 210, 255])).save(&file).unwrap();
    let steps = std::cell::Cell::new(0);
    lw_render::clip::record(picture(file.clone()).unwrap(), (320, 180), 2, &video, |_| {
        steps.set(steps.get() + 1);
        true
    })
    .unwrap();
    assert_eq!(steps.get(), 60);
    let renderer = Renderer::start().unwrap();
    renderer.add(1, Target::Offscreen, (320, 180));
    renderer.show(1, Some(Content::Video { path: video.clone(), effects: Effects::default() }));
    let shot = renderer.capture(1, None, None).unwrap();
    assert!(close(centre(&shot), [40, 60, 210]), "{:?}", centre(&shot));
    renderer.show(1, None);
    drop(renderer);
    // Stopping half way leaves nothing behind.
    let stopped = dir.join("b.mp4");
    assert!(lw_render::clip::record(picture(file).unwrap(), (320, 180), 2, &stopped, |done| done < 0.3).is_err());
    assert!(!stopped.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_clip_of_a_video_moves_and_loops() {
    let dir = folder("moving");
    let (gif, video, clip) = (dir.join("a.gif"), dir.join("a.mp4"), dir.join("b.mp4"));
    // Red for a second, then blue for a second.
    let (red, blue) = ([220, 40, 40], [40, 40, 220]);
    let frame = |i: usize| {
        let c = if i < 10 { red } else { blue };
        Frame::from_parts(RgbaImage::from_pixel(160, 128, Rgba([c[0], c[1], c[2], 255])), 0, 0, Delay::from_saturating_duration(Duration::from_millis(100)))
    };
    GifEncoder::new(fs::File::create(&gif).unwrap()).encode_frames((0..20).map(frame)).unwrap();
    assert!(lw_render::gif::convert(&gif, &video).unwrap());
    // Something the user already had under that name, which they agreed to replace.
    fs::write(&clip, b"older clip").unwrap();
    let content = || Content::Video { path: video.clone(), effects: Effects::default() };
    assert!(lw_render::clip::record(content(), (320, 180), 3, &clip, |done| done < 0.3).is_err());
    assert_eq!(fs::read(&clip).unwrap(), b"older clip", "a stopped clip must not cost the old one");
    lw_render::clip::record(content(), (320, 180), 3, &clip, |_| true).unwrap();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 3, "only the finished clip is left");

    let renderer = Renderer::start().unwrap();
    renderer.add(1, Target::Offscreen, (320, 180));
    renderer.show(1, Some(Content::Video { path: clip, effects: Effects::default() }));
    let mut colors = Vec::new();
    for seconds in [0.25, 0.75, 1.25, 1.75, 2.95] {
        renderer.seek(1, seconds);
        let c = centre(&renderer.capture(1, None, None).unwrap());
        colors.push(if close(c, red) { 'r' } else if close(c, blue) { 'b' } else { '?' });
    }
    // It starts a second in: blue, red, then blue again melting into the red that came before.
    assert_eq!(colors, ['b', 'b', 'r', 'r', 'r']);
    drop(renderer);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_window_keeps_drawing_when_it_is_resized() {
    let dir = folder("window");
    let file = dir.join("a.png");
    RgbaImage::from_pixel(640, 360, Rgba([200, 30, 30, 255])).save(&file).unwrap();
    // Never shown, but as real as any other to Direct3D.
    let window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 320, 180, None, None, None, None).unwrap() };
    let renderer = Renderer::start().unwrap();
    renderer.add(1, Target::Behind(window.0 as isize), (320, 180));
    renderer.show(1, picture(file));
    renderer.capture(1, None, None).unwrap();
    for size in [(900, 500), (200, 120), (640, 360)] {
        let before = renderer.frames(1);
        renderer.resize(1, size);
        renderer.capture(1, None, None).unwrap(); // Answered in order, so the resize is done.
        assert_eq!(renderer.error(1), None);
        assert!(renderer.frames(1) > before, "nothing was drawn at {size:?}");
    }
    drop(renderer);
    unsafe { DestroyWindow(window).unwrap() };
    fs::remove_dir_all(dir).unwrap();
}
