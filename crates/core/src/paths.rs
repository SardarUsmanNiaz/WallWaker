use crate::brand::SLUG;
use std::path::PathBuf;

/// Root of everything we store. `LW_DATA_DIR` overrides it, for tests and portable installs.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("LW_DATA_DIR") {
        return PathBuf::from(dir);
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(SLUG)
}

pub fn library_dir() -> PathBuf {
    data_dir().join("library")
}

pub fn config_file() -> PathBuf {
    data_dir().join("config.json")
}

/// Moods someone made themselves.
pub fn moods_file() -> PathBuf {
    data_dir().join("moods.json")
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}
