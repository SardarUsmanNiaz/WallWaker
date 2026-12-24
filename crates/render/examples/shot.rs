//! Renders one frame to a PNG without touching the screen.
//! shot <picture | video | scene:name> <mood | none> <out.png> [WxH] [seconds] [depth.png] [mouse_x,mouse_y] [behind.png]
use lw_core::effects::{Effects, moods};
use lw_render::{Content, Renderer, Target};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str).filter(|s| *s != "-");
    let (source, mood, out) = (arg(0).ok_or("what to draw?")?, arg(1).unwrap_or("none"), arg(2).ok_or("where to?")?);
    let pair = |s: &str, by: char| s.split_once(by).map(|(a, b)| (a.to_owned(), b.to_owned()));
    let size = arg(3).and_then(|s| pair(s, 'x')).map_or((1280, 720), |(w, h)| (w.parse().unwrap(), h.parse().unwrap()));
    let time: f64 = arg(4).map_or(12.0, |s| s.parse().unwrap());
    let depth = arg(5).map(Into::into);
    let mouse = arg(6).and_then(|s| pair(s, ',')).map(|(x, y)| [x.parse().unwrap(), y.parse().unwrap()]);
    let behind = arg(7).map(Into::into);
    let effects = moods().into_iter().find(|m| m.id == mood).map_or(Effects::default(), |m| m.effects);
    let content = match source.strip_prefix("scene:") {
        Some(name) => Content::Scene { name: name.into(), effects },
        None if source.ends_with(".mp4") || source.ends_with(".webm") || source.ends_with(".avi") => Content::Video { path: source.into(), effects },
        None => Content::Picture { image: source.into(), depth, behind, effects },
    };
    let renderer = Renderer::start()?;
    renderer.add(1, Target::Offscreen, size);
    renderer.show(1, Some(content));
    let (w, h, rgb) = renderer.capture(1, Some(time), mouse).map_err(|e| renderer.error(1).unwrap_or(e))?;
    image::save_buffer(out, &rgb, w, h, image::ColorType::Rgb8)?;
    Ok(())
}
