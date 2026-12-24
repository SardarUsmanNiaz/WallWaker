//! Estimates depth for new pictures in the background, and fetches the model it needs.
use crate::web;
use lw_core::{
    fsutil::write_atomic,
    ipc::{Request, send},
    library::{Kind, Library},
    paths,
};
use lw_depth::{Estimator, MODEL_BYTES, MODEL_SHA256, MODEL_URL, layers::split};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, Serialize)]
pub struct ModelState {
    ready: bool,
    megabytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    id: String,
    /// `working`, `done` or `failed`.
    state: &'static str,
    message: Option<String>,
}

fn model_file() -> PathBuf {
    paths::models_dir().join("depth.safetensors")
}

pub fn model_state() -> ModelState {
    let ready = fs::metadata(model_file()).is_ok_and(|m| m.len() == MODEL_BYTES);
    ModelState { ready, megabytes: MODEL_BYTES / 1_000_000 }
}

/// Downloads the model once. It only takes its final name after its hash checks out.
pub fn download(progress: impl Fn(u64, u64)) -> Result<(), String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap();
    if model_state().ready {
        return Ok(());
    }
    let say = |e: &dyn std::fmt::Display| format!("The download failed: {e}. Check your connection and try again.");
    let file = model_file();
    fs::create_dir_all(paths::models_dir()).map_err(|e| say(&e))?;
    let part = file.with_extension("part");
    let mut response = web::agent().get(MODEL_URL).call().map_err(|e| say(&e))?;
    let mut body = response.body_mut().as_reader().take(MODEL_BYTES + 1);
    let mut out = fs::File::create(&part).map_err(|e| say(&e))?;
    let (mut hash, mut done, mut shown, mut buffer) = (Sha256::new(), 0u64, 0u64, vec![0; 256 * 1024]);
    loop {
        let n = body.read(&mut buffer).map_err(|e| say(&e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buffer[..n]).map_err(|e| say(&e))?;
        hash.update(&buffer[..n]);
        done += n as u64;
        if done - shown > MODEL_BYTES / 200 {
            shown = done;
            progress(done, MODEL_BYTES);
        }
    }
    drop(out);
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if digest != MODEL_SHA256 {
        let _ = fs::remove_file(&part);
        return Err("The download was damaged or is not the expected file. Please try again.".into());
    }
    fs::rename(&part, &file).map_err(|e| say(&e))
}

#[derive(Default)]
struct Jobs {
    waiting: VecDeque<(Library, String)>,
    now: Option<String>,
    running: bool,
}

pub struct Queue {
    jobs: Arc<Mutex<Jobs>>,
    report: Arc<dyn Fn(Event) + Send + Sync>,
}

impl Queue {
    pub fn new(report: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self { jobs: Arc::default(), report: Arc::new(report) }
    }

    /// Queues every picture that still lacks something.
    pub fn catch_up(&self, library: &Library) {
        for w in library.list() {
            self.add(library, &w.id);
        }
    }

    /// Takes a picture off the queue. False if it is being worked on right now.
    pub fn skip(&self, id: &str) -> bool {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.waiting.retain(|(_, waiting)| waiting != id);
        jobs.now.as_deref() != Some(id)
    }

    pub fn add(&self, library: &Library, id: &str) {
        let needed = library.get(id).is_ok_and(|w| {
            w.kind == Kind::Picture && if w.depth.is_none() { model_state().ready } else { w.behind.is_none() }
        });
        if !needed {
            return;
        }
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.waiting.iter().any(|(_, waiting)| waiting == id) {
            return;
        }
        jobs.waiting.push_back((library.clone(), id.to_owned()));
        if !std::mem::replace(&mut jobs.running, true) {
            let (jobs, report) = (self.jobs.clone(), self.report.clone());
            std::thread::spawn(move || work(&jobs, &*report));
        }
    }
}

/// Loads the model, empties the queue, and lets the model go again: it is large.
fn work(jobs: &Mutex<Jobs>, report: &dyn Fn(Event)) {
    let mut estimator = None;
    loop {
        let (library, id) = {
            let mut jobs = jobs.lock().unwrap();
            let job = jobs.waiting.pop_front();
            jobs.now = job.as_ref().map(|(_, id)| id.clone());
            match job {
                Some(job) => job,
                None => {
                    jobs.running = false;
                    return;
                }
            }
        };
        report(Event { id: id.clone(), state: "working", message: None });
        let result = (|| {
            let w = library.get(&id).map_err(|e| e.to_string())?;
            let source = library.file(&id, &w.source).ok_or("bad file name")?;
            let picture = lw_render::picture::open_image(&source).map_err(|e| e.to_string())?.into_rgb8();
            let depth = match w.depth.as_deref().and_then(|d| library.file(&id, d)) {
                Some(file) => lw_render::picture::open_image(&file).map_err(|e| e.to_string())?.into_luma16(),
                None => {
                    if estimator.is_none() {
                        estimator = Some(Estimator::load(&model_file()).map_err(|e| e.to_string())?);
                    }
                    estimator.as_ref().unwrap().estimate(&picture).map_err(|e| e.to_string())?
                }
            };
            let layers = split(&picture, &depth);
            let save = |name: &str, image: image::DynamicImage| {
                let mut bytes = std::io::Cursor::new(Vec::new());
                image.write_to(&mut bytes, image::ImageFormat::Png).map_err(|e| e.to_string())?;
                write_atomic(&library.file(&id, name).ok_or("bad file name")?, bytes.get_ref()).map_err(|e| e.to_string())
            };
            save("depth.png", layers.depth.into())?;
            save("behind.png", layers.behind.into())?;
            library
                .update(&id, |w| (w.depth, w.behind) = (Some("depth.png".into()), Some("behind.png".into())))
                .map(drop)
                .map_err(|e| e.to_string())
        })();
        let _ = send(&Request::Reload { wallpaper: id.clone() });
        report(match result {
            Ok(()) => Event { id, state: "done", message: None },
            Err(message) => Event { id, state: "failed", message: Some(message) },
        });
    }
}
