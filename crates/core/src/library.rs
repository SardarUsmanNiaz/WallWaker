//! Wallpapers on disk: one folder each, holding `wallpaper.json` and its files.
use crate::{effects::Effects, fsutil::write_atomic, paths};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub const MANIFEST: &str = "wallpaper.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Picture,
    Video,
    /// Drawn by a built-in shader; `source` is its name.
    Scene,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wallpaper {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<String>,
    /// The picture with near things painted out, shown where they move aside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub effects: Effects,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub collections: Vec<String>,
    /// Seconds since 1970.
    #[serde(default)]
    pub added: u64,
    /// The web page it was found on, where its maker is credited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Being looked at but not kept, so it takes no part in the library.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trying: bool,
}

/// Edits, saved effects and finished depth maps can arrive together from different threads.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Manifests can come from other people, so a file must stay inside its folder.
fn inside(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    let plain = !name.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)));
    // A colon would reach an alternate data stream.
    (plain && !name.contains(':')).then(|| dir.join(path))
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[derive(Debug, Clone)]
pub struct Library {
    root: PathBuf,
}

impl Library {
    pub fn open() -> Self {
        Self::at(paths::library_dir())
    }

    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn dir(&self, id: &str) -> io::Result<PathBuf> {
        if valid_id(id) {
            Ok(self.root.join(id))
        } else {
            Err(io::Error::new(io::ErrorKind::InvalidInput, "bad wallpaper id"))
        }
    }

    pub fn file(&self, id: &str, name: &str) -> Option<PathBuf> {
        inside(&self.dir(id).ok()?, name)
    }

    pub fn get(&self, id: &str) -> io::Result<Wallpaper> {
        let mut w: Wallpaper = serde_json::from_slice(&fs::read(self.dir(id)?.join(MANIFEST))?)?;
        w.id = id.to_owned(); // The folder name is the truth.
        w.effects = w.effects.sanitized();
        Ok(w)
    }

    /// The wallpapers in `group`: `all`, `favorite`, a kind such as `video`, or `in:` and the
    /// name of a collection.
    pub fn matching(&self, group: &str) -> Vec<Wallpaper> {
        let mut all = self.list();
        all.retain(|w| match group {
            "all" => true,
            "favorite" => w.favorite,
            "picture" => w.kind == Kind::Picture,
            "video" => w.kind == Kind::Video,
            "scene" => w.kind == Kind::Scene,
            other => other.strip_prefix("in:").is_some_and(|name| w.collections.iter().any(|c| c == name)),
        });
        all
    }

    /// The wallpaper whose turn it is after `current`. `None` when there is no other one.
    pub fn next(&self, group: &str, current: Option<&str>) -> Option<Wallpaper> {
        let mut turns = self.matching(group);
        let at = turns.iter().position(|w| Some(w.id.as_str()) == current).map_or(0, |i| i + 1) % turns.len().max(1);
        (at < turns.len()).then(|| turns.swap_remove(at)).filter(|w| Some(w.id.as_str()) != current)
    }

    pub fn put(&self, w: &Wallpaper) -> io::Result<()> {
        write_atomic(&self.dir(&w.id)?.join(MANIFEST), &serde_json::to_vec_pretty(w)?)
    }

    /// Changes one wallpaper's manifest, reading and writing it under one lock.
    pub fn update(&self, id: &str, change: impl FnOnce(&mut Wallpaper)) -> io::Result<Wallpaper> {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut w = self.get(id)?;
        change(&mut w);
        self.put(&w)?;
        Ok(w)
    }

    pub fn exists(&self) -> bool {
        self.root.exists()
    }

    /// Everything on disk. Unreadable entries are skipped so one bad folder can't hide the rest.
    fn all(&self) -> impl Iterator<Item = Wallpaper> {
        let entries = fs::read_dir(&self.root).into_iter().flatten().flatten();
        entries.filter_map(|e| self.get(e.file_name().to_str()?).ok())
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Wallpaper> {
        let mut kept: Vec<Wallpaper> = self.all().filter(|w| !w.trying).collect();
        kept.sort_by(|a, b| b.added.cmp(&a.added).then_with(|| a.title.cmp(&b.title)));
        kept
    }

    /// The ones that were only being tried out.
    pub fn tries(&self) -> Vec<String> {
        self.all().filter(|w| w.trying).map(|w| w.id).collect()
    }

    /// Deletes a wallpaper unless it has been kept in the meantime.
    pub fn drop_try(&self, id: &str) -> io::Result<()> {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if self.get(id)?.trying { self.remove(id) } else { Ok(()) }
    }

    pub fn remove(&self, id: &str) -> io::Result<()> {
        let dir = self.dir(id)?;
        // Only ever delete a folder that really is one of ours.
        if !dir.join(MANIFEST).is_file() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such wallpaper"));
        }
        fs::remove_dir_all(dir)
    }

