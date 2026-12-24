//! Writes H.264 video with the encoder that comes with Windows.
use std::path::Path;
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
    },
    core::HSTRING,
};

pub struct Writer {
    sink: IMFSinkWriter,
    stream: u32,
}

fn pack(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

impl Writer {
    /// `ticks` is how long a frame lasts, in 100 ns. `bits` is the budget for each pixel each second.
    pub fn new(target: &Path, w: u32, h: u32, ticks: i64, bits: u32) -> windows::core::Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            crate::video::startup()?;
            let sink = MFCreateSinkWriterFromURL(&HSTRING::from(target), None, None)?;
            let kind = |format| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &format)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, pack(10_000_000, ticks.clamp(100_000, 10_000_000) as u32))?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
                Ok(t)
            };
            let out = kind(MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, (w * h * bits).clamp(1_500_000, 40_000_000))?;
            // Say which colours these are. Players guess otherwise, and not all guess the same.
            // Windows converts small videos with the older formula, whatever is asked for here.
            let matrix = if h > crate::video::SD_LINES { MFVideoTransferMatrix_BT709 } else { MFVideoTransferMatrix_BT601 };
            out.SetUINT32(&MF_MT_YUV_MATRIX, matrix.0 as u32)?;
            out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            let stream = sink.AddStream(&out)?;
            let input = kind(MFVideoFormat_RGB32)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?; // Positive: top row first.
            // Aim for even quality instead of a fixed rate, or the first frames come out coarse.
            let mut how = None;
            MFCreateAttributes(&mut how, 2)?;
            let how = how.unwrap();
            how.SetUINT32(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_Quality.0 as u32)?;
            how.SetUINT32(&CODECAPI_AVEncCommonQuality, 86)?;
            sink.SetInputMediaType(stream, &input, &how).or_else(|_| sink.SetInputMediaType(stream, &input, None))?;
            sink.BeginWriting()?;
            Ok(Self { sink, stream })
        }
    }

    /// Adds one frame, top row first.
    pub fn add(&self, bgra: &[u8], time: i64, length: i64) -> windows::core::Result<()> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(bgra.len() as u32)?;
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), data, bgra.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(bgra.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(length)?;
            self.sink.WriteSample(self.stream, &sample)
        }
    }

    pub fn finish(self) -> windows::core::Result<()> {
        unsafe { self.sink.Finalize() }
    }
}
