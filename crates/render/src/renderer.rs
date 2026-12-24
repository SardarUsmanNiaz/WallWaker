//! The render thread: owns the device and every surface, and sleeps whenever it can.
use crate::{
    audio::Listener,
    constants::{Constants, cover},
    gpu::Gpu,
    pacing::Beat,
    picture::{self, Decoded, Picture},
    surface::{Canvas, Surface},
    video::Video,
};
pub use crate::surface::Target;
use lw_core::effects::Effects;
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT},
        Graphics::{Direct3D11::*, Dxgi::Common::*, Dxgi::*},
        System::{Com::*, Threading::*},
        UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN},
    },
    core::{Error, Result},
};

pub type SurfaceId = u32;

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Picture { image: PathBuf, depth: Option<PathBuf>, behind: Option<PathBuf>, effects: Effects },
    Video { path: PathBuf, effects: Effects },
    Scene { name: String, effects: Effects },
}

impl Content {
    pub fn effects(&self) -> &Effects {
        match self {
            Self::Picture { effects, .. } | Self::Video { effects, .. } | Self::Scene { effects, .. } => effects,
        }
    }

    fn effects_mut(&mut self) -> &mut Effects {
        match self {
            Self::Picture { effects, .. } | Self::Video { effects, .. } | Self::Scene { effects, .. } => effects,
        }
    }

    /// Same files, so nothing needs loading again.
    fn same_source(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Picture { image: a, depth: c, behind: e, .. }, Self::Picture { image: b, depth: d, behind: f, .. }) => a == b && c == d && e == f,
            (Self::Video { path: a, .. }, Self::Video { path: b, .. }) => a == b,
            (Self::Scene { name: a, .. }, Self::Scene { name: b, .. }) => a == b,
            _ => false,
        }
    }
}

/// Motion that is not driven by the mouse looks the same at 30 as at 60, for half the work.
const AMBIENT_FPS: u32 = 30;
/// Asleep for this long, a surface gives its memory back.
const HIBERNATE_AFTER: Duration = Duration::from_secs(8);
const FADE: Duration = Duration::from_millis(700);
/// Seconds for most of a change of look to happen.
const MELT: f32 = 0.16;
/// Shader time wraps here so 32-bit floats stay precise; a fade hides the jump.
const TIME_WRAP: f64 = 4096.0;
const FOREVER: Duration = Duration::from_secs(86_400);

type Pixels = std::result::Result<(u32, u32, Vec<u8>), String>;

enum Command {
    Add { id: SurfaceId, target: Target, size: (u32, u32) },
    Remove(SurfaceId),
    Resize { id: SurfaceId, size: (u32, u32) },
    Show { id: SurfaceId, content: Option<Content> },
    Effects { id: SurfaceId, effects: Effects },
    /// `None` puts the surface to sleep.
    Run { id: SurfaceId, fps: Option<u32> },
    Loaded { id: SurfaceId, ticket: u32, result: std::result::Result<Loaded, String> },
    Capture { id: SurfaceId, time: Option<f64>, mouse: Option<[f32; 2]>, reply: Sender<Pixels> },
    /// From now on, captures of a video show the frame this many seconds after its start.
    Seek { id: SurfaceId, seconds: f64 },
    Quit,
}

enum Loaded {
    Picture(Decoded),
    Video(Box<Video>),
}

#[derive(Default)]
struct Shared {
    frames: Mutex<HashMap<SurfaceId, u64>>,
    errors: Mutex<HashMap<SurfaceId, String>>,
}

#[derive(Clone)]
struct Remote {
    commands: Sender<Command>,
    wake: Arc<Event>,
}

impl Remote {
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        self.wake.set();
    }
}

