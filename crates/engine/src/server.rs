//! Answers requests from the app and the command line over a named pipe.
use lw_core::ipc::{MAX_LINE, Request, Response, pipe_name};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle},
    sync::Arc,
};
use windows::{
    Win32::{
        Foundation::{ERROR_PIPE_CONNECTED, HANDLE},
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, FlushFileBuffers, PIPE_ACCESS_DUPLEX},
        System::Pipes::*,
    },
    core::HSTRING,
};

/// Runs until the process ends. Windows' default pipe permissions let only this
/// user (and administrators) write to it, and remote clients are refused.
pub fn start(answer: impl Fn(Request) -> Response + Send + Sync + 'static) -> Result<(), String> {
    let answer = Arc::new(answer);
    let mut next = Some(listen(true).map_err(|e| format!("Could not open the control pipe: {}", e.message()))?);
    std::thread::Builder::new()
        .name("pipe".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            loop {
                let Some(pipe) = next.take().or_else(|| listen(false).ok()) else {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    continue;
                };
                let connected = unsafe { ConnectNamedPipe(HANDLE(pipe.as_raw_handle()), None) };
                if connected.is_err_and(|e| e.code() != ERROR_PIPE_CONNECTED.to_hresult()) {
                    continue;
                }
                next = listen(false).ok(); // Be ready for the next caller before serving this one.
                let answer = answer.clone();
                let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || serve(pipe, &*answer));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn listen(first: bool) -> windows::core::Result<File> {
    let first = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { FILE_FLAGS_AND_ATTRIBUTES(0) };
    unsafe {
        let handle = CreateNamedPipeW(
            &HSTRING::from(pipe_name()),
            PIPE_ACCESS_DUPLEX | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            16 * 1024,
            16 * 1024,
            0,
            None,
        );
        if handle.is_invalid() { Err(windows::core::Error::from_thread()) } else { Ok(File::from_raw_handle(handle.0)) }
    }
}

fn serve(mut pipe: File, answer: &dyn Fn(Request) -> Response) {
    let mut line = String::new();
    if BufReader::new((&pipe).take(MAX_LINE)).read_line(&mut line).is_err() {
        return;
    }
    let response = match serde_json::from_str(&line) {
        Ok(request) => answer(request),
        Err(e) => Response::Error { message: format!("Bad request: {e}") },
    };
    let mut bytes = serde_json::to_vec(&response).unwrap_or_default();
    bytes.push(b'\n');
    if pipe.write_all(&bytes).is_ok() {
        let _ = unsafe { FlushFileBuffers(HANDLE(pipe.as_raw_handle())) };
    }
}
