//! One-click looks: the ones that come with the app, and the ones people save themselves.
//! These are the main way people use effects; sliders come second.
use crate::{effects::Effects, fsutil::write_atomic, paths};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path, sync::Mutex};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mood {
    pub id: String,
    pub name: String,
    pub effects: Effects,
}

pub fn moods() -> Vec<Mood> {
    let base = Effects { parallax: 0.55, drift: 0.45, wind: 0.4, ..Effects::default() };
    let warm = [1.0, 0.82, 0.55];
    let cool = [0.72, 0.84, 1.0];
    let mood = |id: &str, name: &str, effects| Mood { id: id.into(), name: name.into(), effects };
    vec![
        mood("depth", "Alive", Effects { glow: 0.2, ..base.clone() }),
        mood("golden", "Golden hour", Effects {
            rays: 0.65, motes: 0.35, glow: 0.3, warmth: 0.67, brightness: 0.52, vignette: 0.25, tint: warm,
            ..base.clone()
        }),
        mood("sunset", "Sunset", Effects {
            wash: 0.5, rays: 0.2, glow: 0.7, warmth: 0.62, brightness: 0.45, contrast: 0.56, saturation: 0.58, vignette: 0.35,
            tint: [1.0, 0.52, 0.3], ..base.clone()
        }),
        mood("rain", "Rainy night", Effects {
            rain: 0.7, fog: 0.2, glow: 0.8, warmth: 0.37, brightness: 0.35, saturation: 0.48, vignette: 0.35,
            tint: cool, ..base.clone()
        }),
        mood("window", "Rain on glass", Effects {
            glass: 0.65, rain: 0.2, glow: 0.8, warmth: 0.42, brightness: 0.41, vignette: 0.3, tint: cool,
            parallax: 0.3, ..base.clone()
        }),
        mood("storm", "Storm", Effects {
            rain: 0.95, lightning: 0.6, fog: 0.4, wind: 0.9, warmth: 0.36, brightness: 0.32, saturation: 0.4,
            vignette: 0.45, tint: cool, ..base.clone()
        }),
        mood("snow", "Snowfall", Effects {
            snow: 0.65, fog: 0.2, glow: 0.25, warmth: 0.42, tint: [0.92, 0.96, 1.0], ..base.clone()
        }),
        mood("blizzard", "Blizzard", Effects {
            snow: 1.0, fog: 0.75, wind: 1.0, glow: 0.5, warmth: 0.36, brightness: 0.45, saturation: 0.36, vignette: 0.25,
            tint: [0.86, 0.93, 1.0], ..base.clone()
        }),
        mood("aurora", "Northern lights", Effects {
            aurora: 0.8, stars: 0.45, glow: 0.5, warmth: 0.41, brightness: 0.34, vignette: 0.3, tint: [0.45, 1.0, 0.78], ..base.clone()
        }),
        mood("stars", "Shooting stars", Effects {
            stars: 0.85, glow: 0.7, warmth: 0.36, brightness: 0.29, saturation: 0.53, vignette: 0.35, tint: cool, ..base.clone()
        }),
        mood("fireworks", "Fireworks", Effects {
            fireworks: 0.75, glow: 0.7, warmth: 0.45, brightness: 0.31, saturation: 0.55, vignette: 0.3, tint: warm, ..base.clone()
        }),
        mood("mist", "Morning mist", Effects {
            fog: 0.65, rays: 0.3, saturation: 0.44, tint: [1.0, 0.94, 0.86], ..base.clone()
        }),
        mood("blossom", "Cherry blossom", Effects {
            petals: 0.6, rays: 0.2, glow: 0.35, warmth: 0.53, saturation: 0.54, tint: [1.0, 0.7, 0.8], ..base.clone()
        }),
        mood("autumn", "Falling leaves", Effects {
            petals: 0.5, rays: 0.35, fog: 0.12, warmth: 0.66, saturation: 0.53, vignette: 0.25, tint: [0.95, 0.45, 0.14],
            ..base.clone()
        }),
        mood("heat", "Heatwave", Effects {
            ripples: 0.3, rays: 0.45, glow: 0.45, motes: 0.2, warmth: 0.76, brightness: 0.54, contrast: 0.54, tint: [1.0, 0.74, 0.4],
            ..base.clone()
        }),
        mood("embers", "Embers", Effects {
            embers: 0.65, glow: 0.6, fog: 0.15, warmth: 0.68, brightness: 0.35, vignette: 0.5, tint: [1.0, 0.5, 0.18],
            ..base.clone()
        }),
        mood("fireflies", "Fireflies", Effects {
            motes: 0.75, cursor_light: 0.35, glow: 0.6, brightness: 0.36, vignette: 0.4,
            tint: [1.0, 0.86, 0.4], ..base.clone()
        }),
        mood("lantern", "Lantern", Effects {
            cursor_light: 0.9, glow: 0.5, brightness: 0.29, vignette: 0.5, motes: 0.15, tint: warm, ..base.clone()
        }),
        mood("underwater", "Underwater", Effects {
            caustics: 0.7, ripples: 0.55, bubbles: 0.55, fog: 0.45, rays: 0.25, wash: 0.6, warmth: 0.42, brightness: 0.43, vignette: 0.45,
            tint: [0.22, 0.66, 1.0], ..base.clone()
        }),
        mood("dream", "Daydream", Effects {
            soften: 0.6, wash: 0.25, glow: 0.75, motes: 0.4, rays: 0.15, brightness: 0.54, contrast: 0.44, saturation: 0.56, warmth: 0.55,
            tint: [1.0, 0.78, 0.9], ..base.clone()
        }),
        mood("neon", "City lights", Effects {
            glow: 1.0, rain: 0.25, saturation: 0.64, brightness: 0.35, warmth: 0.44, vignette: 0.4, tint: [0.85, 0.6, 1.0],
            ..base.clone()
        }),
        mood("vapor", "Vaporwave", Effects {
            wash: 0.7, glow: 0.8, tape: 0.25, stars: 0.4, saturation: 0.62, contrast: 0.55, brightness: 0.46, vignette: 0.25,
            tint: [1.0, 0.42, 0.8], ..base.clone()
        }),
        mood("tape", "Old tape", Effects {
            tape: 0.8, grain: 0.4, glow: 0.4, saturation: 0.6, contrast: 0.46, warmth: 0.54, vignette: 0.4, ..base.clone()
        }),
        mood("noir", "Film noir", Effects {
            saturation: 0.0, contrast: 0.7, grain: 0.55, rain: 0.45, fog: 0.2, glow: 0.4, brightness: 0.43, vignette: 0.6, tint: [1.0; 3],
            ..base.clone()
        }),
        mood("pixel", "Pixel art", Effects { pixels: 0.7, glow: 0.35, saturation: 0.6, contrast: 0.55, ..base }),
    ]
}

