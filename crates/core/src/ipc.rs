//! Messages between the app and the engine: one JSON object per line over a named pipe.
use crate::{brand::SLUG, config::Settings, effects::Effects, policy::SleepReason};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::{self, BufRead, BufReader, Write},
    time::{Duration, Instant},
};

/// Longest line either side accepts.
pub const MAX_LINE: u64 = 256 * 1024;
const ERROR_PIPE_BUSY: i32 = 231;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Status,
    /// `monitor: None` means all of them.
    Apply { wallpaper: String, monitor: Option<String> },
    /// Shows new effect values straight away without saving them.
    Tweak { wallpaper: String, effects: Effects },
    /// Reads the wallpaper from disk again.
    Reload { wallpaper: String },
    /// The wallpaper is being deleted: stop using it.
    Forget { wallpaper: String },
    SetSettings { settings: Settings },
    SetPaused { paused: bool },
    /// Saves what a monitor's wallpaper looks like right now as a PNG.
    Snapshot { monitor: Option<String>, path: String },
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorStatus {
    pub id: String,
    pub name: String,
    pub primary: bool,
    pub width: u32,
    pub height: u32,
    pub wallpaper: Option<String>,
    pub sleeping: Option<SleepReason>,
    pub visible: f32,
    pub frames: u64,
    /// The renderer's number for this monitor. Only meaningful to the engine.
    #[serde(default)]
    pub surface: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Status {
    pub version: String,
    pub pid: u32,
    pub paused: bool,
    pub settings: Settings,
    pub monitors: Vec<MonitorStatus>,
    /// Problems worth telling the user about.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Response {
    Ok,
    Status(Status),
    Error { message: String },
}

pub fn pipe_name() -> String {
    // Lets a test engine run beside the real one.
    let suffix = std::env::var("LW_PIPE_SUFFIX").unwrap_or_default();
    let user = std::env::var("USERNAME").unwrap_or_default();
    format!(r"\\.\pipe\{SLUG}-{user}{suffix}")
}

/// Sends one request to the engine and waits for the answer.
pub fn send(request: &Request) -> io::Result<Response> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut pipe = loop {
        match OpenOptions::new().read(true).write(true).open(pipe_name()) {
            Ok(pipe) => break pipe,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(e) => return Err(e),
        }
    };
    let mut line = serde_json::to_vec(request)?;
    line.push(b'\n');
    pipe.write_all(&line)?;
    let mut reply = String::new();
    BufReader::new(io::Read::take(pipe, MAX_LINE)).read_line(&mut reply)?;
    Ok(serde_json::from_str(&reply)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_format_is_stable() {
        let r = Request::Apply { wallpaper: "a".into(), monitor: None };
        let text = serde_json::to_string(&r).unwrap();
        assert_eq!(text, r#"{"cmd":"apply","wallpaper":"a","monitor":null}"#);
        assert_eq!(serde_json::from_str::<Request>(&text).unwrap(), r);
        let s = serde_json::to_string(&Response::Status(Status::default())).unwrap();
        assert!(s.starts_with(r#"{"result":"status","version""#), "{s}");
    }
}
