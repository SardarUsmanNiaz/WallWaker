//! The live preview: a native window inside ours, drawn by the same renderer as the desktop.
use lw_core::{
    effects::Effects,
    library::{Kind, Library, Wallpaper},
};
use lw_render::{Content, Renderer, Target};
use std::sync::{Mutex, OnceLock};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::ValidateRect,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const ON_STAGE: u32 = 1;
const OFF_STAGE: u32 = 2;

pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

#[derive(Default)]
struct Inner {
    renderer: Option<Renderer>,
    window: Option<isize>,
    size: (i32, i32),
    showing: Option<String>,
    awake: bool,
    camera_size: (u32, u32),
}

pub struct Stage {
    inner: Mutex<Inner>,
}

type OnDrop = Box<dyn Fn(Vec<String>) + Send + Sync>;
static ON_DROP: OnceLock<OnDrop> = OnceLock::new();

pub fn content(library: &Library, w: &Wallpaper, effects: Effects) -> Result<Content, String> {
    let file = |name: &str| library.file(&w.id, name).ok_or("This wallpaper's files are damaged.");
    Ok(match w.kind {
        Kind::Picture => Content::Picture { image: file(&w.source)?, depth: w.depth.as_deref().map(file).transpose()?, effects },
        Kind::Video => Content::Video { path: file(&w.source)?, effects },
        Kind::Scene => Content::Scene { name: w.source.clone(), effects },
    })
}

unsafe extern "system" fn stage_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                LRESULT(0)
            }
            WM_DROPFILES => {
                let drop = HDROP(wparam.0 as _);
                let count = DragQueryFileW(drop, u32::MAX, None);
                let files = (0..count)
                    .map(|i| {
                        let mut name = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                        let n = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                        String::from_utf16_lossy(&name[..n])
                    })
                    .collect();
                DragFinish(drop);
                if let Some(f) = ON_DROP.get() {
                    f(files);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn create_window(parent: isize) -> windows::core::Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(stage_proc),
            hInstance: instance,
            lpszClassName: w!("LwStage"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class); // Fails harmlessly the second time.
        let window = CreateWindowExW(
            WS_EX_NOPARENTNOTIFY,
            class.lpszClassName,
            w!(""),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            Some(HWND(parent as _)),
            None,
            Some(instance),
            None,
        )?;
        DragAcceptFiles(window, true);
        Ok(window)
    }
}

impl Stage {
    pub fn new(on_drop: impl Fn(Vec<String>) + Send + Sync + 'static) -> Self {
        let _ = ON_DROP.set(Box::new(on_drop));
        Self { inner: Mutex::new(Inner { awake: true, ..Default::default() }) }
    }

    pub fn show(&self, library: &Library, parent: isize, w: &Wallpaper, [x, y, width, height]: [i32; 4]) -> Result<(), String> {
        let content = content(library, w, w.effects.clone())?;
        let mut inner = self.inner.lock().unwrap();
        inner.start()?;
        let window = match inner.window {
            Some(window) => window,
            None => create_window(parent).map_err(|e| e.message())?.0 as isize,
        };
        inner.window = Some(window);
        let size = (width.max(1), height.max(1));
        unsafe {
            SetWindowPos(HWND(window as _), Some(HWND_TOP), x, y, size.0, size.1, SWP_NOACTIVATE | SWP_SHOWWINDOW).map_err(|e| e.message())?;
        }
        let resized = inner.size != size;
        let changed = inner.showing.as_ref() != Some(&w.id);
        inner.size = size;
        inner.showing = Some(w.id.clone());
        let awake = inner.awake;
        let renderer = inner.renderer.as_ref().unwrap();
        if resized {
            renderer.add(ON_STAGE, Target::Window(window), (size.0 as u32, size.1 as u32));
        }
        if resized || changed {
            renderer.show(ON_STAGE, Some(content));
        }
        if awake {
            renderer.run(ON_STAGE, 60);
        }
        Ok(())
    }

    pub fn hide(&self) {
        let inner = self.inner.lock().unwrap();
        if let (Some(window), Some(renderer)) = (inner.window, &inner.renderer) {
            let _ = unsafe { ShowWindow(HWND(window as _), SW_HIDE) };
            renderer.sleep(ON_STAGE);
        }
    }

    /// Reads the wallpaper's files again, for example once its depth map is ready.
    pub fn forget(&self, id: &str) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(renderer) = &inner.renderer {
            renderer.show(OFF_STAGE, None);
            if inner.showing.as_deref() == Some(id) {
                renderer.show(ON_STAGE, None);
                inner.showing = None;
            }
        }
    }

    pub fn set_effects(&self, id: &str, effects: &Effects) {
        let inner = self.inner.lock().unwrap();
        if let (Some(renderer), true) = (&inner.renderer, inner.showing.as_deref() == Some(id)) {
            renderer.set_effects(ON_STAGE, effects.clone());
        }
    }

    pub fn set_awake(&self, awake: bool) {
        let mut inner = self.inner.lock().unwrap();
        if inner.awake == awake {
            return;
        }
        inner.awake = awake;
        if let (Some(renderer), true) = (&inner.renderer, inner.showing.is_some()) {
            if awake { renderer.run(ON_STAGE, 60) } else { renderer.sleep(ON_STAGE) }
        }
    }

    /// Draws one frame off screen: used for the shelf, the moods, and to prove a file works.
    pub fn capture(&self, library: &Library, w: &Wallpaper, effects: Option<Effects>, size: (u32, u32)) -> Result<Shot, String> {
        let content = content(library, w, effects.unwrap_or_else(|| w.effects.clone()))?;
        let mut inner = self.inner.lock().unwrap();
        inner.start()?;
        if inner.camera_size != size {
            inner.renderer.as_ref().unwrap().add(OFF_STAGE, Target::Offscreen, size);
            inner.camera_size = size;
        }
        let renderer = inner.renderer.as_ref().unwrap();
        renderer.show(OFF_STAGE, Some(content));
        let (width, height, rgb) = renderer.capture(OFF_STAGE, Some(13.0), Some([0.3, 0.05]))?;
        Ok(Shot { width, height, rgb })
    }
}

impl Inner {
    fn start(&mut self) -> Result<(), String> {
        if self.renderer.is_none() {
            self.renderer = Some(Renderer::start()?);
        }
        Ok(())
    }
}

pub fn frame_color(hwnd: isize, [r, g, b]: [u8; 3]) {
    let hwnd = HWND(hwnd as _);
    let (color, dark) = (u32::from_le_bytes([r, g, b, 0]), 1u32);
    unsafe {
        // Both are ignored by versions of Windows that don't know them.
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, (&raw const color).cast(), 4);
    }
}
