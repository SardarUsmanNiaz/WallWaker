//! The library window. It holds no state the engine needs, so closing it costs nothing.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod depth;
mod discover;
mod downloads;
mod engine;
mod import;
mod stage;
mod web;

use lw_core::{
    brand,
    config::{Config, Settings},
    effects::Effects,
    ipc::{Request, Status},
    library::{Library, Wallpaper, now},
    moods::{self, Mood},
    paths,
};
use serde::Serialize;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent, ipc::Response};

type Answer<T> = Result<T, String>;

struct App {
    library: Library,
    stage: stage::Stage,
    depth: depth::Queue,
    meter: Mutex<engine::Meter>,
    /// Cleared to stop the clip that is being saved.
    recording: AtomicBool,
    /// Counts pictures asked for, so one that was clicked past can stop early.
    asked: AtomicU64,
}

#[derive(Serialize)]
struct Start {
    name: &'static str,
    version: &'static str,
    folder: String,
    moods: Vec<Mood>,
    own_moods: Vec<Mood>,
    wallpapers: Vec<Wallpaper>,
    depth: depth::ModelState,
}

#[derive(Serialize)]
struct Live {
    status: Status,
    cost: Option<engine::Cost>,
}

impl App {
    /// Deletes what was tried out and not kept, apart from the one on show.
    fn drop_tries(&self, showing: Option<&str>) {
        for id in self.library.tries() {
            // One whose depth is being worked out right now goes next time.
            if showing != Some(id.as_str()) && self.depth.skip(&id) {
                self.stage.forget(&id);
                let _ = self.library.drop_try(&id);
            }
        }
    }
}

fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command(async)]
fn start(app: State<App>) -> Answer<Start> {
    import::add_starters(&app.library)?;
    app.drop_tries(None);
    app.depth.catch_up(&app.library);
    Ok(Start {
        name: brand::NAME,
        version: env!("CARGO_PKG_VERSION"),
        folder: paths::library_dir().to_string_lossy().into_owned(),
        moods: moods::moods(),
        own_moods: moods::own(),
        wallpapers: app.library.list(),
        depth: depth::model_state(),
    })
}

#[tauri::command(async)]
fn wallpapers(app: State<App>) -> Vec<Wallpaper> {
    app.library.list()
}

#[derive(Serialize, Clone)]
struct Imported {
    done: usize,
    total: usize,
    wallpaper: Option<Wallpaper>,
    error: Option<String>,
}

/// Adds files one by one, reporting each as it lands so the shelf fills up live.
#[tauri::command(async)]
fn import_files(handle: AppHandle, app: State<App>, paths: Vec<String>) {
    let files = import::expand(&paths);
    let total = files.len();
    for (i, file) in files.iter().enumerate() {
        let result = import::add(&app.library, &app.stage, file);
        if let Ok(w) = &result {
            app.depth.add(&app.library, &w.id);
        }
        let (wallpaper, error) = match result {
            Ok(w) => (Some(w), None),
            Err(e) => (None, Some(format!("{}: {e}", file.file_name().unwrap_or_default().to_string_lossy()))),
        };
        let _ = handle.emit("imported", Imported { done: i + 1, total, wallpaper, error });
    }
    if total == 0 {
        let error = Some("Nothing in there can be used as a wallpaper.".into());
        let _ = handle.emit("imported", Imported { done: 0, total: 0, wallpaper: None, error });
    }
}

#[tauri::command(async)]
fn discover(words: String, order: String, anime: bool, page: u32) -> Answer<discover::Page> {
    discover::browse(&words, &order, anime, page)
}

/// Downloads a picture to look at. It joins the library only once it is kept. Returns nothing if
/// another one was asked for in the meantime.
#[tauri::command(async)]
fn try_out(app: State<App>, id: String, showing: Option<String>) -> Answer<Option<Wallpaper>> {
    let turn = app.asked.fetch_add(1, Ordering::Relaxed) + 1;
    let wanted = || app.asked.load(Ordering::Relaxed) == turn;
    app.drop_tries(showing.as_deref());
    let picture = discover::fetch(&id)?;
    if !wanted() {
        return Ok(None);
    }
    let web = Some((picture.page.clone(), picture.effects.clone()));
    let w = import::add_file(&app.library, &app.stage, &picture.file, picture.title.clone(), web)
        .map_err(|e| format!("This picture can't be used: {e}"))?;
    if !wanted() {
        app.stage.forget(&w.id);
        let _ = app.library.drop_try(&w.id);
        return Ok(None);
    }
    app.depth.add(&app.library, &w.id);
    Ok(Some(w))
}

