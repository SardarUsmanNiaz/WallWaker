//! Finds the place between the Windows wallpaper and the desktop icons, and puts windows there.
use lw_core::visibility::Rect;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, TRUE, WPARAM},
        Graphics::Gdi::{InvalidateRect, ScreenToClient, ValidateRect},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PCWSTR, Result, w},
};

const CLASS: PCWSTR = w!("LwWallpaper");
/// Undocumented, but every wallpaper app relies on it: asks Explorer to split the desktop in two.
const SPLIT_DESKTOP: u32 = 0x052C;

#[derive(Debug, Clone, Copy)]
pub struct Host {
    parent: HWND,
    /// The icons, when they share our parent. We must sit directly beneath them.
    icons: Option<HWND>,
}

unsafe extern "system" fn wallpaper_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                LRESULT(0)
            }
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

pub fn register() -> Result<()> {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(wallpaper_proc),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 { Err(windows::core::Error::from_thread()) } else { Ok(()) }
    }
}

unsafe extern "system" fn find_worker(top: HWND, out: LPARAM) -> BOOL {
    unsafe {
        if FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), None).is_ok()
            && let Ok(worker) = FindWindowExW(None, Some(top), w!("WorkerW"), None)
        {
            *(out.0 as *mut HWND) = worker;
            return BOOL(0);
        }
        TRUE
    }
}

pub fn find_host() -> Option<Host> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        SendMessageTimeoutW(progman, SPLIT_DESKTOP, WPARAM(0xD), LPARAM(1), SMTO_ABORTIFHUNG, 1000, None);
        let icons = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).ok();
        let raised = GetWindowLongPtrW(progman, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
        if raised {
            return Some(Host { parent: progman, icons });
        }
        let mut worker = HWND::default();
        let _ = EnumWindows(Some(find_worker), LPARAM(&raw mut worker as isize));
        if !worker.is_invalid() {
            return Some(Host { parent: worker, icons: None });
        }
        // Older layout where nothing was split off: share Progman with the icons.
        Some(Host { parent: progman, icons })
    }
}

impl Host {
    pub fn create_window(&self, area: Rect) -> Result<HWND> {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
                CLASS,
                w!(""),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                Some(self.parent),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA)?;
            self.place(hwnd, area)?;
            Ok(hwnd)
        }
    }

    fn place(&self, hwnd: HWND, area: Rect) -> Result<()> {
        unsafe {
            let mut at = POINT { x: area.left, y: area.top };
            let _ = ScreenToClient(self.parent, &mut at);
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            SetWindowPos(hwnd, Some(self.icons.unwrap_or(HWND_BOTTOM)), at.x, at.y, w, h, SWP_NOACTIVATE)
        }
    }

    pub fn is_alive(&self) -> bool {
        unsafe { IsWindow(Some(self.parent)).as_bool() }
    }

    /// Lets the ordinary Windows wallpaper show again.
    pub fn repaint(&self) {
        let _ = unsafe { InvalidateRect(Some(self.parent), None, true) };
    }
}

pub fn set_visible(hwnd: HWND, visible: bool) {
    let _ = unsafe { ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE }) };
}
