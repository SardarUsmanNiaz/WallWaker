//! The notification-area icon and its menu.
use lw_core::brand;
use windows::{
    Win32::{
        Foundation::{HWND, POINT},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

pub const OPEN: u32 = 1;
pub const PAUSE: u32 = 2;
pub const NEXT: u32 = 3;
pub const QUIT: u32 = 4;

pub struct Tray {
    data: NOTIFYICONDATAW,
}

fn copy_text<const N: usize>(text: &str, out: &mut [u16; N]) {
    out.fill(0);
    for (slot, c) in out[..N - 1].iter_mut().zip(text.encode_utf16()) {
        *slot = c;
    }
}

impl Tray {
    pub fn new(owner: HWND, message: u32) -> Self {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: owner,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: message,
            ..Default::default()
        };
        copy_text(brand::NAME, &mut data.szTip);
        unsafe {
            let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
            if let Ok(module) = GetModuleHandleW(None)
                && let Ok(icon) = LoadImageW(Some(module.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
            {
                data.hIcon = HICON(icon.0);
            }
        }
        let tray = Self { data };
        tray.show();
        tray
    }

    /// Also needed again whenever Explorer restarts.
    pub fn show(&self) {
        unsafe {
            let mut data = self.data;
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        let text = if paused { format!("{} (paused)", brand::NAME) } else { brand::NAME.to_owned() };
        copy_text(&text, &mut self.data.szTip);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data) };
    }
}

/// Shows the menu at the cursor and returns what was picked, or 0.
pub fn menu(owner: HWND, paused: bool) -> u32 {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        let open = HSTRING::from(format!("Open {}", brand::NAME));
        let _ = AppendMenuW(menu, MF_STRING, OPEN as usize, &open);
        let _ = SetMenuDefaultItem(menu, OPEN, 0);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, NEXT as usize, w!("Next wallpaper"));
        let _ = AppendMenuW(menu, MF_STRING, PAUSE as usize, if paused { w!("Resume") } else { w!("Pause") });
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, QUIT as usize, w!("Quit"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu would not close when clicking elsewhere.
        let _ = SetForegroundWindow(owner);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, at.x, at.y, None, owner, None);
        let _ = DestroyMenu(menu);
        picked.0 as u32
    }
}

pub fn fatal(message: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(message), &HSTRING::from(brand::NAME), MB_OK | MB_ICONERROR);
    }
}