#[tauri::command(async)]
fn keep(app: State<App>, id: String) -> Answer<Wallpaper> {
    app.library.update(&id, |w| (w.trying, w.added) = (false, now())).map_err(say)
}

/// Opens the web page a wallpaper came from.
#[tauri::command(async)]
fn open_page(app: State<App>, id: String) -> Answer<()> {
    let page = app.library.get(&id).map_err(say)?.page.filter(|p| discover::is_page(p));
    web::open(&page.ok_or("This wallpaper has no page.")?)
}

/// Opens a site that has live wallpapers, then keeps an eye out for what is saved from it.
#[tauri::command(async)]
fn open_site(handle: AppHandle, site: String) -> Answer<()> {
    if !["moewalls.com", "motionbgs.com", "www.desktophut.com"].contains(&site.as_str()) {
        return Err("Wallwaker doesn't know that site.".into());
    }
    downloads::watch(move |file| {
        let _ = handle.emit("downloaded", file);
    });
    web::open(&format!("https://{site}/"))
}

/// Changes only what a person can edit; the rest of the manifest stays as it is on disk.
#[tauri::command(async)]
fn edit(app: State<App>, id: String, title: Option<String>, favorite: Option<bool>, collections: Option<Vec<String>>) -> Answer<Wallpaper> {
    let title = title.map(|t| t.trim().chars().take(120).collect::<String>()).filter(|t| !t.is_empty());
    let collections = collections.map(|names| {
        let mut names: Vec<String> = names.iter().map(|n| n.trim().chars().take(40).collect()).filter(|n: &String| !n.is_empty()).collect();
        names.sort();
        names.dedup();
        names
    });
    let change = |w: &mut Wallpaper| {
        w.title = title.unwrap_or(std::mem::take(&mut w.title));
        w.favorite = favorite.unwrap_or(w.favorite);
        w.collections = collections.unwrap_or(std::mem::take(&mut w.collections));
    };
    app.library.update(&id, change).map_err(say)
}

/// Shows new effects at once on the stage, and on the desktop if it is in use there.
#[tauri::command(async)]
fn tweak(app: State<App>, id: String, effects: Effects) {
    let effects = effects.sanitized();
    app.stage.set_effects(&id, &effects);
    let _ = lw_core::ipc::send(&Request::Tweak { wallpaper: id, effects });
}

/// Keeps the effects and takes a new picture for the shelf.
#[tauri::command(async)]
fn save_effects(app: State<App>, id: String, effects: Effects) -> Answer<Wallpaper> {
    let mut w = app.library.get(&id).map_err(say)?;
    w.effects = effects.sanitized();
    import::thumbnail(&app.library, &app.stage, &mut w)?;
    app.library.update(&id, |now| (now.effects, now.thumbnail) = (w.effects, w.thumbnail)).map_err(say)
}

/// Keeps a look under a name, to use on any picture. Returns all of the person's own moods.
#[tauri::command(async)]
fn save_mood(name: String, effects: Effects) -> Answer<Vec<Mood>> {
    moods::save_own(&name, effects).map_err(|e| format!("Could not save the mood: {e}"))
}

#[tauri::command(async)]
fn remove_mood(id: String) -> Answer<Vec<Mood>> {
    moods::remove_own(&id).map_err(|e| format!("Could not delete the mood: {e}"))
}

/// The wallpaper as it would look with other effects, as a small JPEG.
#[tauri::command(async)]
fn mood_preview(app: State<App>, id: String, effects: Effects) -> Answer<Response> {
    let w = app.library.get(&id).map_err(say)?;
    let shot = app.stage.capture(&app.library, &w, Some(effects.sanitized()), (320, 180))?;
    import::jpeg(&shot, 82).map(Response::new)
}

#[tauri::command(async)]
fn remove(app: State<App>, id: String) -> Answer<()> {
    app.stage.forget(&id);
    // The engine must let go of the files first. It may not be running, which is fine.
    let _ = lw_core::ipc::send(&Request::Forget { wallpaper: id.clone() });
    let mut last = Ok(());
    for _ in 0..20 {
        last = app.library.remove(&id);
        match &last {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => std::thread::sleep(std::time::Duration::from_millis(100)),
            _ => break,
        }
    }
    last.map_err(|e| format!("Could not delete it: {e}"))
}

#[tauri::command(async)]
fn apply(id: String, monitor: Option<String>) -> Answer<()> {
    engine::ask(&Request::Apply { wallpaper: id, monitor })
}

#[tauri::command(async)]
fn live(app: State<App>) -> Option<Live> {
    let status = engine::status()?;
    let cost = app.meter.lock().unwrap().read(status.pid);
    Some(Live { status, cost })
}

