//! What makes a still picture move. Every amount is 0..=1 and 0 means off.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    /// How far the picture shifts with the mouse, using its depth map.
    pub parallax: f32,
    /// Slow camera movement when the mouse is still.
    pub drift: f32,
    pub rain: f32,
    /// Droplets running down the screen as if it were a window.
    pub glass: f32,
    pub snow: f32,
    pub fog: f32,
    /// Shafts of light from above.
    pub rays: f32,
    /// A light that follows the mouse and shades the picture using its depth.
    pub cursor_light: f32,
    /// Fireflies or dust, depending on `tint`.
    pub motes: f32,
    pub lightning: f32,
    /// Blossom petals or autumn leaves, depending on `tint`.
    pub petals: f32,
    /// Sparks rising from below.
    pub embers: f32,
    /// Lights in the picture bloom and flicker.
    pub glow: f32,
    /// Clouds drift across the sky.
    pub wind: f32,
    /// Light follows the clock: warm mornings, dim nights.
    pub daylight: f32,
    /// How strongly everything reacts to what is playing.
    pub music: f32,
    pub vignette: f32,
    /// Neutral at 0.5 for these three.
    pub brightness: f32,
    pub saturation: f32,
    pub warmth: f32,
    /// 0.5 is normal speed.
    pub speed: f32,
    /// Colour of light and motes, sRGB.
    pub tint: [f32; 3],
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            parallax: 0.0,
            drift: 0.0,
            rain: 0.0,
            glass: 0.0,
            snow: 0.0,
            fog: 0.0,
            rays: 0.0,
            cursor_light: 0.0,
            motes: 0.0,
            lightning: 0.0,
            petals: 0.0,
            embers: 0.0,
            glow: 0.0,
            wind: 0.0,
            daylight: 0.0,
            music: 0.0,
            vignette: 0.0,
            brightness: 0.5,
            saturation: 0.5,
            warmth: 0.5,
            speed: 0.5,
            tint: [1.0, 0.82, 0.55],
        }
    }
}

impl Effects {
    /// Every amount, with the value to fall back on.
    fn amounts(&mut self) -> [(&mut f32, f32); 21] {
        [
            (&mut self.parallax, 0.0),
            (&mut self.drift, 0.0),
            (&mut self.rain, 0.0),
            (&mut self.glass, 0.0),
            (&mut self.snow, 0.0),
            (&mut self.fog, 0.0),
            (&mut self.rays, 0.0),
            (&mut self.cursor_light, 0.0),
            (&mut self.motes, 0.0),
            (&mut self.lightning, 0.0),
            (&mut self.petals, 0.0),
            (&mut self.embers, 0.0),
            (&mut self.glow, 0.0),
            (&mut self.wind, 0.0),
            (&mut self.daylight, 0.0),
            (&mut self.music, 0.0),
            (&mut self.vignette, 0.0),
            (&mut self.brightness, 0.5),
            (&mut self.saturation, 0.5),
            (&mut self.warmth, 0.5),
            (&mut self.speed, 0.5),
        ]
    }

    /// Values come from files and from the pipe, so never trust their range.
    pub fn sanitized(mut self) -> Self {
        for (value, fallback) in self.amounts() {
            *value = if value.is_finite() { value.clamp(0.0, 1.0) } else { fallback };
        }
        for channel in &mut self.tint {
            *channel = if channel.is_finite() { channel.clamp(0.0, 1.0) } else { 1.0 };
        }
        self
    }

    /// Moves part of the way to another look, so changes melt instead of snapping.
    /// Returns true once it has arrived.
    pub fn approach(&mut self, goal: &Self, part: f32) -> bool {
        let mut goal = goal.clone();
        let mut far = 0.0f32;
        for ((value, _), (end, _)) in self.amounts().into_iter().zip(goal.amounts()) {
            *value += (*end - *value) * part;
            far = far.max((*end - *value).abs());
        }
        for (value, end) in self.tint.iter_mut().zip(goal.tint) {
            *value += (end - *value) * part;
            far = far.max((end - *value).abs());
        }
        if far < 0.004 {
            *self = goal;
        }
        far < 0.004
    }

    /// Seconds of movement per second of real time.
    pub fn pace(&self) -> f64 {
        (self.speed as f64 * 2.0).powf(1.5)
    }

    /// True when the picture would never change, so one frame is enough.
    pub fn is_still(&self) -> bool {
        [
            self.parallax,
            self.drift,
            self.rain,
            self.glass,
            self.snow,
            self.fog,
            self.rays,
            self.cursor_light,
            self.motes,
            self.lightning,
            self.petals,
            self.embers,
            self.glow,
            self.wind,
        ]
        .iter()
        .all(|v| *v <= 0.0)
    }

    /// True when the output is just the input, so a video can skip the shader.
    pub fn is_neutral(&self) -> bool {
        self.is_still()
            && self.vignette <= 0.0
            && self.daylight <= 0.0
            && [self.brightness, self.saturation, self.warmth]
                .iter()
                .all(|v| (v - 0.5).abs() < 0.004)
    }

