//! Hardware video decoding with Media Foundation, looping without a gap.
//! Without video hardware (virtual machines, basic drivers) the processor does the work.
use crate::{
    constants::{Constants, cover},
    gpu::Gpu,
};
use std::{
    mem::ManuallyDrop,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{Direct3D11::*, Dxgi::Common::*},
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, StructuredStorage::PROPVARIANT},
    },
    core::{Error, GUID, HSTRING, Interface, Result},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;

struct Frame {
    texture: ID3D11Texture2D,
    slice: u32,
    /// Position on the endless timeline, counting every loop so far.
    at: i64,
    // The decoder reuses the texture as soon as this is released.
    _sample: IMFSample,
}

struct Processor {
    video: ID3D11VideoDevice,
    ctx: ID3D11VideoContext,
    list: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    out_size: (u32, u32),
}

pub struct Video {
    reader: IMFSourceReader,
    device: ID3D11Device,
    /// Decoded frame size, which can include padding.
    coded: (u32, u32),
    /// The part that is actually picture.
    shown: RECT,
    pub frame_time: Duration,
    current: Option<Frame>,
    next: Option<Frame>,
    loop_start: i64,
    last_end: i64,
    /// When timeline zero happened on the clock.
    origin: Option<Instant>,
    processor: Option<Processor>,
    /// No video hardware: frames arrive as plain BGRX in ordinary memory.
    software: bool,
    /// Bytes per row of a software frame; negative when the bottom row comes first.
    stride: i32,
}

// Every object here is free-threaded, and a `Video` is only used by one thread at a time.
unsafe impl Send for Video {}

pub(crate) fn startup() -> Result<()> {
    static STARTED: OnceLock<Result<()>> = OnceLock::new();
    STARTED.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }).clone()
}