    /// Makes an unused id that still hints at the title.
    pub fn new_id(&self, title: &str) -> String {
        let mut slug = String::new();
        for c in title.chars().flat_map(char::to_lowercase) {
            if c.is_ascii_alphanumeric() {
                slug.push(c);
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
            if slug.len() >= 32 {
                break;
            }
        }
        let slug = match slug.trim_matches('-') {
            "" => "wallpaper",
            s => s,
        };
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        (0..)
            .map(|n| format!("{slug}-{:06x}", (nanos.wrapping_add(n) ^ (nanos >> 24)) & 0xff_ffff))
            .find(|id| !self.root.join(id).exists())
            .expect("the id space cannot be full")
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Library {
        Library::at(std::env::temp_dir().join(format!("lw-lib-{name}-{}", std::process::id())))
    }

    fn sample(id: String, added: u64) -> Wallpaper {
        Wallpaper {
            id, title: "T".into(), kind: Kind::Picture, source: "image.jpg".into(), depth: None, behind: None,
            thumbnail: None, effects: Effects::default(), favorite: false, collections: vec![], added, page: None, trying: false,
        }
    }

    #[test]
    fn wallpapers_take_turns() {
        let lib = temp("turns");
        assert_eq!(lib.next("all", None), None);
        for (i, id) in ["c", "b", "a"].iter().enumerate() {
            let mut w = sample(id.to_string(), i as u64);
            w.favorite = *id != "b";
            w.collections = vec!["Calm".into()];
            lib.put(&w).unwrap();
        }
        let next = |group: &str, now: Option<&str>| lib.next(group, now).map(|w| w.id);
        assert_eq!(next("all", None).as_deref(), Some("a"));
        assert_eq!(next("all", Some("a")).as_deref(), Some("b"));
        assert_eq!(next("all", Some("c")).as_deref(), Some("a"));
        assert_eq!(next("favorite", Some("a")).as_deref(), Some("c"));
        assert_eq!(next("in:Calm", Some("b")).as_deref(), Some("c"));
        assert_eq!((next("video", Some("a")), next("in:Gone", None)), (None, None));
        fs::remove_dir_all(lib.root).unwrap();
    }

    #[test]
    fn put_list_remove() {
        let lib = temp("crud");
        let (a, b) = (lib.new_id("Sunset!"), lib.new_id("山"));
        assert!(a.starts_with("sunset-") && b.starts_with("wallpaper-"));
        lib.put(&sample(a.clone(), 1)).unwrap();
        lib.put(&sample(b.clone(), 2)).unwrap();
        fs::create_dir_all(lib.root.join("junk")).unwrap();
        assert_eq!(lib.list().iter().map(|w| &w.id).collect::<Vec<_>>(), [&b, &a]);
        lib.remove(&a).unwrap();
        assert!(lib.remove("junk").is_err());
        assert_eq!(lib.list().len(), 1);
        fs::remove_dir_all(&lib.root).unwrap();
    }

    #[test]
    fn a_try_stays_out_of_the_library_until_it_is_kept() {
        let lib = temp("try");
        for id in ["a", "b"] {
            lib.put(&Wallpaper { trying: true, ..sample(id.into(), 1) }).unwrap();
        }
        assert_eq!((lib.list().len(), lib.tries().len(), lib.next("all", None)), (0, 2, None));
        lib.update("a", |w| w.trying = false).unwrap();
        lib.drop_try("a").unwrap();
        lib.drop_try("b").unwrap();
        assert_eq!((lib.list()[0].id.as_str(), lib.tries().len(), lib.get("b").is_err()), ("a", 0, true));
        fs::remove_dir_all(&lib.root).unwrap();
    }

    #[test]
    fn simultaneous_changes_all_survive() {
        let lib = temp("race");
        lib.put(&sample("a".into(), 1)).unwrap();
        std::thread::scope(|s| {
            for i in 0..16 {
                let lib = &lib;
                s.spawn(move || lib.update("a", |w| w.collections.push(i.to_string())).unwrap());
            }
        });
        assert_eq!(lib.get("a").unwrap().collections.len(), 16);
        fs::remove_dir_all(&lib.root).unwrap();
    }

    #[test]
    fn paths_cannot_escape() {
        let lib = temp("escape");
        for bad in ["..", "a/b", "a\\b", "", "C:"] {
            assert!(lib.dir(bad).is_err(), "{bad}");
        }
        for bad in ["../x.jpg", "C:\\x.jpg", "\\\\host\\x", "/x", "", "a.jpg:s"] {
            assert!(lib.file("ok", bad).is_none(), "{bad}");
        }
        assert!(lib.file("ok", "image.jpg").is_some());
    }
}
