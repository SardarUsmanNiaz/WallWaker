//! Decides whether a monitor's wallpaper should run, given what is going on.
use crate::config::{BatteryMode, Settings};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Situation {
    pub locked: bool,
    pub display_off: bool,
    pub on_battery: bool,
    pub battery_saver: bool,
    /// The user pressed pause.
    pub paused_by_user: bool,
    /// A full-screen app or game is in front, on any monitor.
    pub fullscreen_app: bool,
    /// How much of this monitor's desktop can be seen, 0..=1.
    pub visible: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepReason {
    User,
    Locked,
    DisplayOff,
    Covered,
    Game,
    Battery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Run { fps: u32 },
    Sleep(SleepReason),
}

pub const BATTERY_FPS: u32 = 15;

pub fn decide(s: &Situation, settings: &Settings) -> Decision {
    use SleepReason::*;
    if s.display_off {
        return Decision::Sleep(DisplayOff);
    }
    if s.locked {
        return Decision::Sleep(Locked);
    }
    if s.paused_by_user {
        return Decision::Sleep(User);
    }
    if s.visible <= settings.min_visible() {
        return Decision::Sleep(Covered);
    }
    if s.fullscreen_app && settings.sleep_in_games {
        return Decision::Sleep(Game);
    }
    let fps = settings.fps();
    // Battery saver is an explicit request to save power, so it always wins.
    if s.battery_saver || (s.on_battery && settings.battery == BatteryMode::Sleep) {
        return Decision::Sleep(Battery);
    }
    if s.on_battery && settings.battery == BatteryMode::Reduce {
        return Decision::Run { fps: fps.min(BATTERY_FPS) };
    }
    Decision::Run { fps }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Situation {
        Situation { visible: 1.0, ..Default::default() }
    }

    #[test]
    fn runs_on_an_open_desktop() {
        assert_eq!(decide(&open(), &Settings::default()), Decision::Run { fps: 60 });
    }

    #[test]
    fn a_sliver_of_desktop_is_not_worth_drawing() {
        let s = Situation { visible: 0.01, ..open() };
        assert_eq!(decide(&s, &Settings::default()), Decision::Sleep(SleepReason::Covered));
        let s = Situation { visible: 0.2, ..open() };
        assert!(matches!(decide(&s, &Settings::default()), Decision::Run { .. }));
    }

    #[test]
    fn games_on_one_monitor_quiet_the_other_unless_told_otherwise() {
        let s = Situation { fullscreen_app: true, ..open() };
        assert_eq!(decide(&s, &Settings::default()), Decision::Sleep(SleepReason::Game));
        let keep = Settings { sleep_in_games: false, ..Settings::default() };
        assert!(matches!(decide(&s, &keep), Decision::Run { .. }));
    }

    #[test]
    fn battery_modes() {
        let s = Situation { on_battery: true, ..open() };
        let with = |battery| Settings { battery, ..Settings::default() };
        assert_eq!(decide(&s, &with(BatteryMode::Reduce)), Decision::Run { fps: 15 });
        assert_eq!(decide(&s, &with(BatteryMode::Sleep)), Decision::Sleep(SleepReason::Battery));
        assert_eq!(decide(&s, &with(BatteryMode::Ignore)), Decision::Run { fps: 60 });
        let saver = Situation { battery_saver: true, ..s };
        assert_eq!(decide(&saver, &with(BatteryMode::Ignore)), Decision::Sleep(SleepReason::Battery));
    }
}
