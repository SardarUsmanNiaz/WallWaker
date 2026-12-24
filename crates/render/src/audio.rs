//! Listens to what the PC is playing and boils it down to three levels.
//! Nothing is recorded: each block is reduced to three numbers and dropped.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread::JoinHandle,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        Media::Audio::*,
        System::{Com::*, Threading::*},
    },
    core::Result,
};

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    bands: [AtomicU32; 3],
}

pub struct Listener {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn start() -> Self {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let thread = std::thread::Builder::new()
            .name("audio".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                // The output device can vanish or change; try again until told to stop.
                while !theirs.stop.load(Relaxed) {
                    let _ = unsafe { listen(&theirs) };
                    theirs.bands.iter().for_each(|b| b.store(0, Relaxed));
                    for _ in 0..20 {
                        if theirs.stop.load(Relaxed) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
            })
            .ok();
        Self { shared, thread }
    }

    /// Bass, mid and treble, each about 0..=1.
    pub fn levels(&self) -> [f32; 3] {
        [0, 1, 2].map(|i| f32::from_bits(self.shared.bands[i].load(Relaxed)))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Splits sound into three bands and follows how loud each one is.
struct Analyser {
    low: f32,
    high: f32,
    k_low: f32,
    k_high: f32,
    peak: [f32; 3],
    level: [f32; 3],
    rate: f32,
}

impl Analyser {
    fn new(rate: f32) -> Self {
        let k = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        Self { low: 0.0, high: 0.0, k_low: k(150.0), k_high: k(2500.0), peak: [0.05; 3], level: [0.0; 3], rate }
    }

    fn feed(&mut self, mono: impl Iterator<Item = f32>) -> [f32; 3] {
        let (mut sum, mut n) = ([0.0f32; 3], 0u32);
        for s in mono {
            self.low += self.k_low * (s - self.low);
            self.high += self.k_high * (s - self.high);
            for (total, band) in sum.iter_mut().zip([self.low, self.high - self.low, s - self.high]) {
                *total += band * band;
            }
            n += 1;
        }
        if n == 0 {
            return self.level;
        }
        let dt = n as f32 / self.rate;
        for i in 0..3 {
            let rms = (sum[i] / n as f32).sqrt();
            // Follow the recent maximum so quiet and loud listeners see the same movement.
            self.peak[i] = rms.max(self.peak[i] * (-dt / 6.0).exp()).max(0.01);
            let target = (rms / self.peak[i]).powi(2) * (rms * 60.0).min(1.0);
            let time = if target > self.level[i] { 0.025 } else { 0.22 };
            self.level[i] += (target - self.level[i]) * (1.0 - (-dt / time).exp());
        }
        self.level
    }
}

unsafe fn listen(shared: &Shared) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        // Windows converts to this for us, so there is only one format to handle.
        let format = WAVEFORMATEX {
            wFormatTag: 3, // 32-bit float
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 400_000, 0, &format, None)?;
        let event = CreateEventW(None, false, false, None)?;
        client.SetEventHandle(event)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut analyser = Analyser::new(48_000.0);
        let result = loop {
            if shared.stop.load(Relaxed) {
                break Ok(());
            }
            // Nothing playing means no events, so this mostly just waits.
            let heard = WaitForSingleObject(event, 200) == WAIT_OBJECT_0;
            let mut levels = analyser.level;
            if !heard {
                levels = analyser.feed(std::iter::repeat_n(0.0, 9_600));
            }
            let drained = loop {
                match capture.GetNextPacketSize() {
                    Ok(0) => break Ok(()),
                    Err(e) => break Err(e),
                    Ok(_) => {}
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                if let Err(e) = capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) {
                    break Err(e);
                }
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    levels = analyser.feed(std::iter::repeat_n(0.0, frames as usize));
                } else {
                    let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * 2);
                    levels = analyser.feed(samples.as_chunks::<2>().0.iter().map(|s| (s[0] + s[1]) * 0.5));
                }
                let _ = capture.ReleaseBuffer(frames);
            };
            for (slot, level) in shared.bands.iter().zip(levels) {
                slot.store(level.clamp(0.0, 1.5).to_bits(), Relaxed);
            }
            if drained.is_err() {
                break drained;
            }
        };
        let _ = client.Stop();
        let _ = CloseHandle(event);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, volume: f32) -> [f32; 3] {
        let mut a = Analyser::new(48_000.0);
        let wave = move |i: usize| (i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * volume;
        (0..100).map(|block| a.feed((block * 480..(block + 1) * 480).map(wave))).last().unwrap()
    }

    #[test]
    fn bass_drives_the_bass_band_at_any_volume() {
        for volume in [0.1, 0.9] {
            let l = tone(60.0, volume);
            assert!(l[0] > 0.6 && l[2] < 0.35, "{volume}: {l:?}");
        }
        assert!(tone(8_000.0, 0.5)[2] > 0.6);
    }

    #[test]
    fn silence_is_zero() {
        assert_eq!(tone(60.0, 0.0), [0.0; 3]);
    }
}
