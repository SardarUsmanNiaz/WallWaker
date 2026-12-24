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
    colors: DXGI_COLOR_SPACE_TYPE,
}

// Every object here is free-threaded, and a `Video` is only used by one thread at a time.
unsafe impl Send for Video {}

/// Up to this many lines, video that doesn't say otherwise uses the older colour formula.
pub(crate) const SD_LINES: u32 = 576;

/// Which colours a file means, from its labels where it has them.
fn color_space(matrix: Option<u32>, range: Option<u32>, lines: u32) -> DXGI_COLOR_SPACE_TYPE {
    let is = |m: MFVideoTransferMatrix| matrix == Some(m.0 as u32);
    let hd = is(MFVideoTransferMatrix_BT709) || (!is(MFVideoTransferMatrix_BT601) && lines > SD_LINES);
    match (hd, range == Some(MFNominalRange_0_255.0 as u32)) {
        (true, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
        (true, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
        (false, false) => DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601,
        (false, true) => DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601,
    }
}

/// Turns part of an NV12 frame into BGRA. Windows can do this too, but it misreads some labels.
/// `None` if there are fewer bytes than the size promises.
fn to_bgra(nv12: &[u8], coded: (usize, usize), corner: (usize, usize), size: (usize, usize), colors: DXGI_COLOR_SPACE_TYPE) -> Option<Vec<u32>> {
    let ((cw, ch), (left, top), (w, h)) = (coded, corner, size);
    let (luma, chroma) = nv12.split_at_checked(cw * ch)?;
    let sd = colors == DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601 || colors == DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601;
    let full = colors == DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601 || colors == DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709;
    let (kr, kb) = if sd { (0.299, 0.114) } else { (0.2126, 0.0722) };
    let kg = 1.0 - kr - kb;
    let (black, light, tint) = if full { (0, 1.0, 1.0) } else { (16, 255.0 / 219.0, 255.0 / 224.0) };
    let fixed = |v: f64| (v * 65536.0).round() as i32;
    let (y_all, v_red, u_blue) = (fixed(light), fixed(tint * 2.0 * (1.0 - kr)), fixed(tint * 2.0 * (1.0 - kb)));
    let (v_green, u_green) = (fixed(-tint * 2.0 * (1.0 - kr) * kr / kg), fixed(-tint * 2.0 * (1.0 - kb) * kb / kg));
    let mut out = Vec::with_capacity(w * h);
    // What the colour of each column adds, shared by two rows. Kept apart so the loops below run many pixels at once.
    let (mut blue, mut green, mut red) = (vec![0i32; w], vec![0i32; w], vec![0i32; w]);
    for y in 0..h {
        let line = y + top;
        if y == 0 || line % 2 == 0 {
            let uv = chroma.get(line / 2 * cw..)?.get(..cw)?;
            for x in 0..w {
                let at = (x + left) / 2 * 2;
                let (u, v) = (*uv.get(at)? as i32 - 128, *uv.get(at + 1)? as i32 - 128);
                (blue[x], green[x], red[x]) = (u * u_blue + 32768, u * u_green + v * v_green + 32768, v * v_red + 32768);
            }
        }
        let light = luma.get(line * cw + left..)?.get(..w)?;
        out.extend(light.iter().zip(&blue).zip(&green).zip(&red).map(|(((y, b), g), r)| {
            let y = (*y as i32 - black) * y_all;
            let part = |tint: i32| ((y + tint) >> 16).clamp(0, 255) as u32;
            part(*b) | part(*g) << 8 | part(*r) << 16 | 0xff00_0000
        }));
    }
    Some(out)
}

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
                // Fewer frames held in memory. The software decoder gets frame times wrong in this mode.
                attributes.SetUINT32(&MF_LOW_LATENCY, 1)?;
            }
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &attributes)?;
            reader.SetStreamSelection(ALL, false)?;
            reader.SetStreamSelection(VIDEO, true)?;

            let mut chosen = Err(Error::from(MF_E_INVALIDMEDIATYPE));
            let formats: &[GUID] = if software { &[MFVideoFormat_NV12] } else { &[MFVideoFormat_NV12, MFVideoFormat_P010] };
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
                colors: DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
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
            // The decoder doesn't always pass the labels on, so look at the file's own as well.
            let native = self.reader.GetNativeMediaType(VIDEO, 0).ok();
            let label = |key| format.GetUINT32(key).ok().or_else(|| native.as_ref()?.GetUINT32(key).ok());
            self.colors = color_space(label(&MF_MT_YUV_MATRIX), label(&MF_MT_VIDEO_NOMINAL_RANGE), self.size().1);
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

    /// Uploads just the part of a software frame that is picture, as ordinary colours.
    fn software_texture(&self, sample: &IMFSample) -> Result<ID3D11Texture2D> {
        let (w, h) = self.size();
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let bytes = std::slice::from_raw_parts(data, length as usize);
            let corner = (self.shown.left.max(0) as usize, self.shown.top.max(0) as usize);
            let coded = (self.coded.0 as usize, self.coded.1 as usize);
            let pixels = to_bgra(bytes, coded, corner, (w as usize, h as usize), self.colors);
            let _ = buffer.Unlock();
            let pixels = pixels.ok_or(Error::from(MF_E_BUFFERTOOSMALL))?;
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
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 };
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

    /// Moves forward to the frame that belongs this long after the start, whatever the clock says.
    pub fn seek(&mut self, seconds: f64) -> Result<()> {
        let goal = (seconds * 10_000_000.0).round() as i64;
        while self.next.as_ref().is_some_and(|n| n.at <= goal) {
            self.current = self.next.take();
            self.next = self.decode()?;
        }
        Ok(())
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
                ctx1.VideoProcessorSetStreamColorSpace1(&processor, 0, source.colors);
                ctx1.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            }
            Ok(Self { video, ctx, list, processor, out_size })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_frames_get_the_right_colours() {
        // A 4x2 frame of the same red as each formula stores it, with a black column to cut off.
        let frame = |y: u8, u: u8, v: u8| [16, y, y, y, 16, y, y, y, u, v, u, v];
        let wanted = |out: Option<Vec<u32>>| out.unwrap().iter().map(|p| p.to_le_bytes()).all(|p| p[0].abs_diff(40) < 3 && p[1].abs_diff(40) < 3 && p[2].abs_diff(220) < 3);
        for (stored, colors) in [
            (frame(97, 101, 207), DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601),
            (frame(83, 110, 207), DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709),
            (frame(78, 107, 218), DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709),
        ] {
            assert!(wanted(to_bgra(&stored, (4, 2), (1, 0), (3, 2), colors)), "{colors:?}");
        }
        assert!(to_bgra(&[0; 11], (4, 2), (0, 0), (4, 2), DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709).is_none());
    }

    #[test]
    fn labels_win_over_guesses() {
        let (sd, hd) = (Some(MFVideoTransferMatrix_BT601.0 as u32), Some(MFVideoTransferMatrix_BT709.0 as u32));
        let full = Some(MFNominalRange_0_255.0 as u32);
        assert_eq!(color_space(None, None, 480), DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601);
        assert_eq!(color_space(None, None, 1080), DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
        assert_eq!(color_space(hd, None, 480), DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
        assert_eq!(color_space(sd, full, 1080), DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601);
        assert_eq!(color_space(None, full, 1080), DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709);
    }
}