fn pair(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

fn ticks(d: i64) -> Duration {
    Duration::from_nanos(d.max(0) as u64 * 100)
}

impl Video {
    /// Opens a file and decodes its first frame. Slow, so call it off the render thread.
    pub fn open(device: &ID3D11Device, path: &Path) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            startup()?;
            let software = device.cast::<ID3D11VideoDevice>().is_err();
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 3)?;
            let attributes = attributes.unwrap();
            if software {
                attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            } else {
                let (mut token, mut manager) = (0, None);
                MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                let manager = manager.unwrap();
                manager.ResetDevice(device, token)?;
                attributes.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
                attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            }
            attributes.SetUINT32(&MF_LOW_LATENCY, 1)?; // Fewer frames held in memory.
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &attributes)?;
            reader.SetStreamSelection(ALL, false)?;
            reader.SetStreamSelection(VIDEO, true)?;

            let mut chosen = Err(Error::from(MF_E_INVALIDMEDIATYPE));
            let formats: &[GUID] = if software { &[MFVideoFormat_RGB32] } else { &[MFVideoFormat_NV12, MFVideoFormat_P010] };
            for format in formats {
                let wanted = MFCreateMediaType()?;
                wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                wanted.SetGUID(&MF_MT_SUBTYPE, format)?;
                chosen = reader.SetCurrentMediaType(VIDEO, None, &wanted);
                if chosen.is_ok() {
                    break;
                }
            }
            chosen?;

            let mut video = Self {
                device: device.clone(),
                coded: (0, 0),
                shown: RECT::default(),
                frame_time: Duration::from_millis(33),
                current: None,
                next: None,
                loop_start: 0,
                last_end: 0,
                origin: None,
                processor: None,
                software,
                stride: 0,
                reader,
            };
            video.read_format()?;
            video.next = video.decode()?;
            if video.next.is_none() {
                return Err(Error::from(MF_E_INVALIDMEDIATYPE));
            }
            Ok(video)
        }
    }

    pub fn size(&self) -> (u32, u32) {
        ((self.shown.right - self.shown.left).max(1) as u32, (self.shown.bottom - self.shown.top).max(1) as u32)
    }

    fn read_format(&mut self) -> Result<()> {
        unsafe {
            let format = self.reader.GetCurrentMediaType(VIDEO)?;
            self.coded = pair(format.GetUINT64(&MF_MT_FRAME_SIZE)?);
            self.shown = RECT { left: 0, top: 0, right: self.coded.0 as i32, bottom: self.coded.1 as i32 };
            let mut area = MFVideoArea::default();
            let bytes = std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
            if format.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).is_ok() && area.Area.cx > 0 && area.Area.cy > 0 {
                let (x, y) = (area.OffsetX.value as i32, area.OffsetY.value as i32);
                self.shown = RECT { left: x, top: y, right: x + area.Area.cx, bottom: y + area.Area.cy };
            }
            self.stride = format.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(self.coded.0 as i32 * 4, |s| s as i32);
            let (num, den) = format.GetUINT64(&MF_MT_FRAME_RATE).map_or((30, 1), pair);
            let fps = (num as f64 / den.max(1) as f64).clamp(1.0, 240.0);
            self.frame_time = Duration::from_secs_f64(1.0 / fps);
        }
        Ok(())
    }

    /// The next frame, rewinding at the end. `None` only if the file has no frames.
    fn decode(&mut self) -> Result<Option<Frame>> {
        let mut rewound = false;
        loop {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            unsafe { self.reader.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))? };
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                self.read_format()?;
                self.processor = None;
            }
            if let Some(sample) = sample {
                let length = unsafe { sample.GetSampleDuration() }.unwrap_or(self.frame_time.as_nanos() as i64 / 100);
                let at = self.loop_start + time;
                self.last_end = self.last_end.max(at + length.max(1));
                let (texture, slice) = self.frame_texture(&sample)?;
                return Ok(Some(Frame { texture, slice, at, _sample: sample }));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                if rewound {
                    return Ok(None);
                }
                rewound = true;
                self.loop_start = self.last_end;
                unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0i64))? };
            }
        }
    }

    fn frame_texture(&self, sample: &IMFSample) -> Result<(ID3D11Texture2D, u32)> {
        if self.software {
            return self.software_texture(sample).map(|t| (t, 0));
        }
        unsafe {
            let buffer = sample.GetBufferByIndex(0)?;
            if let Ok(gpu) = buffer.cast::<IMFDXGIBuffer>() {
                let mut raw = std::ptr::null_mut();
                gpu.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                return Ok((ID3D11Texture2D::from_raw(raw), gpu.GetSubresourceIndex()?));
            }
            // No hardware decoder for this file: it was decoded into ordinary memory.
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let (w, h) = self.coded;
            let wide = length as u64 >= w as u64 * h as u64 * 3; // P010 has two bytes per sample
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: if wide { DXGI_FORMAT_P010 } else { DXGI_FORMAT_NV12 },
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_DECODER.0 as u32,
                ..Default::default()
            };
            let pitch = if wide { w * 2 } else { w };
            let result = if (length as u64) < pitch as u64 * h as u64 * 3 / 2 {
                Err(Error::from(MF_E_BUFFERTOOSMALL))
            } else {
                let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.cast(), SysMemPitch: pitch, SysMemSlicePitch: 0 };
                let mut texture = None;
                self.device.CreateTexture2D(&desc, Some(&init), Some(&mut texture)).map(|()| (texture.unwrap(), 0))
            };
            let _ = buffer.Unlock();
            result
        }
    }

    /// Uploads just the part of a software frame that is picture, top row first.
    fn software_texture(&self, sample: &IMFSample) -> Result<ID3D11Texture2D> {
        let ((w, h), pitch) = (self.size(), self.stride.unsigned_abs() as usize);
        let row = w as usize * 4;
        let mut pixels = Vec::with_capacity(row * h as usize);
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let bytes = std::slice::from_raw_parts(data, length as usize);
            for y in 0..h as usize {
                let y = y + self.shown.top as usize;
                let y = if self.stride < 0 { (self.coded.1 as usize).saturating_sub(y + 1) } else { y };
                let start = y * pitch + self.shown.left as usize * 4;
                pixels.extend_from_slice(bytes.get(start..start + row).unwrap_or(&[]));
            }
            let _ = buffer.Unlock();
            if pixels.len() != row * h as usize {
                return Err(Error::from(MF_E_BUFFERTOOSMALL));
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8X8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr().cast(), SysMemPitch: row as u32, SysMemSlicePitch: 0 };
            let mut texture = None;
            self.device.CreateTexture2D(&desc, Some(&init), Some(&mut texture))?;
            Ok(texture.unwrap())
        }
    }

    /// Moves to the frame that belongs at `now` and says when the one after is due.
    pub fn advance(&mut self, now: Instant) -> Result<Instant> {
        let first = self.next.as_ref().map_or(0, |f| f.at);
        let origin = *self.origin.get_or_insert_with(|| now.checked_sub(ticks(first)).unwrap_or(now));
        let soon = now + self.frame_time / 3;
        let mut skipped = 0;
        while let Some(next) = &self.next {
            if origin + ticks(next.at) > soon {
                break;
            }
            self.current = self.next.take();
            self.next = self.decode()?;
            skipped += 1;
            if skipped > 3 {
                self.origin = None; // Too far behind to catch up; carry on from here.
                break;
            }
        }
        Ok(match (&self.next, self.origin) {
            (Some(next), Some(origin)) => origin + ticks(next.at),
            _ => now + self.frame_time,
        })
    }

    /// Call after a pause so playback continues from where it stopped.
    pub fn resume(&mut self) {
        self.origin = None;
    }

    /// Scales, crops and converts the current frame into a BGRA texture, using fixed-function
    /// video hardware where there is any.
    pub fn blit(&mut self, gpu: &Gpu, out: &ID3D11Texture2D, out_size: (u32, u32)) -> Result<()> {
        if self.current.is_none() {
            self.current = self.next.take();
            self.next = self.decode()?;
        }
        let Some(frame) = &self.current else { return Ok(()) };
        if self.software {
            let mut target = None;
            unsafe { gpu.device.CreateRenderTargetView(out, None, Some(&mut target))? };
            let c = Constants { fade: 1.0, uv_scale: cover(self.size(), out_size), ..Default::default() };
            gpu.draw(target.as_ref().unwrap(), out_size, &gpu.blend_ps, &c, &[Some(gpu.view(&frame.texture)?)], false);
            return Ok(());
        }
        if self.processor.as_ref().is_none_or(|p| p.out_size != out_size) {
            self.processor = Some(Processor::new(gpu, self, out_size)?);
        }
        let p = self.processor.as_ref().unwrap();
        unsafe {
            let desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
            let mut output = None;
            p.video.CreateVideoProcessorOutputView(out, &p.list, &desc, Some(&mut output))?;
            let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: frame.slice },
                },
            };
            let mut input = None;
            p.video.CreateVideoProcessorInputView(&frame.texture, &p.list, &desc, Some(&mut input))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(input),
                ..Default::default()
            };
            let result = p.ctx.VideoProcessorBlt(&p.processor, output.as_ref().unwrap(), 0, std::slice::from_ref(&stream));
            ManuallyDrop::drop(&mut stream.pInputSurface);
            result
        }
    }
}

