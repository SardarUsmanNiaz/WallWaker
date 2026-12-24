//! Lines frames up with the screen's refresh so motion has an even rhythm.
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo},
    System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
};

/// Where the desktop's refresh ticks fall on the clock.
#[derive(Debug, Clone, Copy)]
pub struct Beat {
    origin: Instant,
    period: Duration,
}

impl Beat {
    pub fn now() -> Self {
        let now = Instant::now();
        let fallback = Self { origin: now, period: Duration::from_nanos(16_666_667) };
        let mut info = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
        let (mut qpc, mut freq) = (0i64, 0i64);
        unsafe {
            if DwmGetCompositionTimingInfo(HWND::default(), &mut info).is_err()
                || QueryPerformanceCounter(&mut qpc).is_err()
                || QueryPerformanceFrequency(&mut freq).is_err()
            {
                return fallback;
            }
        }
        let (period, vblank) = (info.qpcRefreshPeriod, info.qpcVBlank);
        let seconds = period as f64 / freq as f64;
        if !(0.001..0.1).contains(&seconds) {
            return fallback;
        }
        let since = (qpc as u64).saturating_sub(vblank) as f64 / freq as f64;
        let origin = now.checked_sub(Duration::from_secs_f64(since.min(1.0))).unwrap_or(now);
        Self { origin, period: Duration::from_secs_f64(seconds) }
    }

    /// The first moment at or after `t` that sits just past a refresh.
    pub fn align(&self, t: Instant) -> Instant {
        const SETTLE: Duration = Duration::from_micros(1500);
        let period = self.period.as_secs_f64();
        let elapsed = t.saturating_duration_since(self.origin + SETTLE).as_secs_f64();
        // The small allowance stops rounding from pushing us a whole refresh later.
        let ticks = (elapsed / period - 0.25).ceil().max(0.0);
        self.origin + Duration::from_secs_f64(ticks * period) + SETTLE
    }

    /// When to draw again after a frame that was due at `due`. Stepping from the planned
    /// time, not the actual one, keeps small wake-up delays from adding up.
    pub fn after(&self, due: Instant, now: Instant, fps: u32) -> Instant {
        let next = self.align(due + self.interval(fps));
        if next > now { next } else { self.align(now + self.period / 2) }
    }

    /// Time between frames for a wanted rate: always a whole number of refreshes.
    pub fn interval(&self, fps: u32) -> Duration {
        let period = self.period.as_secs_f64();
        let ticks = (1.0 / fps.max(1) as f64 / period).round().max(1.0);
        Duration::from_secs_f64(ticks * period)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_frames_never_skip_or_double() {
        for (hz, fps, expected) in [(60.0, 30, 2), (59.95, 60, 1), (144.0, 30, 5), (165.0, 60, 3), (60.0, 20, 3), (240.0, 60, 4), (360.0, 30, 12), (500.0, 60, 8)] {
            let beat = Beat { origin: Instant::now(), period: Duration::from_secs_f64(1.0 / hz) };
            let mut due = beat.align(beat.origin);
            for _ in 0..500 {
                let next = beat.align(due + beat.interval(fps));
                let ticks = (next - due).as_secs_f64() * hz;
                assert!((ticks - expected as f64).abs() < 1e-3, "{hz} Hz at {fps}: {ticks}");
                due = next;
            }
        }
    }

    #[test]
    fn late_wakeups_do_not_drift_and_long_gaps_do_not_burst() {
        let beat = Beat { origin: Instant::now(), period: Duration::from_secs_f64(1.0 / 240.0) };
        let start = beat.align(beat.origin);
        let mut due = start;
        for i in 0..240u32 {
            due = beat.after(due, due + Duration::from_micros((i as u64 * 37) % 3000), 30);
        }
        assert!(((due - start).as_secs_f64() - 8.0).abs() < 0.01);
        let now = due + Duration::from_secs(5);
        let next = beat.after(due, now, 30);
        assert!(next > now && next - now < Duration::from_millis(10));
    }
}
