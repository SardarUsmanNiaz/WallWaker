//! The process that stays running: puts wallpapers behind the icons and sleeps when it can.
#![windows_subsystem = "windows"]

mod autostart;
mod cli;
mod desktop;
mod engine;
mod monitors;
mod server;
mod tray;
mod watch;

use lw_core::brand;
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
        UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
    },
    core::HSTRING,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a != "run") {
        std::process::exit(cli::run(&args));
    }
    unsafe {
        // Only one engine per user session.
        let suffix = std::env::var("LW_PIPE_SUFFIX").unwrap_or_default();
        let name = HSTRING::from(format!(r"Local\{}-engine{suffix}", brand::SLUG));
        let _guard = CreateMutexW(None, true, &name);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if let Err(message) = engine::run() {
            tray::fatal(&message);
            std::process::exit(1);
        }
    }
}
