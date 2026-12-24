//! Finds the connected monitors and gives each a name that survives reboots and re-plugging.
use lw_core::visibility::Rect;
use windows::{
    Win32::{
        Foundation::{LPARAM, RECT, TRUE},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::{EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY},
    },
    core::{BOOL, PCWSTR},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub id: String,
    pub name: String,
    pub rect: Rect,
    pub primary: bool,
}

pub fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

fn text(wide: &[u16]) -> String {
    String::from_utf16_lossy(&wide[..wide.iter().position(|c| *c == 0).unwrap_or(wide.len())])
}

/// FNV-1a: small, and gives the same answer in every version.
fn short_hash(s: &str) -> String {
    let h = s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    format!("{:010x}", h & 0xff_ffff_ffff)
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(out.0 as *mut Vec<Monitor>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let found = EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut device, EDD_GET_DEVICE_INTERFACE_NAME).as_bool();
            let port = text(&info.szDevice);
            let (path, name) = if found { (text(&device.DeviceID), text(&device.DeviceString)) } else { (port.clone(), port) };
            out.push(Monitor {
                id: short_hash(&path),
                name,
                rect: rect(info.monitorInfo.rcMonitor),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        TRUE
    }
}

/// Primary first, then left to right.
pub fn list() -> Vec<Monitor> {
    let mut all: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut all as isize));
    }
    all.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
    all
}