/// Works before the engine has ever been started, too.
#[tauri::command(async)]
fn settings() -> Settings {
    engine::status().map_or_else(|| Config::load().settings, |s| s.settings)
}

#[tauri::command(async)]
fn set_settings(settings: Settings) -> Answer<()> {
    engine::ask(&Request::SetSettings { settings })
}

#[tauri::command(async)]
fn set_paused(paused: bool) -> Answer<()> {
    engine::ask(&Request::SetPaused { paused })
}

#[tauri::command(async)]
fn download_depth_model(handle: AppHandle, app: State<App>) -> Answer<()> {
    depth::download(|done, total| {
        let _ = handle.emit("depth-download", (done, total));
    })?;
    app.depth.catch_up(&app.library);
    Ok(())
}

/// Fills the window with a wallpaper, running live.
#[tauri::command(async)]
fn stage_show(window: tauri::WebviewWindow, app: State<App>, id: String) -> Answer<()> {
    let w = app.library.get(&id).map_err(say)?;
    let hwnd = window.hwnd().map_err(say)?.0 as isize;
    let size = window.inner_size().map_err(say)?;
    app.stage.show(&app.library, hwnd, size.into(), &w)
}

/// Saves the wallpaper as a short looping video. Returns false if it was stopped.
#[tauri::command(async)]
fn save_clip(handle: AppHandle, app: State<App>, id: String, seconds: usize, tall: bool, path: String) -> Answer<bool> {
    let w = app.library.get(&id).map_err(say)?;
    let content = stage::content(&app.library, &w, w.effects.clone())?;
    app.recording.store(true, Ordering::Relaxed);
    let size = if tall { (1080, 1920) } else { (1920, 1080) };
    let result = lw_render::clip::record(content, size, seconds.clamp(2, 60), path.as_ref(), |done| {
        let _ = handle.emit("clip", done);
        app.recording.load(Ordering::Relaxed)
    });
    if !app.recording.swap(false, Ordering::Relaxed) {
        return Ok(false);
    }
    result.map(|_| true)
}

#[tauri::command]
fn stop_clip(app: State<App>) {
    app.recording.store(false, Ordering::Relaxed);
}

#[tauri::command]
fn stage_hide(app: State<App>) {
    app.stage.hide();
}

/// Colours the window's edge to match the page, where Windows supports it.
#[tauri::command]
fn edge_color(window: tauri::WebviewWindow, rgb: [u8; 3]) {
    if let Ok(hwnd) = window.hwnd() {
        stage::dress_window(hwnd.0 as isize, rgb);
    }
}

fn main() {
    // Leave half the processor alone while estimating depth.
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2));
    // Safety: nothing else is running yet.
    unsafe { std::env::set_var("RAYON_NUM_THREADS", threads.to_string()) };

    let mut builder = tauri::Builder::default();
    // A test copy with its own engine must not hand over to the window someone is using.
    if std::env::var_os("LW_PIPE_SUFFIX").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            start, wallpapers, import_files, edit, tweak, save_effects, mood_preview, remove, apply, live, settings, set_settings,
            set_paused, download_depth_model, stage_show, stage_hide, edge_color, save_clip, stop_clip,
            discover, try_out, keep, open_page, open_site, save_mood, remove_mood
        ])
        .setup(|app| {
            let library = paths::library_dir();
            app.asset_protocol_scope().allow_directory(&library, true)?;
            let handle = app.handle().clone();
            app.manage(App {
                library: Library::open(),
                stage: stage::Stage::new(),
                depth: depth::Queue::new(move |event| {
                    let _ = handle.emit("depth", event);
                }),
                meter: Mutex::default(),
                recording: AtomicBool::new(false),
                asked: AtomicU64::new(0),
            });
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title(brand::NAME)
                .inner_size(1240.0, 820.0)
                .min_inner_size(940.0, 640.0)
                .center()
                // The renderer draws behind the page and the page draws its own title bar.
                .transparent(true)
                .decorations(false)
                .shadow(true)
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            let app = window.state::<App>();
            if let WindowEvent::Resized(size) = event {
                app.stage.resize((*size).into());
            }
            if let WindowEvent::Resized(_) | WindowEvent::Focused(_) = event {
                app.stage.set_pace(match (window.is_minimized(), window.is_focused()) {
                    (Ok(true), _) => stage::Pace::Minimized,
                    (_, Ok(false)) => stage::Pace::Background,
                    _ => stage::Pace::Active,
                });
            }
        })
        .run(tauri::generate_context!())
        .expect("could not start the window");
}
