//! Notices when windows move and works out which parts of the desktop they hide.
use crate::monitors::rect;
use lw_core::visibility::Rect;
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, TRUE, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            WindowsAndMessaging::*,
        },
    },
    core::BOOL,
};

thread_local! {
    static NOTIFY: Cell<(isize, u32)> = const { Cell::new((0, 0)) };
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Moves and hides are reported for every control, caret and cursor. Only whole windows matter.
    if event >= EVENT_OBJECT_CREATE
        && (object != OBJID_WINDOW.0 || child != 0 || unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd)
    {
        return;
    }
    let (target, message) = NOTIFY.get();
    let _ = unsafe { PostMessageW(Some(HWND(target as _)), message, WPARAM(event as usize), LPARAM(0)) };
}

/// Posts a message to one window whenever visibility may have changed.
pub struct Watcher {
    hooks: Vec<HWINEVENTHOOK>,
    front: Option<HWINEVENTHOOK>,
}

fn hook(first: u32, last: u32, process: u32, thread: u32) -> HWINEVENTHOOK {
    unsafe { SetWinEventHook(first, last, None, Some(on_event), process, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
}

impl Watcher {
    pub fn new(target: HWND, message: u32) -> Self {
        NOTIFY.set((target.0 as isize, message));
        let hooks = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            // Showing matters too: a window can appear without coming to the front.
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ]
        .map(|(a, b)| hook(a, b, 0, 0))
        .to_vec();
        let mut watcher = Self { hooks, front: None };
        watcher.follow_front();
        watcher
    }

    /// Position changes are only reported for the window in front. Listening to
    /// everyone's would wake us constantly.
    pub fn follow_front(&mut self) {
        if let Some(old) = self.front.take() {
            let _ = unsafe { UnhookWinEvent(old) };
        }
        unsafe {
            let mut process = 0;
            let thread = GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
            if thread != 0 && process != std::process::id() {
                self.front = Some(hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, process, thread));
            }
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        for hook in self.hooks.drain(..).chain(self.front.take()) {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

fn class_is(hwnd: HWND, names: &[&str]) -> bool {
    let mut buffer = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buffer) } as usize;
    let class = String::from_utf16_lossy(&buffer[..n]);
    names.contains(&class.as_str())
}

const TASKBARS: &[&str] = &["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];
const SHELL: &[&str] = &["Progman", "WorkerW", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow"];

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) }.is_ok() && cloaked != 0
}

/// The window's rectangle if it solidly hides whatever is behind it.
/// When unsure this says no: drawing too much is better than a frozen wallpaper.
fn solid_area(hwnd: HWND) -> Option<Rect> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_cloaked(hwnd) {
            return None;
        }
        // A taskbar shows a blurred hint of the wallpaper at most. Counting that as visible
        // would keep us running behind every maximised window.
        if class_is(hwnd, TASKBARS) {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).ok()?;
            return Some(rect(r));
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_TRANSPARENT) || ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE) {
            return None; // Overlays
        }
        if ex.contains(WS_EX_LAYERED) {
            let (mut alpha, mut flags) = (0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS::default());
            let known = GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok();
            if !known || flags.contains(LWA_COLORKEY) || (flags.contains(LWA_ALPHA) && alpha < 255) {
                return None;
            }
        }
        let mut r = RECT::default();
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).ok()?;
        let r = rect(r);
        (!r.is_empty() && !class_is(hwnd, SHELL)).then_some(r)
    }
}

unsafe extern "system" fn collect(hwnd: HWND, out: LPARAM) -> BOOL {
    if let Some(area) = solid_area(hwnd) {
        unsafe { &mut *(out.0 as *mut Vec<Rect>) }.push(area);
    }
    TRUE
}

/// Areas hidden by ordinary windows on the current virtual desktop.
pub fn covered_areas() -> Vec<Rect> {
    let mut areas: Vec<Rect> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut areas as isize)) };
    areas
}

/// True when the window in front fills its whole monitor, taskbar included.
pub fn fullscreen_in_front() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        let Some(area) = solid_area(hwnd) else { return false };
        let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
        if style.contains(WS_CAPTION) {
            return false;
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
            && area.intersect(&rect(info.rcMonitor)) == rect(info.rcMonitor)
    }
}
