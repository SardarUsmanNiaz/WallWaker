use std::{
    fs, io,
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
};

/// Writes to a sibling file and renames it into place, so a crash or power cut
/// leaves either the old contents or the new ones, never half a file. Every call uses its
/// own sibling, so two at once can't mix: the last one to finish wins whole.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let tmp = path.with_file_name(name);
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_writes_never_mix() {
        let dir = std::env::temp_dir().join(format!("lw-atomic-{}", std::process::id()));
        let file = dir.join("x.json");
        std::thread::scope(|s| {
            for i in 0..12u8 {
                let file = &file;
                s.spawn(move || {
                    for _ in 0..20 {
                        // Windows may refuse a rename while another is in flight. Refusing is fine; mixing is not.
                        let _ = write_atomic(file, &vec![b'a' + i; 200 + i as usize * 300]);
                    }
                });
            }
        });
        let text = fs::read(&file).unwrap();
        assert!(text.iter().all(|b| *b == text[0]) && text.len() == 200 + (text[0] - b'a') as usize * 300);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "temporary files were left behind");
        fs::remove_dir_all(&dir).unwrap();
    }
}
