use lw_core::effects::{Effects, light_at};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Mirrors the `Frame` buffer in `shaders/common.hlsl`.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, Default)]
pub struct Constants {
    pub res: [f32; 2],
    pub mouse: [f32; 2],
    pub uv_scale: [f32; 2],
    pub sun: [f32; 2],
    pub audio: [f32; 3],
    pub time: f32,
    pub tint: [f32; 3],
    pub lod: f32,
    pub parallax: f32,
    pub drift: f32,
    pub rain: f32,
    pub glass: f32,
    pub snow: f32,
    pub fog: f32,
    pub rays: f32,
    pub cursor_light: f32,
    pub motes: f32,
    pub lightning: f32,
    pub vignette: f32,
    pub brightness: f32,
    pub saturation: f32,
    pub warmth: f32,
    pub has_depth: f32,
    pub fade: f32,
    pub petals: f32,
    pub embers: f32,
    pub glow: f32,
    pub wind: f32,
    pub has_behind: f32,
    pub behind_step: f32,
    pub depth_texel: [f32; 2],
    pub aurora: f32,
    pub stars: f32,
    pub fireworks: f32,
    pub bubbles: f32,
    pub ripples: f32,
    pub caustics: f32,
    pub soften: f32,
    pub grain: f32,
    pub tape: f32,
    pub pixels: f32,
    pub contrast: f32,
    pub hue: f32,
    pub wash: f32,
    pub unused: [f32; 3],
}

const _: () = assert!(size_of::<Constants>() == 224);

fn local_hour() -> f32 {
    let t = unsafe { GetLocalTime() };
    t.wHour as f32 + t.wMinute as f32 / 60.0 + t.wSecond as f32 / 3600.0
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

impl Constants {
    pub fn set_effects(&mut self, fx: &Effects) {
        self.tint = fx.tint.map(linear);
        self.parallax = fx.parallax;
        self.drift = fx.drift;
        self.rain = fx.rain;
        self.glass = fx.glass;
        self.snow = fx.snow;
        self.fog = fx.fog;
        self.rays = fx.rays;
        self.cursor_light = fx.cursor_light;
        self.motes = fx.motes;
        self.lightning = fx.lightning;
        self.petals = fx.petals;
        self.embers = fx.embers;
        self.glow = fx.glow;
        self.wind = fx.wind;
        self.vignette = fx.vignette;
        self.aurora = fx.aurora;
        self.stars = fx.stars;
        self.fireworks = fx.fireworks;
        self.bubbles = fx.bubbles;
        self.ripples = fx.ripples;
        self.caustics = fx.caustics;
        self.soften = fx.soften;
        self.grain = fx.grain;
        self.tape = fx.tape;
        self.pixels = fx.pixels;
        self.contrast = fx.contrast;
        self.hue = fx.hue;
        self.wash = fx.wash;
        self.brightness = fx.brightness;
        self.saturation = fx.saturation;
        self.warmth = fx.warmth;
        if fx.daylight > 0.0 {
            let [light, color, warm] = light_at(local_hour());
            self.brightness += light * fx.daylight;
            self.saturation += color * fx.daylight;
            self.warmth += warm * fx.daylight;
        }
    }
}

/// How much of the source to show on each axis so it covers `dst` without stretching.
pub fn cover(src: (u32, u32), dst: (u32, u32)) -> [f32; 2] {
    let src_aspect = src.0.max(1) as f32 / src.1.max(1) as f32;
    let dst_aspect = dst.0.max(1) as f32 / dst.1.max(1) as f32;
    if src_aspect > dst_aspect { [dst_aspect / src_aspect, 1.0] } else { [1.0, src_aspect / dst_aspect] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_the_longer_side_only() {
        assert_eq!(cover((1920, 1080), (2560, 1440)), [1.0, 1.0]);
        assert_eq!(cover((2000, 1000), (1000, 1000)), [0.5, 1.0]);
        assert_eq!(cover((1000, 2000), (1000, 1000)), [1.0, 0.5]);
        assert!(cover((0, 0), (0, 0)).iter().all(|v| v.is_finite()));
    }
}
