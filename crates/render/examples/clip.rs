//! Saves a wallpaper as a looping video.
//! clip <picture | scene:name> <mood | none> <out.mp4> <seconds> [depth.png] [behind.png]
use lw_core::effects::{Effects, moods};
use lw_render::{Content, clip::record};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [source, mood, out, seconds, layers @ ..] = args.as_slice() else { return Err("what, which mood, where to, how long?".into()) };
    let effects = moods().into_iter().find(|m| m.id == mood).map_or(Effects::default(), |m| m.effects);
    let content = match source.strip_prefix("scene:") {
        Some(name) => Content::Scene { name: name.into(), effects },
        None => Content::Picture { image: source.into(), depth: layers.first().map(Into::into), behind: layers.get(1).map(Into::into), effects },
    };
    Ok(record(content, (1920, 1080), seconds.parse()?, out.as_ref(), |_| true)?)
}
