//! Brings files into the library.
use crate::stage::{Shot, Stage};
use lw_core::{
    effects::{Effects, moods, suggest_mood},
    fsutil::write_atomic,
    library::{Kind, Library, Wallpaper, now},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PICTURES: &[&str] = &["jpg", "jpeg", "jfif", "png", "webp", "bmp"];
const VIDEOS: &[&str] = &["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv"];

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn usable(path: &Path) -> bool {
    let ext = extension(path);
    ext == "gif" || PICTURES.contains(&ext.as_str()) || VIDEOS.contains(&ext.as_str())
}

/// Opens up dropped folders, one level deep.
pub fn expand(paths: &[String]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in paths.iter().map(PathBuf::from) {
        if !path.is_dir() {
            files.push(path);
        } else if path.join("project.json").is_file() {
            files.push(path); // A Wallpaper Engine project
        } else if let Ok(entries) = fs::read_dir(&path) {
            let mut inside: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file() && usable(p)).collect();
            inside.sort();
            files.extend(inside);
        }
    }
    files
}

/// Finds the video inside a Wallpaper Engine project folder.
fn wallpaper_engine_video(folder: &Path) -> Result<(PathBuf, String), String> {
    let text = fs::read(folder.join("project.json")).map_err(|e| e.to_string())?;
    let project: serde_json::Value = serde_json::from_slice(&text).map_err(|_| "its project file is damaged")?;
    let field = |name: &str| project[name].as_str().unwrap_or_default().to_owned();
    let kind = field("type").to_lowercase();
    if kind != "video" {
        return Err(format!("only video wallpapers can be brought over from Wallpaper Engine so far, and this is a {kind} one"));
    }
    let name = field("file");
    let file = folder.join(&name);
    let inside = Path::new(&name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if name.is_empty() || !inside || !file.is_file() {
        return Err("its video is missing".into());
    }
    Ok((file, field("title")))
}

/// Wallpaper sites that put their own name in every file they hand out.
const SITES: &[&str] = &["moewalls", "motionbgs", "desktophut", "wallpaperflare", "wallhaven", "mylivewallpapers", "wallpaperaccess"];

fn title_from(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().replace(['_', '-'], " ");
    let site = |word: &str| SITES.contains(&word.to_lowercase().trim_start_matches("www.").trim_end_matches(".com"));
    let mut words: Vec<&str> = Vec::new();
    let mut after_site = false;
    for word in stem.split_whitespace() {
        // Some write it as "site-com".
        if !(site(word) || after_site && word.eq_ignore_ascii_case("com")) {
            words.push(word);
        }
        after_site = site(word);
    }
    let words = words.join(" ");
    let mut letters = words.chars();
    letters.next().map_or("Untitled".into(), |c| c.to_uppercase().chain(letters).take(80).collect())
}

pub fn add(library: &Library, stage: &Stage, path: &Path) -> Result<Wallpaper, String> {
    let (path, title) = if path.is_dir() {
        let (file, title) = wallpaper_engine_video(path)?;
        let title = if title.is_empty() { title_from(&file) } else { title };
        (file, title)
    } else {
        (path.to_owned(), title_from(path))
    };
    add_file(library, stage, &path, title, None)
}

/// Copies a file in, checks that it really plays, and picks a mood that suits it. One from the web
/// brings its page and its own effects, and is only a try until it is kept.
pub fn add_file(library: &Library, stage: &Stage, path: &Path, title: String, web: Option<(String, Effects)>) -> Result<Wallpaper, String> {
    if !usable(path) {
        return Err("this kind of file can't be used as a wallpaper".into());
    }
    let id = library.new_id(&title);
    let dir = library.dir(&id).map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fill(library, stage, path, &dir, id, title, web).inspect_err(|_| {
        // Ours: we made this folder a moment ago.
        let _ = fs::remove_dir_all(&dir);
    })
}

fn fill(library: &Library, stage: &Stage, path: &Path, dir: &Path, id: String, title: String, web: Option<(String, Effects)>) -> Result<Wallpaper, String> {
    let ext = extension(path);
    let (mut kind, mut source) = (Kind::Video, format!("video.{ext}"));
    if ext == "gif" && lw_render::gif::convert(path, &dir.join("video.mp4"))? {
        source = "video.mp4".into();
    } else {
        if ext == "gif" || PICTURES.contains(&ext.as_str()) {
            (kind, source) = (Kind::Picture, format!("image.{ext}"));
        }
        fs::copy(path, dir.join(&source)).map_err(|e| format!("could not copy it: {e}"))?;
    }
    let (page, effects) = match web {
        Some((page, effects)) => (Some(page), effects),
        None if kind == Kind::Picture => (None, suggest(&dir.join(&source))?),
        None => (None, Effects::default()),
    };
    let mut w = Wallpaper {
        id, title, kind, source, depth: None, behind: None, thumbnail: None, effects, favorite: false, collections: Vec::new(), added: now(),
        trying: page.is_some(), page,
    };
    thumbnail(library, stage, &mut w)?;
    library.put(&w).map_err(|e| e.to_string())?;
    Ok(w)
}

fn suggest(picture: &Path) -> Result<Effects, String> {
    let small = lw_render::picture::open_image(picture).map_err(|e| format!("could not open it: {e}"))?.thumbnail(64, 64).into_rgb8();
    let n = small.pixels().len().max(1) as f32 * 255.0;
    let (mut luma, mut saturation, mut warmth) = (0.0, 0.0, 0.0);
    for p in small.pixels() {
        let [r, g, b] = p.0.map(f32::from);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        luma += 0.3 * r + 0.6 * g + 0.1 * b;
        saturation += if max > 0.0 { (max - min) / max * 255.0 } else { 0.0 };
        warmth += r - b;
    }
    let id = suggest_mood(luma / n, saturation / n, warmth / n);
    Ok(moods().into_iter().find(|m| m.id == id).map(|m| m.effects).unwrap_or_default())
}

/// Photographs the wallpaper as it really looks, effects and all.
pub fn thumbnail(library: &Library, stage: &Stage, w: &mut Wallpaper) -> Result<(), String> {
    let shot = stage.capture(library, w, None, (640, 360))?;
    let file = library.file(&w.id, "thumbnail.jpg").ok_or("bad wallpaper id")?;
    write_atomic(&file, &jpeg(&shot, 88)?).map_err(|e| e.to_string())?;
    w.thumbnail = Some("thumbnail.jpg".into());
    Ok(())
}

pub fn jpeg(shot: &Shot, quality: u8) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
        .encode(&shot.rgb, shot.width, shot.height, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

macro_rules! starter {
    ($id:literal, $title:literal, $mood:literal) => {
        (
            $id,
            $title,
            $mood,
            include_bytes!(concat!("../../../assets/starters/", $id, "/image.jpg")).as_slice(),
            include_bytes!(concat!("../../../assets/starters/", $id, "/depth.png")).as_slice(),
        )
    };
}

/// Fills a brand-new library so the first run has something to show.
pub fn add_starters(library: &Library) -> Result<(), String> {
    if library.exists() {
        return Ok(());
    }
    let say = |e: std::io::Error| format!("Could not create the library: {e}");
    // One second apart so they stay in this order, and in the past so anything added by hand
    // comes first. The first one is what a new person sees, so it shows what the app is for.
    let mut added = now();
    let mut blank = |id: &str, title: &str, kind, source: &str, effects| {
        added -= 1;
        Wallpaper {
            id: id.into(), title: title.into(), kind, source: source.into(), depth: None, behind: None, thumbnail: None, effects,
            favorite: false, collections: Vec::new(), added, page: None, trying: false,
        }
    };
    for (id, title, mood, picture, depth) in [
        starter!("moonlit-lake", "Moonlit lake", "rain"),
        starter!("golden-valley", "Golden valley", "golden"),
        starter!("winter-cabin", "Winter cabin", "snow"),
    ] {
        let effects = moods().into_iter().find(|m| m.id == mood).map(|m| m.effects).unwrap_or_default();
        let mut w = blank(id, title, Kind::Picture, "image.jpg", effects);
        w.depth = Some("depth.png".into());
        let dir = library.dir(id).map_err(say)?;
        write_atomic(&dir.join("image.jpg"), picture).map_err(say)?;
        write_atomic(&dir.join("depth.png"), depth).map_err(say)?;
        library.put(&w).map_err(say)?;
    }
    for (name, title) in [("aurora", "Aurora"), ("deepfield", "Deep field"), ("ridgeline", "Ridgeline"), ("neon", "Neon rain"), ("silk", "Silk")] {
        library.put(&blank(&format!("scene-{name}"), title, Kind::Scene, name, Effects::default())).map_err(say)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_library_opens_on_a_picture_and_keeps_its_order() {
        let root = std::env::temp_dir().join(format!("lw-starters-{}", std::process::id()));
        let library = Library::at(root.clone());
        add_starters(&library).unwrap();
        let titles = || library.list().into_iter().map(|w| w.title).collect::<Vec<_>>();
        assert_eq!(titles(), ["Moonlit lake", "Golden valley", "Winter cabin", "Aurora", "Deep field", "Ridgeline", "Neon rain", "Silk"]);
        // Deleted starters stay deleted.
        library.remove("moonlit-lake").unwrap();
        add_starters(&library).unwrap();
        assert_eq!(titles().len(), 7);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn titles_are_readable() {
        assert_eq!(title_from(Path::new("C:/x/misty_forest-01.jpg")), "Misty forest 01");
        assert_eq!(title_from(Path::new("___.png")), "Untitled");
        assert_eq!(title_from(Path::new("neon-shadow-moewalls-com.mp4")), "Neon shadow");
        assert_eq!(title_from(Path::new("wallpaperflare.com_wallpaper.jpg")), "Wallpaper");
        assert_eq!(title_from(Path::new("dot com years.jpg")), "Dot com years");
    }

    #[test]
    fn folders_open_one_level_and_skip_other_files() {
        let dir = std::env::temp_dir().join(format!("lw-expand-{}", std::process::id()));
        fs::create_dir_all(dir.join("deeper")).unwrap();
        for f in ["b.png", "a.MP4", "notes.txt", "deeper/c.png"] {
            fs::write(dir.join(f), "").unwrap();
        }
        let names: Vec<_> = expand(&[dir.to_string_lossy().into()]).iter().map(|p| p.file_name().unwrap().to_owned()).collect();
        assert_eq!(names, ["a.MP4", "b.png"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn wallpaper_engine_projects_cannot_point_outside() {
        let dir = std::env::temp_dir().join(format!("lw-we-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("v.mp4"), "").unwrap();
        let check = |json: &str| {
            fs::write(dir.join("project.json"), json).unwrap();
            wallpaper_engine_video(&dir)
        };
        assert_eq!(check(r#"{"type":"Video","file":"v.mp4","title":"T"}"#).unwrap().1, "T");
        assert!(check(r#"{"type":"video","file":"../v.mp4"}"#).is_err());
        assert!(check(r#"{"type":"scene","file":"scene.json"}"#).unwrap_err().contains("scene"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