impl Processor {
    fn new(gpu: &Gpu, source: &Video, out_size: (u32, u32)) -> Result<Self> {
        unsafe {
            let video: ID3D11VideoDevice = gpu.device.cast()?;
            let ctx: ID3D11VideoContext = gpu.ctx.cast()?;
            let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputWidth: source.coded.0,
                InputHeight: source.coded.1,
                OutputWidth: out_size.0,
                OutputHeight: out_size.1,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
                ..Default::default()
            };
            let list = video.CreateVideoProcessorEnumerator(&desc)?;
            let processor = video.CreateVideoProcessor(&list, 0)?;
            let (w, h) = source.size();
            let shown = cover((w, h), out_size);
            let (cw, ch) = ((w as f32 * shown[0]) as i32, (h as f32 * shown[1]) as i32);
            let (x, y) = (source.shown.left + (w as i32 - cw) / 2, source.shown.top + (h as i32 - ch) / 2);
            let crop = RECT { left: x, top: y, right: x + cw, bottom: y + ch };
            let full = RECT { left: 0, top: 0, right: out_size.0 as i32, bottom: out_size.1 as i32 };
            ctx.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&crop));
            ctx.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&full));
            ctx.VideoProcessorSetOutputTargetRect(&processor, true, Some(&full));
            // Drivers' automatic "enhancements" cost power and change colours.
            ctx.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            if let Ok(ctx1) = ctx.cast::<ID3D11VideoContext1>() {
                let input = if h > 576 { DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709 } else { DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601 };
                ctx1.VideoProcessorSetStreamColorSpace1(&processor, 0, input);
                ctx1.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            }
            Ok(Self { video, ctx, list, processor, out_size })
        }
    }
}
