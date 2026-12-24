//! Notices wallpapers saved from a website that was opened from here, so adding them takes
//! one click. It looks at names and sizes in the Downloads folder, only for a while, and only
//! after someone opened such a site.
use crate::import;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

const FOR: Duration = Duration::from_secs(30 * 60);
const EVERY: Duration = Duration::from_millis(1500);

/// When to stop looking. `None` while nobody is.
static UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

fn folder() -> Option<PathBuf> {
    // Safety: the string is ours to free once it has been copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let copy = path.to_string().ok();
        CoTaskMemFree(Some(path.as_ptr().cast()));
        copy.map(PathBuf::from)
    }
}

/// Starts looking, or goes on for longer if it already is.
pub fn watch(report: impl Fn(PathBuf) + Send + 'static) {
    let Some(folder) = folder() else { return };
    if UNTIL.lock().unwrap().replace(Instant::now() + FOR).is_some() {
        return;
    }
    let mut seen = Seen::new(&folder);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(EVERY);
            seen.arrivals(&folder).into_iter().for_each(&report);
            let mut until = UNTIL.lock().unwrap();
            if until.is_none_or(|t| t < Instant::now()) {
                *until = None;
                return;
            }
        }
    });
}

/// The files already accounted for, and the last size of those still growing.
struct Seen(HashMap<PathBuf, Option<u64>>);

impl Seen {
    fn new(folder: &Path) -> Self {
        Self(files(folder).map(|(path, _)| (path, None)).collect())
    }

    /// New files that have stopped growing. Browsers give a file its real name only when it is
    /// done, or keep an empty one in its place until then.
    fn arrivals(&mut self, folder: &Path) -> Vec<PathBuf> {
        let mut done = Vec::new();
        for (path, size) in files(folder) {
            let last = self.0.entry(path.clone()).or_insert(Some(0));
            if last.is_some_and(|last| last == size && size > 0) {
                *last = None;
                done.push(path);
            } else if last.is_some() {
                *last = Some(size);
            }
        }
        done
    }
}

fn files(folder: &Path) -> impl Iterator<Item = (PathBuf, u64)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.filter(|e| import::usable(&e.path())).filter_map(|e| Some((e.path(), e.metadata().ok().filter(|m| m.is_file())?.len())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_finished_new_wallpapers_are_noticed_and_only_once() {
        let dir = std::env::temp_dir().join(format!("lw-downloads-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, bytes: &[u8]| fs::write(dir.join(name), bytes).unwrap();
        write("old.mp4", b"old");
        let mut seen = Seen::new(&dir);
        write("new.mp4", b"");
        write("new.mp4.part", b"half");
        write("report.pdf", b"text");
        assert!(seen.arrivals(&dir).is_empty() && seen.arrivals(&dir).is_empty());
        write("new.mp4", b"all of it");
        assert!(seen.arrivals(&dir).is_empty());
        assert_eq!(seen.arrivals(&dir), [dir.join("new.mp4")]);
        assert!(seen.arrivals(&dir).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
