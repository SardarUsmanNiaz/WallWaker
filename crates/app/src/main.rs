//! The library window. It holds no state the engine needs, so closing it costs nothing.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod depth;
mod engine;
mod import;
mod stage;

use lw_core::{
    brand,
    config::Settings,
    effects::{Effects, Mood, moods},
    ipc::{Request, Status},
    library::{Library, Wallpaper},
    paths,
};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent, ipc::Response};

type Answer<T> = Result<T, String>;

struct App {
    library: Library,
    stage: stage::Stage,
    depth: depth::Queue,
    meter: Mutex<engine::Meter>,
}

#[derive(Serialize)]
struct Start {
    name: &'static str,
    version: &'static str,
    folder: String,
    moods: Vec<Mood>,
    wallpapers: Vec<Wallpaper>,
    depth: depth::ModelState,
}

#[derive(Serialize)]
struct Live {
    status: Status,
    cost: Option<engine::Cost>,
}

fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command(async)]
fn start(app: State<App>) -> Answer<Start> {
    import::add_starters(&app.library)?;
    app.depth.catch_up(&app.library);
    Ok(Start {
        name: brand::NAME,
        version: env!("CARGO_PKG_VERSION"),
        folder: paths::library_dir().to_string_lossy().into_owned(),
        moods: moods(),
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

/// Puts the live preview at a place in the window, in physical pixels. Runs on the main
/// thread because that is where its window lives.
#[tauri::command]
fn stage_show(window: tauri::WebviewWindow, app: State<App>, id: String, rect: [i32; 4]) -> Answer<()> {
    let w = app.library.get(&id).map_err(say)?;
    let hwnd = window.hwnd().map_err(say)?.0 as isize;
    app.stage.show(&app.library, hwnd, &w, rect)
}

#[tauri::command]
fn stage_hide(app: State<App>) {
    app.stage.hide();
}

/// Colours the title bar to match the page, where Windows supports it.
#[tauri::command]
fn frame_color(window: tauri::WebviewWindow, rgb: [u8; 3]) {
    if let Ok(hwnd) = window.hwnd() {
        stage::frame_color(hwnd.0 as isize, rgb);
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
            start, wallpapers, import_files, edit, tweak, save_effects, mood_preview, remove, apply, live, set_settings,
            set_paused, download_depth_model, stage_show, stage_hide, frame_color
        ])
        .setup(|app| {
            let library = paths::library_dir();
            app.asset_protocol_scope().allow_directory(&library, true)?;
            let handle = app.handle().clone();
            let dropped = app.handle().clone();
            app.manage(App {
                library: Library::open(),
                stage: stage::Stage::new(move |files| {
                    let _ = dropped.emit("files-dropped", files);
                }),
                depth: depth::Queue::new(move |event| {
                    let _ = handle.emit("depth", event);
                }),
                meter: Mutex::default(),
            });
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title(brand::NAME)
                .inner_size(1240.0, 820.0)
                .min_inner_size(940.0, 640.0)
                .center()
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Resized(_) | WindowEvent::Focused(_) = event {
                window.state::<App>().stage.set_awake(!window.is_minimized().unwrap_or(false));
            }
        })
        .run(tauri::generate_context!())
        .expect("could not start the window");
}
