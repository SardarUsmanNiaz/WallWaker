//! Ties everything together on the main thread: which wallpaper goes where, and whether it runs.
//!
//! Our wallpaper windows are children of Explorer's, which links this thread's message
//! queue to Explorer's. It must never block, or the whole desktop would feel stuck.
use crate::{
    autostart,
    desktop::{self, Host},
    monitors::{self, Monitor},
    server, tray::{self, Tray},
    watch::{self, Watcher},
};
use lw_core::{
    config::Config,
    ipc::{MonitorStatus, Request, Response, Status},
    library::{Kind, Library, Wallpaper},
    policy::{Decision, Situation, decide},
    visibility::visible_fraction,
};
use lw_render::{Content, Renderer, Target};
use std::{
    cell::RefCell,
    path::Path,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification},
            RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{GUID, w},
};

const ON_WINDOWS_MOVED: u32 = WM_APP + 1;
const ON_REQUEST: u32 = WM_APP + 2;
const ON_TRAY: u32 = WM_APP + 3;

const RECHECK_TIMER: usize = 1;
const REBUILD_TIMER: usize = 2;
const CHANGE_TIMER: usize = 3;
/// Long enough to swallow a burst of window events, short enough not to notice.
const RECHECK_MS: u32 = 120;
const REBUILD_MS: u32 = 600;

const DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
const POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
const BATTERY_SAVER: GUID = GUID::from_u128(0xe00958c0_c213_4ace_ac77_fecced2eeea5);

struct Screen {
    monitor: Monitor,
    surface: u32,
    window: HWND,
    wallpaper: Option<String>,
    decision: Option<Decision>,
    visible: f32,
}

struct Engine {
    window: HWND,
    config: Config,
    library: Library,
    renderer: Arc<Renderer>,
    host: Option<Host>,
    screens: Vec<Screen>,
    next_surface: u32,
    situation: Situation,
    /// A visibility check is already on its way.
    recheck_due: bool,
    watcher: Watcher,
    tray: Tray,
    requests: Receiver<(Request, Sender<Response>)>,
    explorer_restarted: u32,
    /// Set by `LW_BENCH=1`: act as if nothing covers the desktop, so running cost can be measured.
    bench: bool,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

pub fn run() -> Result<(), String> {
    let text = |e: windows::core::Error| e.message();
    let renderer = Arc::new(Renderer::start()?);
    desktop::register().map_err(text)?;
    let window = create_controller().map_err(text)?;
    let (sender, requests) = channel::<(Request, Sender<Response>)>();
    let (address, camera) = (window.0 as isize, renderer.clone());
    server::start(move |request| {
        let ask = |request| {
            let (reply, answer) = channel();
            let _ = sender.send((request, reply));
            let _ = unsafe { PostMessageW(Some(HWND(address as _)), ON_REQUEST, WPARAM(0), LPARAM(0)) };
            answer.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| Response::Error { message: "The engine did not answer.".into() })
        };
        match request {
            // Slow, so it runs here on the caller's thread instead of the main one.
            Request::Snapshot { monitor, path } => match ask(Request::Status) {
                Response::Status(status) => snapshot(&camera, &status, monitor.as_deref(), Path::new(&path)),
                other => other,
            },
            other => ask(other),
        }
    })?;

    unsafe {
        let _ = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
        for setting in [DISPLAY_STATE, POWER_SOURCE, BATTERY_SAVER] {
            // Windows sends the current value straight away.
            let _ = RegisterPowerSettingNotification(window.into(), &setting, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
    }
    let engine = Engine {
        window,
        config: Config::load(),
        library: Library::open(),
        renderer,
        host: None,
        screens: Vec::new(),
        next_surface: 1,
        situation: Situation::default(),
        recheck_due: false,
        watcher: Watcher::new(window, ON_WINDOWS_MOVED),
        tray: Tray::new(window, ON_TRAY),
        requests,
        explorer_restarted: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        bench: std::env::var_os("LW_BENCH").is_some(),
    };
    ENGINE.set(Some(engine));
    with(|e| {
        e.rebuild();
        e.wait_for_turn();
    });
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let engine = ENGINE.take();
    if let Some(engine) = engine {
        engine.screens.iter().for_each(|s| drop(unsafe { DestroyWindow(s.window) }));
        if let Some(host) = engine.host {
            host.repaint();
        }
    }
    Ok(())
}

/// Runs `f` on the engine, or skips it when a nested message arrives mid-call.
fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

fn create_controller() -> windows::core::Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(controller), hInstance: instance, lpszClassName: w!("LwController"), ..Default::default() };
        RegisterClassW(&class);
        // Hidden but top level: message-only windows miss Explorer's broadcasts.
        CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)
    }
}

