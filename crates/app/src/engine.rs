//! Talks to the engine, starting it when it isn't running.
use lw_core::ipc::{Request, Response, Status, send};
use serde::Serialize;
use std::{
    os::windows::process::CommandExt,
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME},
    System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
        Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    },
};

const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

fn launch() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("lw-engine.exe");
    // The engine must outlive this window, even if we were started inside a job object.
    let start = |flags| Command::new(&exe).arg("run").creation_flags(flags).spawn();
    start(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(0)).map_err(|e| format!("Could not start the wallpaper engine: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while send(&Request::Status).is_err() {
        if Instant::now() > deadline {
            return Err("The wallpaper engine did not start.".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

pub fn ask(request: &Request) -> Result<(), String> {
    let mut answer = send(request);
    if answer.is_err() {
        launch()?;
        answer = send(request);
    }
    match answer {
        Ok(Response::Error { message }) => Err(message),
        Ok(_) => Ok(()),
        Err(e) => Err(format!("The wallpaper engine is not answering: {e}")),
    }
}

/// `None` when the engine isn't running. Never starts it.
pub fn status() -> Option<Status> {
    match send(&Request::Status) {
        Ok(Response::Status(status)) => Some(status),
        _ => None,
    }
}

#[derive(Debug, Serialize)]
pub struct Cost {
    /// Share of the whole processor since the last reading, as in Task Manager. Missing until
    /// there are two readings to compare.
    cpu_percent: Option<f64>,
    memory_mb: f64,
}

/// Starting up is busy and says nothing about what the engine costs from then on.
const SETTLED: f64 = 3.0;

/// Measures the engine the same way Task Manager does.
#[derive(Default)]
pub struct Meter {
    last: Option<(u32, Instant, u64)>,
}

impl Meter {
    pub fn read(&mut self, pid: u32) -> Option<Cost> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut t = [FILETIME::default(); 4];
            let [born, died, kernel, user] = &mut t;
            let timed = GetProcessTimes(process, born, died, kernel, user);
            let mut memory = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
            let sized = GetProcessMemoryInfo(process, (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), memory.cb);
            let _ = CloseHandle(process);
            timed.and(sized).ok()?;
            let ticks = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
            let (now, used) = (Instant::now(), ticks(&t[2]) + ticks(&t[3]));
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
            let cpu_percent = match self.last {
                Some((p, at, before)) if p == pid => {
                    let elapsed = now.duration_since(at).as_secs_f64().max(0.001) * 1e7;
                    Some(used.saturating_sub(before) as f64 / elapsed / cores * 100.0)
                }
                _ => None,
            };
            // Windows counts from 1601, Rust from 1970.
            let born = ticks(&t[0]) as f64 / 1e7 - 11_644_473_600.0;
            let age = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) - born;
            self.last = (age >= SETTLED).then_some((pid, now, used));
            Some(Cost { cpu_percent, memory_mb: memory.WorkingSetSize as f64 / 1_048_576.0 })
        }
    }
}
