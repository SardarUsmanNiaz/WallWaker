//! The per-user "run at sign-in" entry.
use lw_core::brand::SLUG;
use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW},
    },
    core::{HSTRING, w},
};

pub fn set(enabled: bool) -> Result<(), String> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let name = HSTRING::from(SLUG);
    unsafe {
        if !enabled {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &name); // Already absent is fine.
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let value: Vec<u16> = format!("\"{}\"\0", exe.display()).encode_utf16().collect();
        let result = RegSetKeyValueW(HKEY_CURRENT_USER, key, &name, REG_SZ.0, Some(value.as_ptr().cast()), (value.len() * 2) as u32);
        if result == ERROR_SUCCESS { Ok(()) } else { Err(windows::core::Error::from(result).message()) }
    }
}
