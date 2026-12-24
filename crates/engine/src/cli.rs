//! `lw-engine <command>`: scripting and troubleshooting from a terminal.
use lw_core::ipc::{Request, Response, send};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

const HELP: &str = "\
Usage: lw-engine [command]

  (nothing)                    start the engine
  status                       show what each monitor is doing, as JSON
  apply <id> [monitor]         use a wallpaper from the library
  pause | resume               stop or continue all movement
  snapshot <file.png> [monitor]  save what the wallpaper looks like now
  quit                         stop the engine";

pub fn run(args: &[String]) -> i32 {
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    let arg = |i: usize| args.get(i).cloned();
    let request = match (args[0].as_str(), arg(1)) {
        ("status", _) => Request::Status,
        ("apply", Some(wallpaper)) => Request::Apply { wallpaper, monitor: arg(2) },
        ("pause", _) => Request::SetPaused { paused: true },
        ("resume", _) => Request::SetPaused { paused: false },
        ("quit", _) => Request::Quit,
        ("snapshot", Some(path)) => {
            let path = std::path::absolute(&path).map_or(path, |p| p.to_string_lossy().into_owned());
            Request::Snapshot { path, monitor: arg(2) }
        }
        _ => {
            println!("{HELP}");
            return if matches!(args[0].as_str(), "help" | "--help" | "-h") { 0 } else { 2 };
        }
    };
    match send(&request) {
        Ok(Response::Ok) => 0,
        Ok(Response::Status(status)) => {
            println!("{}", serde_json::to_string_pretty(&status).unwrap_or_default());
            0
        }
        Ok(Response::Error { message }) => {
            eprintln!("{message}");
            1
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("The engine is not running.");
            3
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