unsafe extern "system" fn controller(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            ON_WINDOWS_MOVED => {
                if wparam.0 as u32 == EVENT_SYSTEM_FOREGROUND {
                    with(|e| e.watcher.follow_front());
                }
                // Leave a running timer alone. Restarting it on every event would put the check off
                // for as long as events keep coming.
                if with(|e| !std::mem::replace(&mut e.recheck_due, true)).unwrap_or(true) {
                    SetTimer(Some(hwnd), RECHECK_TIMER, RECHECK_MS, None);
                }
                LRESULT(0)
            }
            ON_REQUEST => {
                with(Engine::serve);
                LRESULT(0)
            }
            ON_TRAY => {
                match lparam.0 as u32 & 0xffff {
                    WM_CONTEXTMENU => {
                        let paused = with(|e| e.situation.paused_by_user).unwrap_or(false);
                        let picked = tray::menu(hwnd, paused); // Not inside `with`: menus pump messages.
                        with(|e| e.menu_picked(picked));
                    }
                    0x400 | 0x401 => open_app(), // NIN_SELECT, NIN_KEYSELECT
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wparam.0);
                if wparam.0 == CHANGE_TIMER {
                    with(Engine::take_turns);
                    return LRESULT(0);
                }
                let done = match wparam.0 {
                    RECHECK_TIMER => with(Engine::recheck),
                    REBUILD_TIMER => with(Engine::rebuild),
                    _ => Some(()),
                };
                if done.is_none() {
                    SetTimer(Some(hwnd), wparam.0, RECHECK_MS, None); // Busy just now. Try again.
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                SetTimer(Some(hwnd), REBUILD_TIMER, REBUILD_MS, None);
                LRESULT(0)
            }
            WM_WTSSESSION_CHANGE => {
                let locked = match wparam.0 as u32 {
                    WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => Some(true),
                    WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => Some(false),
                    _ => None,
                };
                if let Some(locked) = locked {
                    with(|e| {
                        e.situation.locked = locked;
                        e.recheck();
                    });
                }
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                if wparam.0 as u32 == PBT_POWERSETTINGCHANGE && lparam.0 != 0 {
                    let setting = &*(lparam.0 as *const POWERBROADCAST_SETTING);
                    let value = std::ptr::read_unaligned(setting.Data.as_ptr().cast::<u32>());
                    with(|e| {
                        match setting.PowerSetting {
                            DISPLAY_STATE => e.situation.display_off = value == 0,
                            POWER_SOURCE => e.situation.on_battery = value == 1,
                            BATTERY_SAVER => e.situation.battery_saver = value != 0,
                            _ => {}
                        }
                        e.recheck();
                    });
                }
                LRESULT(1)
            }
            WM_ENDSESSION | WM_CLOSE => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => {
                if with(|e| e.explorer_restarted) == Some(msg) && msg != 0 {
                    with(|e| e.tray.show());
                    SetTimer(Some(hwnd), REBUILD_TIMER, REBUILD_MS, None);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }
}

const WTS_CONSOLE_CONNECT: u32 = 1;
const WTS_CONSOLE_DISCONNECT: u32 = 2;
const WTS_REMOTE_CONNECT: u32 = 3;
const WTS_REMOTE_DISCONNECT: u32 = 4;
const WTS_SESSION_LOCK: u32 = 7;
const WTS_SESSION_UNLOCK: u32 = 8;

fn open_app() {
    let Ok(exe) = std::env::current_exe() else { return };
    let app = exe.with_file_name("lw-app.exe");
    if std::process::Command::new(&app).spawn().is_err() {
        // Not from this thread: a message box here would hold up the desktop.
        std::thread::spawn(|| tray::fatal("The library app is missing. Please reinstall."));
    }
}

fn content(library: &Library, w: &Wallpaper) -> Option<Content> {
    let effects = w.effects.clone();
    Some(match w.kind {
        Kind::Picture => Content::Picture {
            image: library.file(&w.id, &w.source)?,
            depth: w.depth.as_deref().and_then(|d| library.file(&w.id, d)),
            behind: w.behind.as_deref().and_then(|b| library.file(&w.id, b)),
            effects,
        },
        Kind::Video => Content::Video { path: library.file(&w.id, &w.source)?, effects },
        Kind::Scene => Content::Scene { name: w.source.clone(), effects },
    })
}

fn snapshot(renderer: &Renderer, status: &Status, monitor: Option<&str>, path: &Path) -> Response {
    let index = status.monitors.iter().position(|m| monitor.is_none_or(|id| m.id == id));
    let Some(screen) = index.map(|i| &status.monitors[i]) else {
        return Response::Error { message: "No such monitor.".into() };
    };
    let result = renderer.capture(screen.surface, None, None).and_then(|(w, h, rgb)| {
        image::save_buffer(path, &rgb, w, h, image::ColorType::Rgb8).map_err(|e| e.to_string())
    });
    match result {
        Ok(()) => Response::Ok,
        Err(message) => Response::Error { message },
    }
}

impl Engine {
    /// Starts over with the current monitors and the current Explorer.
    fn rebuild(&mut self) {
        let monitors = monitors::list();
        let intact = self.host.is_some_and(|h| h.is_alive())
            && self.screens.iter().all(|s| unsafe { IsWindow(Some(s.window)) }.as_bool())
            && self.screens.iter().map(|s| &s.monitor).eq(&monitors);
        if intact {
            return self.recheck();
        }
        for screen in self.screens.drain(..) {
            self.renderer.remove(screen.surface);
            let _ = unsafe { DestroyWindow(screen.window) };
        }
        self.host = desktop::find_host();
        let Some(host) = self.host else {
            // Explorer is not up yet, which happens at sign-in.
            unsafe { SetTimer(Some(self.window), REBUILD_TIMER, 2000, None) };
            return;
        };
        for monitor in monitors {
            let Ok(window) = host.create_window(monitor.rect) else { continue };
            // A fresh number each time, so late replies for an old window go nowhere.
            let surface = self.next_surface;
            self.next_surface += 1;
            let size = ((monitor.rect.right - monitor.rect.left) as u32, (monitor.rect.bottom - monitor.rect.top) as u32);
            self.renderer.add(surface, Target::Window(window.0 as isize), size);
            self.screens.push(Screen { monitor, surface, window, wallpaper: None, decision: None, visible: 1.0 });
        }
        self.show_wallpapers(None);
        self.recheck();
    }

    /// Brings every screen in line with the config. `changed` forces that wallpaper to reload.
    fn show_wallpapers(&mut self, changed: Option<&str>) {
        for screen in &mut self.screens {
            let id = self.config.wallpaper_for(&screen.monitor.id).map(str::to_owned);
            if id == screen.wallpaper && (id.is_none() || id.as_deref() != changed) {
                continue;
            }
            let found = id.as_deref().and_then(|id| self.library.get(id).ok()).and_then(|w| content(&self.library, &w));
            desktop::set_visible(screen.window, found.is_some());
            self.renderer.show(screen.surface, found);
            screen.wallpaper = id;
        }
    }

    /// Looks at what covers each screen and starts or stops it to match.
    fn recheck(&mut self) {
        self.recheck_due = false;
        let covered = if self.bench { Vec::new() } else { watch::covered_areas() };
        self.situation.fullscreen_app = !self.bench && watch::fullscreen_in_front();
        for screen in &mut self.screens {
            screen.visible = visible_fraction(&screen.monitor.rect, &covered);
            let situation = Situation { visible: screen.visible, ..self.situation };
            let decision = decide(&situation, &self.config.settings);
            if screen.decision != Some(decision) {
                match decision {
                    Decision::Run { fps } => self.renderer.run(screen.surface, fps),
                    Decision::Sleep(_) => self.renderer.sleep(screen.surface),
                }
                screen.decision = Some(decision);
            }
        }
    }

    fn save(&self) -> Response {
        match self.config.save() {
            Ok(()) => Response::Ok,
            Err(e) => Response::Error { message: format!("Could not save settings: {e}") },
        }
    }

    fn serve(&mut self) {
        while let Ok((request, reply)) = self.requests.try_recv() {
            let _ = reply.send(self.answer(request));
        }
    }

    fn answer(&mut self, request: Request) -> Response {
        match request {
            Request::Status => Response::Status(self.status()),
            Request::Apply { wallpaper, monitor } => {
                if let Err(e) = self.library.get(&wallpaper) {
                    return Response::Error { message: format!("Could not open that wallpaper: {e}") };
                }
                self.config.assign(monitor.as_deref(), &wallpaper);
                self.show_wallpapers(None);
                self.recheck();
                self.wait_for_turn(); // A fresh choice gets its full time.
                self.save()
            }
            Request::Tweak { wallpaper, effects } => {
                for screen in self.screens.iter().filter(|s| s.wallpaper.as_ref() == Some(&wallpaper)) {
                    self.renderer.set_effects(screen.surface, effects.clone());
                }
                Response::Ok
            }
            Request::Reload { wallpaper } => {
                self.show_wallpapers(Some(&wallpaper));
                Response::Ok
            }
            Request::Forget { wallpaper } => {
                self.config.forget(&wallpaper);
                self.show_wallpapers(None);
                self.save()
            }
            Request::SetSettings { settings } => {
                if settings.start_with_windows != self.config.settings.start_with_windows
                    && let Err(message) = autostart::set(settings.start_with_windows)
                {
                    return Response::Error { message: format!("Could not change the start-up setting: {message}") };
                }
                self.config.settings = settings;
                self.recheck();
                self.wait_for_turn();
                self.save()
            }
            Request::SetPaused { paused } => {
                self.set_paused(paused);
                Response::Ok
            }
            Request::Snapshot { .. } => Response::Error { message: "Handled elsewhere.".into() },
            Request::Quit => {
                unsafe { PostQuitMessage(0) };
                Response::Ok
            }
        }
    }

    fn set_paused(&mut self, paused: bool) {
        self.situation.paused_by_user = paused;
        self.tray.set_paused(paused);
        self.recheck();
    }

    fn status(&self) -> Status {
        Status {
            version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
            paused: self.situation.paused_by_user,
            settings: self.config.settings.clone(),
            monitors: self
                .screens
                .iter()
                .map(|s| MonitorStatus {
                    id: s.monitor.id.clone(),
                    name: s.monitor.name.clone(),
                    primary: s.monitor.primary,
                    width: (s.monitor.rect.right - s.monitor.rect.left) as u32,
                    height: (s.monitor.rect.bottom - s.monitor.rect.top) as u32,
                    wallpaper: s.wallpaper.clone(),
                    sleeping: match s.decision {
                        Some(Decision::Sleep(reason)) => Some(reason),
                        _ => None,
                    },
                    visible: s.visible,
                    frames: self.renderer.frames(s.surface),
                    surface: s.surface,
                })
                .collect(),
            errors: self.screens.iter().filter_map(|s| self.renderer.error(s.surface)).collect(),
        }
    }

    fn menu_picked(&mut self, item: u32) {
        match item {
            tray::OPEN => open_app(),
            tray::PAUSE => self.set_paused(!self.situation.paused_by_user),
            tray::NEXT => self.next_wallpaper(),
            tray::QUIT => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }

    fn next_wallpaper(&mut self) {
        let current = self.screens.first().and_then(|s| s.wallpaper.clone());
        if let Some(next) = self.library.next(&self.config.settings.change_among, current.as_deref()) {
            self.config.assign(None, &next.id);
            self.show_wallpapers(None);
            let _ = self.save();
        }
        self.wait_for_turn();
    }

    /// Changes the wallpaper by itself, unless someone asked for quiet.
    fn take_turns(&mut self) {
        if self.situation.paused_by_user {
            self.wait_for_turn();
        } else {
            self.next_wallpaper();
        }
    }

    /// (Re)starts the wait for the next wallpaper.
    fn wait_for_turn(&self) {
        unsafe {
            match self.config.settings.change_ms() {
                Some(ms) => drop(SetTimer(Some(self.window), CHANGE_TIMER, ms, None)),
                None => drop(KillTimer(Some(self.window), CHANGE_TIMER)),
            }
        }
    }
}
