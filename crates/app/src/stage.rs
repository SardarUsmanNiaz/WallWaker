//! The live preview: the window's own background, drawn by the same renderer as the desktop.
//! The page above it is see-through wherever it has nothing to show.
use lw_core::{
    effects::Effects,
    library::{Kind, Library, Wallpaper},
};
use lw_render::{Content, Renderer, Target};
use std::sync::{Arc, Mutex};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
};

const ON_STAGE: u32 = 1;
const OFF_STAGE: u32 = 2;

pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Someone is using the window, so the picture should follow the mouse closely.
    Active,
    /// In view, but they are busy elsewhere.
    Background,
    Minimized,
}

struct Inner {
    renderer: Option<Arc<Renderer>>,
    size: (u32, u32),
    showing: Option<String>,
    pace: Pace,
}

pub struct Stage {
    inner: Mutex<Inner>,
    /// One off-screen picture at a time. Holds the size it was last set up for.
    camera: Mutex<(u32, u32)>,
}

pub fn content(library: &Library, w: &Wallpaper, effects: Effects) -> Result<Content, String> {
    let file = |name: &str| library.file(&w.id, name).ok_or("This wallpaper's files are damaged.");
    let maybe = |name: &Option<String>| name.as_deref().map(file).transpose();
    Ok(match w.kind {
        Kind::Picture => Content::Picture { image: file(&w.source)?, depth: maybe(&w.depth)?, behind: maybe(&w.behind)?, effects },
        Kind::Video => Content::Video { path: file(&w.source)?, effects },
        Kind::Scene => Content::Scene { name: w.source.clone(), effects },
    })
}

impl Stage {
    pub fn new() -> Self {
        Self { inner: Mutex::new(Inner { renderer: None, size: (0, 0), showing: None, pace: Pace::Active }), camera: Mutex::default() }
    }

    fn renderer(&self) -> Result<Arc<Renderer>, String> {
        let mut inner = self.inner.lock().unwrap();
        if inner.renderer.is_none() {
            inner.renderer = Some(Arc::new(Renderer::start()?));
        }
        Ok(inner.renderer.clone().unwrap())
    }

    pub fn show(&self, library: &Library, window: isize, size: (u32, u32), w: &Wallpaper) -> Result<(), String> {
        let content = content(library, w, w.effects.clone())?;
        let renderer = self.renderer()?;
        let mut inner = self.inner.lock().unwrap();
        if inner.size == (0, 0) {
            renderer.add(ON_STAGE, Target::Behind(window), size);
            inner.size = size;
        }
        renderer.show(ON_STAGE, Some(content));
        inner.showing = Some(w.id.clone());
        inner.run();
        Ok(())
    }

    pub fn resize(&self, size: (u32, u32)) {
        let mut inner = self.inner.lock().unwrap();
        if inner.size != (0, 0) && size.0 > 0 && size.1 > 0 {
            inner.size = size;
            inner.renderer.as_ref().unwrap().resize(ON_STAGE, size);
        }
    }

    /// Clears the stage.
    pub fn hide(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.showing = None;
        if let Some(renderer) = &inner.renderer {
            renderer.sleep(ON_STAGE);
            renderer.show(ON_STAGE, None);
        }
    }

    /// Lets go of a wallpaper's files.
    pub fn forget(&self, id: &str) {
        let showing = self.inner.lock().unwrap().showing.as_deref() == Some(id);
        if showing {
            self.hide();
        }
        let _camera = self.camera.lock().unwrap();
        if let Some(renderer) = &self.inner.lock().unwrap().renderer {
            renderer.show(OFF_STAGE, None);
        }
    }

    pub fn set_effects(&self, id: &str, effects: &Effects) {
        let inner = self.inner.lock().unwrap();
        if let (Some(renderer), true) = (&inner.renderer, inner.showing.as_deref() == Some(id)) {
            renderer.set_effects(ON_STAGE, effects.clone());
        }
    }

    pub fn set_pace(&self, pace: Pace) {
        let mut inner = self.inner.lock().unwrap();
        if inner.pace != pace {
            inner.pace = pace;
            inner.run();
        }
    }

    /// Draws one frame off screen: used for the shelf, the moods, and to prove a file works.
    pub fn capture(&self, library: &Library, w: &Wallpaper, effects: Option<Effects>, size: (u32, u32)) -> Result<Shot, String> {
        let content = content(library, w, effects.unwrap_or_else(|| w.effects.clone()))?;
        let renderer = self.renderer()?;
        let mut camera = self.camera.lock().unwrap();
        if *camera != size {
            renderer.add(OFF_STAGE, Target::Offscreen, size);
            *camera = size;
        }
        renderer.show(OFF_STAGE, Some(content));
        let (width, height, rgb) = renderer.capture(OFF_STAGE, Some(13.0), Some([0.3, 0.05]))?;
        Ok(Shot { width, height, rgb })
    }
}

impl Inner {
    fn run(&self) {
        if let (Some(renderer), true) = (&self.renderer, self.showing.is_some()) {
            match self.pace {
                Pace::Active => renderer.run(ON_STAGE, 60),
                Pace::Background => renderer.run(ON_STAGE, 30),
                Pace::Minimized => renderer.sleep(ON_STAGE),
            }
        }
    }
}

/// Rounds the window's corners and gives it an edge in the wallpaper's own colour. Versions
/// of Windows that don't know how simply ignore this.
pub fn dress_window(window: isize, [r, g, b]: [u8; 3]) {
    let window = HWND(window as _);
    let (color, round) = (u32::from_le_bytes([r, g, b, 0]), DWMWCP_ROUND);
    unsafe {
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, (&raw const color).cast(), 4);
    }
}
