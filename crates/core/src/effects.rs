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
    /// Northern lights, in the sky or whatever is furthest away.
    pub aurora: f32,
    /// Stars, and now and then one that falls.
    pub stars: f32,
    pub fireworks: f32,
    pub bubbles: f32,
    /// Bends the picture like water, or like hot air.
    pub ripples: f32,
    /// The net of light that waves throw on whatever is under water.
    pub caustics: f32,
    /// Blurs what is far away.
    pub soften: f32,
    /// Film grain.
    pub grain: f32,
    /// Lines, wobble and stray colour, like an old video tape.
    pub tape: f32,
    /// Draws everything in large blocks and few colours.
    pub pixels: f32,
    /// Paints everything in shades of `tint`, with shadows a little further round the wheel.
    pub wash: f32,
    /// Neutral at 0.5 for these five.
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub warmth: f32,
    /// Turns every colour round the colour wheel.
    pub hue: f32,
    /// 0.5 is normal speed.
    pub speed: f32,
    /// Colour of light, motes and `wash`, sRGB.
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
            aurora: 0.0,
            stars: 0.0,
            fireworks: 0.0,
            bubbles: 0.0,
            ripples: 0.0,
            caustics: 0.0,
            soften: 0.0,
            grain: 0.0,
            tape: 0.0,
            pixels: 0.0,
            wash: 0.0,
            brightness: 0.5,
            contrast: 0.5,
            saturation: 0.5,
            warmth: 0.5,
            hue: 0.5,
            speed: 0.5,
            tint: [1.0, 0.82, 0.55],
        }
    }
}

impl Effects {
    /// Every amount, with the value to fall back on.
    fn amounts(&mut self) -> [(&mut f32, f32); 34] {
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
            (&mut self.aurora, 0.0),
            (&mut self.stars, 0.0),
            (&mut self.fireworks, 0.0),
            (&mut self.bubbles, 0.0),
            (&mut self.ripples, 0.0),
            (&mut self.caustics, 0.0),
            (&mut self.soften, 0.0),
            (&mut self.grain, 0.0),
            (&mut self.tape, 0.0),
            (&mut self.pixels, 0.0),
            (&mut self.wash, 0.0),
            (&mut self.brightness, 0.5),
            (&mut self.contrast, 0.5),
            (&mut self.saturation, 0.5),
            (&mut self.warmth, 0.5),
            (&mut self.hue, 0.5),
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
            self.aurora,
            self.stars,
            self.fireworks,
            self.bubbles,
            self.ripples,
            self.caustics,
        ]
        .iter()
        .all(|v| *v <= 0.0)
    }

    /// True when the output is just the input, so a video can skip the shader.
    pub fn is_neutral(&self) -> bool {
        self.is_still()
            && [self.vignette, self.daylight, self.soften, self.grain, self.tape, self.pixels, self.wash].iter().all(|v| *v <= 0.0)
            && [self.brightness, self.contrast, self.saturation, self.warmth, self.hue]
                .iter()
                .all(|v| (v - 0.5).abs() < 0.004)
    }

    pub fn needs_audio(&self) -> bool {
        self.music > 0.0 && !self.is_still()
    }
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
        for fx in [Effects { hue: 0.7, ..Effects::default() }, Effects { pixels: 0.3, ..Effects::default() }] {
            assert!(fx.is_still() && !fx.is_neutral());
        }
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
}