struct Event(HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Self> {
        unsafe { CreateEventW(None, false, false, None).map(Self) }
    }
    fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Handle to the render thread. Calls return at once; the work happens over there.
pub struct Renderer {
    remote: Remote,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Renderer {
    pub fn start() -> std::result::Result<Self, String> {
        let (commands, inbox) = channel();
        let remote = Remote { commands, wake: Arc::new(Event::new().map_err(|e| e.message())?) };
        let shared = Arc::new(Shared::default());
        let (ready, started) = channel();
        let (their_remote, their_shared) = (remote.clone(), shared.clone());
        let thread = std::thread::Builder::new()
            .name("render".into())
            .spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                match Worker::new(their_remote, their_shared) {
                    Ok(mut worker) => {
                        let _ = ready.send(Ok(()));
                        worker.run(inbox);
                    }
                    Err(e) => {
                        let _ = ready.send(Err(format!("Could not start Direct3D: {}", e.message())));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        started.recv().map_err(|e| e.to_string())??;
        Ok(Self { remote, shared, thread: Some(thread) })
    }

    pub fn add(&self, id: SurfaceId, target: Target, size: (u32, u32)) {
        self.remote.send(Command::Add { id, target, size });
    }
    pub fn resize(&self, id: SurfaceId, size: (u32, u32)) {
        self.remote.send(Command::Resize { id, size });
    }
    pub fn remove(&self, id: SurfaceId) {
        self.remote.send(Command::Remove(id));
    }
    pub fn show(&self, id: SurfaceId, content: Option<Content>) {
        self.remote.send(Command::Show { id, content });
    }
    pub fn set_effects(&self, id: SurfaceId, effects: Effects) {
        self.remote.send(Command::Effects { id, effects });
    }
    pub fn run(&self, id: SurfaceId, fps: u32) {
        self.remote.send(Command::Run { id, fps: Some(fps) });
    }
    pub fn sleep(&self, id: SurfaceId) {
        self.remote.send(Command::Run { id, fps: None });
    }

    /// Draws one frame and returns it as RGB. `time` and `mouse` override the live values.
    pub fn capture(&self, id: SurfaceId, time: Option<f64>, mouse: Option<[f32; 2]>) -> Pixels {
        let (reply, answer) = channel();
        self.remote.send(Command::Capture { id, time, mouse, reply });
        answer.recv_timeout(Duration::from_secs(20)).map_err(|_| "the renderer did not answer".to_owned())?
    }

    /// Makes captures of a video show the frame this many seconds in. Only goes forward, and
    /// a video that ends starts over, so a clip can be longer than it.
    pub fn seek(&self, id: SurfaceId, seconds: f64) {
        self.remote.send(Command::Seek { id, seconds });
    }

    /// Frames drawn so far.
    pub fn frames(&self, id: SurfaceId) -> u64 {
        self.shared.frames.lock().unwrap().get(&id).copied().unwrap_or(0)
    }

    pub fn error(&self, id: SurfaceId) -> Option<String> {
        self.shared.errors.lock().unwrap().get(&id).cloned()
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.remote.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

enum Live {
    Picture(Picture),
    Scene(ID3D11PixelShader),
    Video { video: Box<Video>, stage: Option<Stage> },
}

/// Where a video frame goes when effects are drawn over it.
struct Stage {
    /// What the video processor writes.
    raw: ID3D11Texture2D,
    /// The same pixels, readable by shaders as sRGB with mipmaps.
    color: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

/// The moment, the pointer position, and where to send the picture.
type WaitingCapture = (Option<f64>, Option<[f32; 2]>, Sender<Pixels>);

struct Slot {
    surface: Surface,
    content: Option<Content>,
    /// The effects as drawn, on their way to the ones in `content`.
    look: Effects,
    melting: bool,
    live: Option<Live>,
    ticket: u32,
    loading: bool,
    waiting: Vec<WaitingCapture>,
    fps: Option<u32>,
    slept_at: Option<Instant>,
    due: Instant,
    drawn_at: Instant,
    time: f64,
    mouse: [f32; 2],
    moved_at: Option<Instant>,
    fade: Option<(Canvas, Instant)>,
    /// See [`Renderer::seek`].
    playhead: Option<f64>,
}

impl Slot {
    /// Applies a change of content or effects, ready to melt into it from now.
    fn change(&mut self, apply: impl FnOnce(&mut Self)) {
        let now = Instant::now();
        if self.is_still() {
            self.drawn_at = now; // Nothing has been drawn for a while. Don't count that as time.
        }
        apply(self);
        self.melting = true;
        self.due = now;
    }

    fn needs_audio(&self) -> bool {
        self.fps.is_some() && self.content.as_ref().is_some_and(|c| match c {
            Content::Scene { effects, .. } => effects.music > 0.0,
            other => other.effects().needs_audio(),
        })
    }

    /// Nothing would change from one frame to the next.
    fn is_still(&self) -> bool {
        self.fade.is_none() && !self.melting && matches!(&self.content, Some(Content::Picture { effects, .. }) if effects.is_still())
    }

    fn follows_mouse(&self) -> bool {
        match &self.content {
            Some(Content::Scene { .. }) => true,
            Some(c) => c.effects().parallax > 0.0 || c.effects().cursor_light > 0.0,
            None => false,
        }
    }
}

struct Worker {
    gpu: Gpu,
    remote: Remote,
    shared: Arc<Shared>,
    slots: BTreeMap<SurfaceId, Slot>,
    /// The last ticket handed out. Never reused, so a load that finishes late can't pass for a
    /// newer one, even after its slot was set up again.
    tickets: u32,
    timer: HANDLE,
    audio: Option<Listener>,
    ground: Option<ID3D11ShaderResourceView>,
    trimmed: bool,
}

impl Worker {
    fn new(remote: Remote, shared: Arc<Shared>) -> Result<Self> {
        let timer = unsafe {
            CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
                .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))?
        };
        Ok(Self { gpu: Gpu::new()?, remote, shared, slots: BTreeMap::new(), tickets: 0, timer, audio: None, ground: None, trimmed: false })
    }

    fn run(&mut self, inbox: Receiver<Command>) {
        loop {
            while let Ok(command) = inbox.try_recv() {
                if matches!(command, Command::Quit) {
                    return;
                }
                self.handle(command);
            }
            let now = Instant::now();
            let ready: Vec<SurfaceId> = self
                .slots
                .iter()
                .filter(|(_, s)| s.fps.is_some() && s.live.is_some() && s.due <= now)
                .map(|(id, _)| *id)
                .collect();
            for id in ready {
                if let Err(e) = self.frame(id) {
                    self.failed(id, e);
                }
            }
            let next = self.housekeeping();
            self.wait(next);
        }
    }

    /// Blocks until a command arrives or `until` passes. With no deadline it costs nothing at all.
    fn wait(&self, until: Option<Instant>) {
        unsafe {
            let Some(until) = until else {
                WaitForSingleObject(self.remote.wake.0, INFINITE);
                return;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let relative = -((left.as_nanos() / 100).max(1) as i64);
            if SetWaitableTimer(self.timer, &relative, 0, None, None, false).is_ok() {
                WaitForMultipleObjects(&[self.remote.wake.0, self.timer], false, INFINITE);
            } else if WaitForSingleObject(self.remote.wake.0, left.as_millis() as u32) == WAIT_TIMEOUT {
            }
        }
    }

    /// Frees what is no longer needed and finds when there is next something to do.
    fn housekeeping(&mut self) -> Option<Instant> {
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        let mut sooner = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        let mut in_use = false;
        for slot in self.slots.values_mut() {
            if slot.fps.is_some() {
                in_use |= slot.content.is_some();
                if slot.live.is_some() && slot.due.saturating_duration_since(now) < FOREVER / 2 {
                    sooner(slot.due);
                }
            } else if let (Some(since), true) = (slot.slept_at, slot.live.is_some()) {
                if now >= since + HIBERNATE_AFTER {
                    slot.live = None;
                    slot.fade = None;
                } else {
                    in_use = true;
                    sooner(since + HIBERNATE_AFTER);
                }
            }
        }
        let listen = self.slots.values().any(Slot::needs_audio);
        if listen != self.audio.is_some() {
            self.audio = listen.then(Listener::start);
        }
        if !in_use && !self.trimmed {
            self.gpu.trim();
        }
        self.trimmed = !in_use;
        next
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Add { id, target, size } => match Surface::new(&self.gpu, target, size) {
                Ok(surface) => {
                    let now = Instant::now();
                    let content = self.slots.remove(&id).and_then(|s| s.content);
                    self.slots.insert(id, Slot {
                        surface,
                        look: content.as_ref().map(|c| c.effects().clone()).unwrap_or_default(),
                        melting: false,
                        content,
                        live: None,
                        ticket: 0,
                        loading: false,
                        waiting: Vec::new(),
                        fps: None,
                        slept_at: Some(now),
                        due: now,
                        drawn_at: now,
                        time: 0.0,
                        mouse: [0.0; 2],
                        moved_at: None,
                        fade: None,
                        playhead: None,
                    });
                    self.load(id);
                }
                Err(e) => self.failed(id, e),
            },
            Command::Remove(id) => {
                self.slots.remove(&id);
                self.shared.errors.lock().unwrap().remove(&id);
                self.shared.frames.lock().unwrap().remove(&id);
            }
            Command::Resize { id, size } => {
                let Some(slot) = self.slots.get_mut(&id) else { return };
                if slot.surface.size == size {
                    return;
                }
                if let Some(Live::Video { stage, .. }) = &mut slot.live {
                    *stage = None; // Made to measure.
                }
                let mut result = slot.surface.resize(&self.gpu, size);
                if result.is_err() {
                    result = Surface::new(&self.gpu, slot.surface.kind, size).map(|surface| slot.surface = surface);
                }
                if result.is_ok() && slot.live.is_some() && slot.surface.target().is_some() {
                    result = self.frame(id);
                }
                if let Err(e) = result {
                    self.failed(id, e);
                }
            }
            Command::Show { id, content } => {
                let Some(slot) = self.slots.get_mut(&id) else { return };
                let same = matches!((&slot.content, &content), (Some(a), Some(b)) if a.same_source(b));
                if content.is_none() {
                    slot.live = None;
                }
                slot.change(|slot| slot.content = content);
                if !(same && (slot.live.is_some() || slot.loading)) {
                    self.load(id);
                }
            }
            Command::Effects { id, effects } => {
                if let Some(slot) = self.slots.get_mut(&id) {
                    slot.change(|slot| {
                        if let Some(content) = &mut slot.content {
                            *content.effects_mut() = effects.sanitized();
                        }
                    });
                }
            }
            Command::Run { id, fps } => {
                let Some(slot) = self.slots.get_mut(&id) else { return };
                let was_asleep = slot.fps.is_none();
                slot.fps = fps;
                if fps.is_none() {
                    if !was_asleep {
                        slot.slept_at = Some(Instant::now());
                    }
                } else if was_asleep {
                    let now = Instant::now();
                    (slot.slept_at, slot.due, slot.drawn_at) = (None, now, now);
                    match &mut slot.live {
                        Some(Live::Video { video, .. }) => video.resume(),
                        Some(_) => {}
                        None if !slot.loading => self.load(id),
                        None => {}
                    }
                }
            }
            Command::Loaded { id, ticket, result } => self.loaded(id, ticket, result),
            Command::Capture { id, time, mouse, reply } => {
                let Some(slot) = self.slots.get_mut(&id) else {
                    let _ = reply.send(Err("no such surface".into()));
                    return;
                };
                // While something new is loading, `live` is still the old wallpaper.
                if slot.live.is_some() && !slot.loading {
                    let _ = reply.send(self.capture(id, time, mouse).map_err(|e| e.message()));
                } else {
                    slot.waiting.push((time, mouse, reply));
                    if !slot.loading {
                        self.load(id);
                    }
                }
            }
            Command::Seek { id, seconds } => {
                if let Some(slot) = self.slots.get_mut(&id) {
                    slot.playhead = Some(seconds);
                }
            }
            Command::Quit => {}
        }
    }

    /// Starts getting a slot's content ready, off this thread so nothing else stutters.
    fn load(&mut self, id: SurfaceId) {
        let Some(slot) = self.slots.get_mut(&id) else { return };
        self.tickets = self.tickets.wrapping_add(1);
        slot.ticket = self.tickets;
        slot.loading = false;
        self.shared.errors.lock().unwrap().remove(&id);
        let Some(content) = slot.content.clone() else { return };
        let (ticket, mut size, remote, device) = (slot.ticket, slot.surface.size, self.remote.clone(), self.gpu.device.clone());
        if let Target::Behind(_) = slot.surface.kind {
            // This window can grow to fill the screen. Have enough detail for that from the start.
            let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
            size = (size.0.max(w as u32), size.1.max(h as u32));
        }
        match content {
            Content::Scene { name, .. } => {
                let shader = self.gpu.scene(&name);
                match shader {
                    Some(shader) => self.install(id, Live::Scene(shader)),
                    None => self.report(id, format!("There is no built-in scene called “{name}”")),
                }
            }
            Content::Picture { image, depth, behind, .. } => {
                slot.loading = true;
                std::thread::spawn(move || {
                    let result = picture::decode(&image, depth.as_deref(), behind.as_deref(), size).map(Loaded::Picture).map_err(|e| format!("Could not open the picture: {e}"));
                    remote.send(Command::Loaded { id, ticket, result });
                });
            }
            Content::Video { path, .. } => {
                slot.loading = true;
                std::thread::spawn(move || {
                    let result = Video::open(&device, &path)
                        .map(|v| Loaded::Video(Box::new(v)))
                        .map_err(|e| format!("Windows could not play this video: {}", e.message()));
                    remote.send(Command::Loaded { id, ticket, result });
                });
            }
        }
    }

    fn loaded(&mut self, id: SurfaceId, ticket: u32, result: std::result::Result<Loaded, String>) {
        let Some(slot) = self.slots.get_mut(&id) else { return };
        if slot.ticket != ticket {
            return; // Something else was chosen in the meantime.
        }
        slot.loading = false;
        let live = match result {
            Ok(Loaded::Picture(decoded)) => decoded.upload(&self.gpu).map(Live::Picture).map_err(|e| e.message()),
            Ok(Loaded::Video(video)) => Ok(Live::Video { video, stage: None }),
            Err(e) => Err(e),
        };
        match live {
            Ok(live) => self.install(id, live),
            Err(message) => {
                for (_, _, reply) in slot.waiting.drain(..) {
                    let _ = reply.send(Err(message.clone()));
                }
                self.report(id, message);
            }
        }
    }

    fn install(&mut self, id: SurfaceId, live: Live) {
        self.start_fade(id);
        let Some(slot) = self.slots.get_mut(&id) else { return };
        let now = Instant::now();
        slot.live = Some(live);
        slot.look = slot.content.as_ref().map(|c| c.effects().clone()).unwrap_or_default();
        slot.melting = false;
        (slot.due, slot.drawn_at) = (now, now);
        if slot.fps.is_none() {
            slot.slept_at = Some(now);
            // Show something even if we are asleep, such as when switching while a window covers us.
            if slot.surface.target().is_some()
                && let Err(e) = self.frame(id)
            {
                self.failed(id, e);
            }
        }
        let waiting = self.slots.get_mut(&id).map(|s| std::mem::take(&mut s.waiting)).unwrap_or_default();
        for (time, mouse, reply) in waiting {
            let _ = reply.send(self.capture(id, time, mouse).map_err(|e| e.message()));
        }
    }

    /// Keeps the outgoing picture around so the next one can fade in over it.
    fn start_fade(&mut self, id: SurfaceId) {
        let Some(slot) = self.slots.get_mut(&id) else { return };
        if slot.live.is_none() || slot.fps.is_none() || slot.surface.target().is_none() {
            return;
        }
        let Ok(canvas) = Canvas::new(&self.gpu, slot.surface.size) else { return };
        let ground = ground(&mut self.ground, &self.gpu);
        if paint(&self.gpu, slot, &canvas.target, [0.0; 3], ground).is_ok() {
            slot.fade = Some((canvas, Instant::now()));
        }
    }

    fn capture(&mut self, id: SurfaceId, time: Option<f64>, mouse: Option<[f32; 2]>) -> Result<(u32, u32, Vec<u8>)> {
        let levels = self.audio.as_ref().map_or([0.0; 3], Listener::levels);
        let slot = self.slots.get_mut(&id).ok_or_else(|| Error::from(DXGI_ERROR_NOT_FOUND))?;
        if let (Some(seconds), Some(Live::Video { video, .. })) = (slot.playhead, &mut slot.live) {
            video.seek(seconds)?;
        }
        let live = (slot.time, slot.mouse);
        slot.time = time.unwrap_or(slot.time);
        slot.mouse = mouse.unwrap_or(slot.mouse);
        let canvas = Canvas::new(&self.gpu, slot.surface.size)?;
        // The finished look, not one half way there.
        let goal = slot.content.as_ref().map(|c| c.effects().clone()).unwrap_or_default();
        let look = std::mem::replace(&mut slot.look, goal);
        let result = paint(&self.gpu, slot, &canvas.target, levels, ground(&mut self.ground, &self.gpu));
        (slot.time, slot.mouse) = live;
        slot.look = look;
        result?;
        self.gpu.read_rgb(&canvas.texture)
    }

    fn frame(&mut self, id: SurfaceId) -> Result<()> {
        let now = Instant::now();
        let levels = self.audio.as_ref().map_or([0.0; 3], Listener::levels);
        let Some(slot) = self.slots.get_mut(&id) else { return Ok(()) };
        let beat = Beat::now();

        let dt = now.duration_since(slot.drawn_at).as_secs_f64().min(0.25);
        slot.drawn_at = now;
        if slot.melting
            && let Some(content) = &slot.content
        {
            slot.melting = !slot.look.approach(content.effects(), 1.0 - (-dt as f32 / MELT).exp());
        }
        let pace = slot.look.pace();
        slot.time += dt * pace;
        if slot.time > TIME_WRAP {
            self.start_fade(id);
            let slot = self.slots.get_mut(&id).unwrap();
            slot.time -= TIME_WRAP;
        }
        let slot = self.slots.get_mut(&id).unwrap();
        let cursor = slot.surface.cursor();
        let aim = cursor.unwrap_or([0.0; 2]);
        let follow = 1.0 - (-dt as f32 / 0.11).exp();
        let mut moving = 0.0f32;
        for i in 0..2 {
            let step = (aim[i] - slot.mouse[i]) * follow;
            slot.mouse[i] += step;
            moving = moving.max((aim[i] - slot.mouse[i]).abs());
        }
        if moving > 0.004 && slot.follows_mouse() {
            slot.moved_at = Some(now);
        }

        if slot.fade.as_ref().is_some_and(|(_, since)| now.duration_since(*since) >= FADE) {
            slot.fade = None;
        }

        let mut video_due = None;
        if let Some(Live::Video { video, .. }) = &mut slot.live {
            video_due = Some(video.advance(now)?);
        }
        let plain_video = slot.fade.is_none() && slot.look.is_neutral();
        match (&mut slot.live, slot.surface.back_buffer()) {
            // Fast path: straight from the decoder to the screen, no shaders involved.
            (Some(Live::Video { video, .. }), Some(back)) if plain_video => video.blit(&self.gpu, back, slot.surface.size)?,
            _ => {
                let Some(target) = slot.surface.target().cloned() else { return Ok(()) };
                let ground = ground(&mut self.ground, &self.gpu);
                paint(&self.gpu, slot, &target, levels, ground)?;
                if let Some((canvas, since)) = &slot.fade {
                    let t = now.duration_since(*since).as_secs_f32() / FADE.as_secs_f32();
                    let eased = 1.0 - t * t * (3.0 - 2.0 * t);
                    let constants = Constants { fade: eased, uv_scale: [1.0; 2], ..Default::default() };
                    self.gpu.draw(&target, slot.surface.size, &self.gpu.blend_ps, &constants, &[Some(canvas.view.clone())], true);
                }
            }
        }
        slot.surface.present()?;
        *self.shared.frames.lock().unwrap().entry(id).or_default() += 1;

        let cap = slot.fps.unwrap_or(AMBIENT_FPS);
        let lively = slot.fade.is_some() || slot.melting || slot.moved_at.is_some_and(|t| now.duration_since(t) < Duration::from_millis(400));
        slot.due = if let Some(due) = video_due {
            beat.align(due).max(beat.after(slot.due, now, cap))
        } else if slot.is_still() {
            // Daylight moves on slowly even when nothing else does.
            now + if slot.look.daylight > 0.0 { Duration::from_secs(60) } else { FOREVER }
        } else {
            beat.after(slot.due, now, if lively { cap } else { cap.min(AMBIENT_FPS) })
        };
        Ok(())
    }

    fn report(&self, id: SurfaceId, message: String) {
        self.shared.errors.lock().unwrap().insert(id, message);
    }

    fn failed(&mut self, id: SurfaceId, error: Error) {
        let lost = [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DRIVER_INTERNAL_ERROR];
        if lost.contains(&error.code()) || unsafe { self.gpu.device.GetDeviceRemovedReason() }.is_err() {
            self.recover();
            return;
        }
        self.report(id, format!("Drawing failed: {}", error.message()));
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.due = Instant::now() + Duration::from_secs(2); // Don't spin on an error.
        }
    }

    /// The driver was updated, reset or crashed. Start again with a new device.
    fn recover(&mut self) {
        self.ground = None;
        for slot in self.slots.values_mut() {
            (slot.live, slot.fade) = (None, None);
        }
        for _ in 0..20 {
            if let Ok(gpu) = Gpu::new() {
                self.gpu = gpu;
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        for id in self.slots.keys().copied().collect::<Vec<_>>() {
            let slot = self.slots.get_mut(&id).unwrap();
            match Surface::new(&self.gpu, slot.surface.kind, slot.surface.size) {
                Ok(surface) => slot.surface = surface,
                Err(e) => self.report(id, e.message()),
            }
            self.load(id);
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.timer) };
    }
}

/// A stand-in depth map for videos: near at the bottom, far at the top.
fn ground(cache: &mut Option<ID3D11ShaderResourceView>, gpu: &Gpu) -> Option<ID3D11ShaderResourceView> {
    if cache.is_none() {
        let data: Vec<u16> = (0..32).map(|y| ((y as f32 / 31.0).powi(2) * 0.8 * 65535.0) as u16).collect();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: 1,
            Height: 32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R16_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr().cast(), SysMemPitch: 2, SysMemSlicePitch: 0 };
        *cache = gpu.texture(&desc, Some(&[init])).and_then(|t| gpu.view(&t)).ok();
    }
    cache.clone()
}

impl Stage {
    fn new(gpu: &Gpu, size: (u32, u32)) -> Result<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let raw = gpu.texture(&desc, None)?;
        let color = gpu.texture(
            &D3D11_TEXTURE2D_DESC {
                MipLevels: 0,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..desc
            },
            None,
        )?;
        Ok(Self { view: gpu.view(&color)?, raw, color })
    }
}

/// Draws a slot's current frame with shaders.
fn paint(gpu: &Gpu, slot: &mut Slot, target: &ID3D11RenderTargetView, levels: [f32; 3], ground: Option<ID3D11ShaderResourceView>) -> Result<()> {
    let Some(live) = &mut slot.live else { return Ok(()) };
    let size = slot.surface.size;
    let fx = &slot.look;
    let mut c = Constants {
        res: [size.0 as f32, size.1 as f32],
        mouse: slot.mouse,
        uv_scale: [1.0; 2],
        sun: [0.12, -0.12],
        audio: levels.map(|l| l * fx.music),
        time: slot.time as f32,
        ..Default::default()
    };
    c.set_effects(fx);
    match live {
        Live::Scene(shader) => gpu.draw(target, size, shader, &c, &[None, None], false),
        Live::Picture(p) => {
            c.uv_scale = cover(p.size, size);
            c.lod = (p.size.0 as f32 * c.uv_scale[0] / size.0 as f32).log2().max(0.0);
            c.sun = p.sun;
            c.has_depth = p.has_depth as u32 as f32;
            c.has_behind = p.behind.is_some() as u32 as f32;
            c.behind_step = (p.size.0 as f32 / p.behind_width as f32).log2();
            c.depth_texel = [1.0 / p.depth_size.0 as f32, 1.0 / p.depth_size.1 as f32];
            if !p.has_sky {
                c.wind = 0.0;
            }
            gpu.draw(target, size, &gpu.picture_ps, &c, &[Some(p.color.clone()), Some(p.depth.clone()), p.behind.clone()], false);
        }
        Live::Video { video, stage } => {
            if stage.is_none() {
                *stage = Some(Stage::new(gpu, size)?);
            }
            let stage = stage.as_ref().unwrap();
            video.blit(gpu, &stage.raw, size)?;
            unsafe {
                gpu.ctx.CopySubresourceRegion(&stage.color, 0, 0, 0, 0, &stage.raw, 0, None);
                gpu.ctx.GenerateMips(&stage.view);
            }
            c.wind = 0.0; // Nothing says where the sky is.
            c.depth_texel = [1.0; 2];
            gpu.draw(target, size, &gpu.picture_ps, &c, &[Some(stage.view.clone()), ground], false);
        }
    }
    Ok(())
}