    pub fn needs_audio(&self) -> bool {
        self.music > 0.0 && !self.is_still()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Mood {
    pub id: &'static str,
    pub name: &'static str,
    pub effects: Effects,
}

/// How the light of day changes a picture at an hour (0..24): added to brightness, saturation
/// and warmth. Midday is the picture as it is.
pub fn light_at(hour: f32) -> [f32; 3] {
    // Night, first light, morning, midday, golden evening, dusk, night.
    const DAY: [(f32, [f32; 3]); 10] = [
        (0.0, [-0.17, -0.10, -0.10]),
        (4.5, [-0.17, -0.10, -0.10]),
        (6.5, [-0.05, -0.02, 0.10]),
        (9.0, [0.0, 0.0, 0.02]),
        (11.0, [0.0, 0.0, 0.0]),
        (16.0, [0.0, 0.0, 0.0]),
        (18.5, [-0.02, 0.05, 0.16]),
        (20.0, [-0.09, 0.0, 0.05]),
        (22.0, [-0.15, -0.08, -0.09]),
        (24.0, [-0.17, -0.10, -0.10]),
    ];
    let hour = hour.rem_euclid(24.0);
    let next = DAY.iter().position(|(h, _)| *h > hour).unwrap_or(DAY.len() - 1);
    let ((h0, a), (h1, b)) = (DAY[next - 1], DAY[next]);
    let t = (hour - h0) / (h1 - h0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// One-click looks. These are the main way people use effects; sliders come second.
pub fn moods() -> Vec<Mood> {
    let base = Effects { parallax: 0.55, drift: 0.45, wind: 0.4, ..Effects::default() };
    let warm = [1.0, 0.82, 0.55];
    let cool = [0.72, 0.84, 1.0];
    let mood = |id, name, effects| Mood { id, name, effects };
    vec![
        mood("depth", "Alive", Effects { glow: 0.2, ..base.clone() }),
        mood("golden", "Golden hour", Effects {
            rays: 0.65, motes: 0.35, glow: 0.3, warmth: 0.67, brightness: 0.52, vignette: 0.25, tint: warm,
            ..base.clone()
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
        mood("embers", "Embers", Effects {
            embers: 0.65, glow: 0.6, fog: 0.15, warmth: 0.68, brightness: 0.35, vignette: 0.5, tint: [1.0, 0.5, 0.18],
            ..base.clone()
        }),
        mood("fireflies", "Fireflies", Effects {
            motes: 0.75, cursor_light: 0.35, glow: 0.6, brightness: 0.36, vignette: 0.4,
            tint: [1.0, 0.86, 0.4], ..base.clone()
        }),
        mood("neon", "City lights", Effects {
            glow: 1.0, rain: 0.25, saturation: 0.64, brightness: 0.35, warmth: 0.44, vignette: 0.4, tint: [0.85, 0.6, 1.0],
            ..base.clone()
        }),
        mood("lantern", "Lantern", Effects {
            cursor_light: 0.9, glow: 0.5, brightness: 0.29, vignette: 0.5, motes: 0.15, tint: warm, ..base
        }),
    ]
}

/// Picks a mood from the picture's average look, for the instant result after a drop.
/// `luma` and `saturation` are 0..=1; `warmth` is average red minus average blue.
pub fn suggest_mood(luma: f32, saturation: f32, warmth: f32) -> &'static str {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_changes_nothing() {
        assert!(Effects::default().is_neutral());
        assert!(!Effects::default().needs_audio());
    }

    #[test]
    fn grading_alone_is_still_but_not_neutral() {
        let fx = Effects { warmth: 0.8, ..Effects::default() };
        assert!(fx.is_still() && !fx.is_neutral());
    }

    #[test]
    fn bad_numbers_are_repaired() {
        let fx = Effects { rain: f32::NAN, fog: 9.0, brightness: f32::INFINITY, ..Effects::default() };
        let fx = fx.sanitized();
        assert_eq!((fx.rain, fx.fog, fx.brightness), (0.0, 1.0, 0.5));
    }

    #[test]
    fn looks_melt_into_each_other_and_arrive() {
        let mut now = Effects::default();
        let goal = Effects { rain: 1.0, tint: [0.0, 0.0, 1.0], ..Effects::default() };
        assert!(!now.approach(&goal, 0.3));
        assert!(now.rain > 0.2 && now.rain < 0.4);
        assert!((0..40).any(|_| now.approach(&goal, 0.3)));
        assert_eq!(now, goal);
    }

    #[test]
    fn the_day_has_no_jumps() {
        assert_eq!(light_at(12.0), [0.0; 3]);
        assert!(light_at(1.0)[0] < -0.1 && light_at(18.5)[2] > 0.1);
        for minute in 0..24 * 60 {
            let (a, b) = (light_at(minute as f32 / 60.0), light_at((minute + 1) as f32 / 60.0));
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.003), "jump at minute {minute}");
        }
    }

    #[test]
    fn unknown_and_missing_fields_are_accepted() {
        let fx: Effects = serde_json::from_str(r#"{"rain":0.5,"future":1}"#).unwrap();
        assert_eq!((fx.rain, fx.brightness), (0.5, 0.5));
    }

    #[test]
    fn every_mood_moves_and_every_suggestion_exists() {
        let moods = moods();
        for m in &moods {
            assert!(!m.effects.is_still(), "{} does nothing", m.id);
            assert_eq!(m.effects, m.effects.clone().sanitized(), "{} is out of range", m.id);
        }
        for l in 0..=10 {
            for s in 0..=10 {
                for w in -5..=5 {
                    let id = suggest_mood(l as f32 / 10.0, s as f32 / 10.0, w as f32 / 10.0);
                    assert!(moods.iter().any(|m| m.id == id), "{id} missing");
                }
            }
        }
    }
}