/// Picks a mood from the picture's average look, for the instant result after a drop.
/// `luma` and `saturation` are 0..=1; `warmth` is average red minus average blue.
pub fn suggest(luma: f32, saturation: f32, warmth: f32) -> &'static str {
    if luma > 0.62 && saturation < 0.25 {
        "snow"
    } else if luma < 0.3 && warmth < 0.0 {
        "rain"
    } else if luma < 0.3 {
        "fireflies"
    } else if warmth > 0.06 {
        "golden"
    } else if saturation < 0.3 {
        "mist"
    } else {
        "depth"
    }
}

/// The effects of a mood that comes with the app.
pub fn effects_of(id: &str) -> Effects {
    moods().into_iter().find(|m| m.id == id).map(|m| m.effects).unwrap_or_default()
}

/// The moods someone saved, oldest first. A damaged file counts as none.
pub fn own() -> Vec<Mood> {
    read(&paths::moods_file())
}

/// Saves a look under a name. Using a name again replaces that mood.
pub fn save_own(name: &str, effects: Effects) -> io::Result<Vec<Mood>> {
    save(&paths::moods_file(), name, effects)
}

pub fn remove_own(id: &str) -> io::Result<Vec<Mood>> {
    change(&paths::moods_file(), |moods| moods.retain(|m| m.id != id))
}

fn read(file: &Path) -> Vec<Mood> {
    let mut moods: Vec<Mood> = fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    for mood in &mut moods {
        mood.effects = std::mem::take(&mut mood.effects).sanitized();
    }
    moods
}

fn change(file: &Path, change: impl FnOnce(&mut Vec<Mood>)) -> io::Result<Vec<Mood>> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut moods = read(file);
    change(&mut moods);
    write_atomic(file, &serde_json::to_vec_pretty(&moods)?)?;
    Ok(moods)
}

fn save(file: &Path, name: &str, effects: Effects) -> io::Result<Vec<Mood>> {
    let name: String = name.trim().chars().take(40).collect();
    if name.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a mood needs a name"));
    }
    let effects = effects.sanitized();
    change(file, |moods| match moods.iter_mut().find(|m| m.name.to_lowercase() == name.to_lowercase()) {
        Some(mood) => mood.effects = effects,
        None => {
            let next = moods.iter().filter_map(|m| m.id.strip_prefix("own-")?.parse::<u32>().ok()).max().map_or(1, |n| n.saturating_add(1));
            moods.push(Mood { id: format!("own-{next}"), name, effects });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mood_moves_and_every_suggestion_exists() {
        let moods = moods();
        for (i, m) in moods.iter().enumerate() {
            assert!(!m.effects.is_still(), "{} does nothing", m.id);
            assert_eq!(m.effects, m.effects.clone().sanitized(), "{} is out of range", m.id);
            assert!(moods[..i].iter().all(|other| other.id != m.id && other.name != m.name && other.effects != m.effects), "{} is there twice", m.id);
        }
        for l in 0..=10 {
            for s in 0..=10 {
                for w in -5..=5 {
                    let id = suggest(l as f32 / 10.0, s as f32 / 10.0, w as f32 / 10.0);
                    assert!(moods.iter().any(|m| m.id == id), "{id} missing");
                }
            }
        }
    }

    #[test]
    fn own_moods_are_kept_replaced_and_removed() {
        let file = std::env::temp_dir().join(format!("lw-moods-{}.json", std::process::id()));
        let look = |rain| Effects { rain, ..Effects::default() };
        save(&file, " Cosy ", look(0.2)).unwrap();
        save(&file, "Wild", look(9.0)).unwrap();
        let moods = save(&file, "cosy", look(0.4)).unwrap();
        assert_eq!(moods, read(&file));
        assert_eq!(moods.iter().map(|m| (m.id.as_str(), m.name.as_str(), m.effects.rain)).collect::<Vec<_>>(), [("own-1", "Cosy", 0.4), ("own-2", "Wild", 1.0)]);
        assert!(save(&file, "  ", look(0.1)).is_err());
        change(&file, |moods| moods.retain(|m| m.id != "own-1")).unwrap();
        assert_eq!(save(&file, "New", look(0.1)).unwrap()[1].id, "own-3");
        fs::write(&file, "nonsense").unwrap();
        assert!(read(&file).is_empty());
        fs::remove_file(file).unwrap();
    }
}
