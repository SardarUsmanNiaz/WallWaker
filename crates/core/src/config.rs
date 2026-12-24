use crate::{fsutil::write_atomic, paths};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatteryMode {
    /// Keep moving at a lower frame rate.
    #[default]
    Reduce,
    Sleep,
    Ignore,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Upper limit. Ambient motion runs at 30 or less; only mouse movement uses the rest.
    pub max_fps: u32,
    pub sleep_in_games: bool,
    /// Sleep when no more than this percentage of a monitor's desktop is showing.
    pub min_visible_percent: u32,
    pub battery: BatteryMode,
    pub start_with_windows: bool,
    /// Minutes until the next wallpaper takes over. 0 keeps the one that was chosen.
    pub change_every: u32,
    /// Which wallpapers take turns: see `Library::matching`.
    pub change_among: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_fps: 60,
            sleep_in_games: true,
            min_visible_percent: 3,
            battery: BatteryMode::Reduce,
            start_with_windows: false,
            change_every: 0,
            change_among: "all".into(),
        }
    }
}

impl Settings {
    pub fn fps(&self) -> u32 {
        self.max_fps.clamp(5, 240)
    }

    /// Time between wallpapers in milliseconds, at most a week.
    pub fn change_ms(&self) -> Option<u32> {
        (self.change_every > 0).then(|| self.change_every.min(7 * 24 * 60) * 60_000)
    }

    pub fn min_visible(&self) -> f32 {
        self.min_visible_percent.min(90) as f32 / 100.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    /// Wallpaper id for any monitor without its own entry.
    pub default_wallpaper: Option<String>,
    /// Stable monitor id to wallpaper id.
    pub monitors: BTreeMap<String, String>,
}

impl Config {
    pub fn wallpaper_for(&self, monitor: &str) -> Option<&str> {
        self.monitors.get(monitor).or(self.default_wallpaper.as_ref()).map(String::as_str)
    }

    /// `None` sets every monitor.
    pub fn assign(&mut self, monitor: Option<&str>, wallpaper: &str) {
        match monitor {
            Some(m) => {
                self.monitors.insert(m.to_owned(), wallpaper.to_owned());
            }
            None => {
                self.monitors.clear();
                self.default_wallpaper = Some(wallpaper.to_owned());
            }
        }
    }

    pub fn forget(&mut self, wallpaper: &str) {
        self.monitors.retain(|_, w| w != wallpaper);
        if self.default_wallpaper.as_deref() == Some(wallpaper) {
            self.default_wallpaper = None;
        }
    }

    pub fn load() -> Self {
        Self::load_from(&paths::config_file())
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&paths::config_file())
    }

    /// A missing file means defaults. A damaged one is set aside, not overwritten.
    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else { return Self::default() };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            let _ = fs::rename(path, path.with_extension("damaged.json"));
            Self::default()
        })
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assignment_rules() {
        let mut c = Config::default();
        c.assign(None, "a");
        c.assign(Some("m2"), "b");
        assert_eq!((c.wallpaper_for("m1"), c.wallpaper_for("m2")), (Some("a"), Some("b")));
        c.forget("b");
        assert_eq!(c.wallpaper_for("m2"), Some("a"));
        c.assign(Some("m2"), "b");
        c.assign(None, "c");
        assert_eq!(c.wallpaper_for("m2"), Some("c"));
    }

    #[test]
    fn round_trip_and_damaged_file() {
        let dir = std::env::temp_dir().join(format!("lw-config-{}", std::process::id()));
        let file = dir.join("config.json");
        let mut c = Config::default();
        c.assign(Some("m"), "x");
        c.save_to(&file).unwrap();
        assert_eq!(Config::load_from(&file), c);
        fs::write(&file, "{ not json").unwrap();
        assert_eq!(Config::load_from(&file), Config::default());
        assert!(dir.join("config.damaged.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn silly_settings_are_bounded() {
        let s = Settings { max_fps: 0, min_visible_percent: 500, ..Settings::default() };
        assert_eq!(s.fps(), 5);
        assert_eq!(s.change_ms(), None);
        assert_eq!(Settings { change_every: u32::MAX, ..s.clone() }.change_ms(), Some(604_800_000));
        assert!(s.min_visible() <= 0.9);
    }
}
