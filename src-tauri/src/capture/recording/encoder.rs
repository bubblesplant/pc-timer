use std::{
    ffi::c_void, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut, slice, sync::OnceLock,
    time::Duration,
};

use image::{RgbaImage, imageops};
use windows::{
    Win32::{
        Foundation::E_POINTER,
        Media::MediaFoundation::{
            IMFActivate, IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSinkWriter,
            IMFSourceReader, MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AVG_BITRATE,
            MF_MT_DEFAULT_STRIDE, MF_MT_FIXED_SIZE_SAMPLES, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
            MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SAMPLE_SIZE,
            MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE,
            MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX, MF_SOURCE_READER_ALL_STREAMS,
            MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
            MF_VERSION, MFMediaType_Video, MFNominalRange_16_235, MFSTARTUP_FULL,
            MFT_CATEGORY_VIDEO_DECODER, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_SYNCMFT,
            MFT_REGISTER_TYPE_INFO, MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
            MFVideoTransferMatrix_BT709,
        },
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
    },
    core::{GUID, HRESULT, Interface, PCWSTR},
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};
use windows_sys::core::w;

use crate::toolbox_error::CommandError;

const MIN_SIDE: u32 = 16;
pub(super) const LONG_EDGE: u32 = 1920;
pub(super) const SHORT_EDGE: u32 = 1080;
pub(super) const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn unavailable() -> CommandError {
    CommandError::unavailable("Windows 没有可用的 H.264 编码器。请检查媒体功能组件。")
}

fn encoding_error(error: windows::core::Error) -> CommandError {
    CommandError::io(format!("Windows 视频编码失败（{}）。", error.code()))
}

fn decoder_unavailable() -> CommandError {
    CommandError::unavailable("Windows 没有可用的视频解码组件，无法导出 GIF。")
}

pub(super) fn decoding_error(error: windows::core::Error) -> CommandError {
    CommandError::io(format!("Windows 无法读取录屏帧（{}）。", error.code()))
}

struct Library(HMODULE);

impl Library {
    fn open(name: *const u16) -> Result<Self, CommandError> {
        let handle = unsafe { LoadLibraryExW(name, null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if handle.is_null() {
            Err(unavailable())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

macro_rules! symbol {
    ($library:expr, $name:literal, $signature:ty) => {
        symbol!($library, $name, $signature, unavailable)
    };
    ($library:expr, $name:literal, $signature:ty, $missing:expr) => {{
        let name = concat!($name, "\0");
        let address = unsafe { GetProcAddress($library.0, name.as_ptr()) }.ok_or_else($missing)?;
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $signature>(address) }
    }};
}

struct Com;

impl Com {
    fn start() -> Result<Self, CommandError> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(encoding_error)?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

type CreateMediaType = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateMemoryBuffer = unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT;
type CreateSample = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type CreateSourceReader =
    unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT;
type CreateSinkWriter =
    unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type Enumerate = unsafe extern "system" fn(
    GUID,
    i32,
    *const MFT_REGISTER_TYPE_INFO,
    *const MFT_REGISTER_TYPE_INFO,
    *mut *mut Option<IMFActivate>,
    *mut u32,
) -> HRESULT;
type Shutdown = unsafe extern "system" fn() -> HRESULT;

struct MediaFoundation {
    create_media_type: CreateMediaType,
    create_memory_buffer: CreateMemoryBuffer,
    create_sample: CreateSample,
    create_sink_writer: CreateSinkWriter,
    enumerate: Enumerate,
    shutdown: Shutdown,
    platform: Library,
    readwrite: Library,
    _com: Com,
}

impl MediaFoundation {
    fn start() -> Result<Self, CommandError> {
        let com = Com::start()?;
        let platform = Library::open(w!("mfplat.dll"))?;
        let readwrite = Library::open(w!("mfreadwrite.dll"))?;
        let create_media_type = symbol!(platform, "MFCreateMediaType", CreateMediaType);
        let create_memory_buffer = symbol!(platform, "MFCreateMemoryBuffer", CreateMemoryBuffer);
        let create_sample = symbol!(platform, "MFCreateSample", CreateSample);
        let create_sink_writer = symbol!(readwrite, "MFCreateSinkWriterFromURL", CreateSinkWriter);
        let enumerate = symbol!(platform, "MFTEnumEx", Enumerate);
        let shutdown = symbol!(platform, "MFShutdown", Shutdown);
        let startup = symbol!(
            platform,
            "MFStartup",
            unsafe extern "system" fn(u32, u32) -> HRESULT
        );
        unsafe { startup(MF_VERSION, MFSTARTUP_FULL) }
            .ok()
            .map_err(|_| unavailable())?;
        Ok(Self {
            create_media_type,
            create_memory_buffer,
            create_sample,
            create_sink_writer,
            enumerate,
            shutdown,
            platform,
            readwrite,
            _com: com,
        })
    }

    fn supports_codec(&self, category: GUID, input: GUID, output: GUID) -> bool {
        let input = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: input,
        };
        let output = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: output,
        };
        let mut activates = null_mut();
        let mut count = 0;
        let result = unsafe {
            (self.enumerate)(
                category,
                MFT_ENUM_FLAG_SYNCMFT.0,
                &input,
                &output,
                &mut activates,
                &mut count,
            )
        };
        if !activates.is_null() {
            for active in unsafe { slice::from_raw_parts_mut(activates, count as usize) } {
                drop(active.take());
            }
            unsafe { CoTaskMemFree(Some(activates.cast())) };
        }
        result.is_ok() && count > 0
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        let _ = unsafe { (self.shutdown)() };
    }
}

fn probe(check: impl FnOnce(&MediaFoundation) -> bool + Send + 'static) -> bool {
    std::thread::Builder::new()
        .name("recording-codec-probe".into())
        .spawn(move || MediaFoundation::start().is_ok_and(|platform| check(&platform)))
        .ok()
        .and_then(|worker| worker.join().ok())
        .unwrap_or(false)
}

pub(super) fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        probe(|platform| {
            platform.supports_codec(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFVideoFormat_NV12,
                MFVideoFormat_H264,
            )
        })
    })
}

pub(super) fn gif_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        probe(|platform| {
            RgbSource::factories(platform).is_ok()
                && platform.supports_codec(
                    MFT_CATEGORY_VIDEO_DECODER,
                    MFVideoFormat_H264,
                    MFVideoFormat_NV12,
                )
        })
    })
}

fn create<Output: Interface>(
    construct: impl FnOnce(*mut *mut c_void) -> HRESULT,
) -> windows::core::Result<Output> {
    let mut output = null_mut();
    construct(&mut output).ok()?;
    if output.is_null() {
        return Err(E_POINTER.into());
    }
    Ok(unsafe { Output::from_raw(output) })
}

pub(super) struct RgbSource {
    pub(super) reader: IMFSourceReader,
    _platform: MediaFoundation,
}

impl RgbSource {
    fn factories(
        platform: &MediaFoundation,
    ) -> Result<(CreateAttributes, CreateSourceReader), CommandError> {
        let create_attributes = symbol!(
            platform.platform,
            "MFCreateAttributes",
            CreateAttributes,
            decoder_unavailable
        );
        let create_reader = symbol!(
            platform.readwrite,
            "MFCreateSourceReaderFromURL",
            CreateSourceReader,
            decoder_unavailable
        );
        Ok((create_attributes, create_reader))
    }

    pub(super) fn open(path: &Path) -> Result<Self, CommandError> {
        let platform = MediaFoundation::start().map_err(|_| decoder_unavailable())?;
        let (create_attributes, create_reader) = Self::factories(&platform)?;
        let attributes: IMFAttributes =
            create(|out| unsafe { create_attributes(out, 1) }).map_err(decoding_error)?;
        let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let reader = (|| unsafe {
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader: IMFSourceReader =
                create(|out| create_reader(PCWSTR(path.as_ptr()), attributes.as_raw(), out))?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO_STREAM, true)?;
            let media: IMFMediaType = create(|out| (platform.create_media_type)(out))?;
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(VIDEO_STREAM, None, &media)?;
            Ok(reader)
        })()
        .map_err(decoding_error)?;
        Ok(Self {
            reader,
            _platform: platform,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameSize {
    width: u32,
    height: u32,
    scaled_width: u32,
    scaled_height: u32,
}

impl FrameSize {
    pub(super) fn fit(width: u32, height: u32) -> Result<Self, CommandError> {
        if width < MIN_SIDE || height < MIN_SIDE {
            return Err(CommandError::invalid("录屏选区的宽和高至少为 16 像素。"));
        }
        let (max_width, max_height) = if width >= height {
            (LONG_EDGE, SHORT_EDGE)
        } else {
            (SHORT_EDGE, LONG_EDGE)
        };
        let scale = (f64::from(max_width) / f64::from(width))
            .min(f64::from(max_height) / f64::from(height))
            .min(1.0);
        let scaled_width = (f64::from(width) * scale).round().max(1.0) as u32;
        let scaled_height = (f64::from(height) * scale).round().max(1.0) as u32;
        if scaled_width < MIN_SIDE || scaled_height < MIN_SIDE {
            return Err(CommandError::limit("录屏选区过于狭长，请调整宽高后重试。"));
        }
        Ok(Self {
            width: scaled_width.next_multiple_of(2),
            height: scaled_height.next_multiple_of(2),
            scaled_width,
            scaled_height,
        })
    }

    fn sample_size(self) -> u32 {
        self.width * self.height * 3 / 2
    }
}

fn packed_pair(first: u32, second: u32) -> u64 {
    (u64::from(first) << 32) | u64::from(second)
}

fn media_type(
    platform: &MediaFoundation,
    size: FrameSize,
    fps: u32,
    subtype: &GUID,
) -> windows::core::Result<IMFMediaType> {
    let media: IMFMediaType = create(|out| unsafe { (platform.create_media_type)(out) })?;
    unsafe {
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, packed_pair(size.width, size.height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, packed_pair(fps, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed_pair(1, 1))?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        media.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        media.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        media.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        media.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        if subtype == &MFVideoFormat_H264 {
            let bitrate = (size.width * size.height * fps / 5).clamp(500_000, 10_000_000);
            media.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        } else {
            media.SetUINT32(&MF_MT_DEFAULT_STRIDE, size.width)?;
            media.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            media.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            media.SetUINT32(&MF_MT_SAMPLE_SIZE, size.sample_size())?;
        }
    }
    Ok(media)
}

fn rgb(color: &[u8]) -> [i32; 3] {
    [
        i32::from(color[0]),
        i32::from(color[1]),
        i32::from(color[2]),
    ]
}

fn luma([red, green, blue]: [i32; 3]) -> u8 {
    (((47 * red + 157 * green + 16 * blue + 128) >> 8) + 16) as u8
}

fn chroma(pixels: [[i32; 3]; 4]) -> [u8; 2] {
    let average = |channel| (pixels.iter().map(|pixel| pixel[channel]).sum::<i32>() + 2) / 4;
    let (red, green, blue) = (average(0), average(1), average(2));
    [
        (((-26 * red - 86 * green + 112 * blue + 128) >> 8) + 128) as u8,
        (((112 * red - 102 * green - 10 * blue + 128) >> 8) + 128) as u8,
    ]
}

fn write_nv12(frame: &RgbaImage, size: FrameSize, target: &mut [u8]) {
    let width = size.width as usize;
    let height = size.height as usize;
    let (luma_plane, chroma_plane) = target.split_at_mut(width * height);
    let color = |column: usize, row: usize| {
        rgb(&frame
            .get_pixel(
                (column as u32).min(size.scaled_width - 1),
                (row as u32).min(size.scaled_height - 1),
            )
            .0)
    };
    for row in (0..height).step_by(2) {
        for column in (0..width).step_by(2) {
            let colors = [
                color(column, row),
                color(column + 1, row),
                color(column, row + 1),
                color(column + 1, row + 1),
            ];
            let top = row * width + column;
            let bottom = top + width;
            luma_plane[top] = luma(colors[0]);
            luma_plane[top + 1] = luma(colors[1]);
            luma_plane[bottom] = luma(colors[2]);
            luma_plane[bottom + 1] = luma(colors[3]);
            let chroma_offset = row / 2 * width + column;
            chroma_plane[chroma_offset..chroma_offset + 2].copy_from_slice(&chroma(colors));
        }
    }
}

pub(super) struct Encoder {
    writer: IMFSinkWriter,
    platform: MediaFoundation,
    index: u32,
    size: FrameSize,
    duration: i64,
    last_time: Option<i64>,
}

impl Encoder {
    pub(super) fn open(path: &Path, size: FrameSize, fps: u32) -> Result<Self, CommandError> {
        let platform = MediaFoundation::start()?;
        let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let writer: IMFSinkWriter = create(|out| unsafe {
            (platform.create_sink_writer)(PCWSTR(path.as_ptr()), null_mut(), null_mut(), out)
        })
        .map_err(encoding_error)?;
        let output =
            media_type(&platform, size, fps, &MFVideoFormat_H264).map_err(encoding_error)?;
        let input =
            media_type(&platform, size, fps, &MFVideoFormat_NV12).map_err(encoding_error)?;
        let index = unsafe {
            let index = writer.AddStream(&output).map_err(encoding_error)?;
            writer
                .SetInputMediaType(index, &input, None)
                .map_err(encoding_error)?;
            writer.BeginWriting().map_err(encoding_error)?;
            index
        };
        Ok(Self {
            writer,
            platform,
            index,
            size,
            duration: 10_000_000 / i64::from(fps),
            last_time: None,
        })
    }

    pub(super) fn write(
        &mut self,
        mut frame: RgbaImage,
        elapsed: Duration,
        paint: impl FnOnce(&mut RgbaImage),
    ) -> Result<(), CommandError> {
        if frame.dimensions() != (self.size.scaled_width, self.size.scaled_height) {
            frame = imageops::resize(
                &frame,
                self.size.scaled_width,
                self.size.scaled_height,
                imageops::FilterType::Triangle,
            );
        }
        paint(&mut frame);

        let buffer: IMFMediaBuffer = create(|out| unsafe {
            (self.platform.create_memory_buffer)(self.size.sample_size(), out)
        })
        .map_err(encoding_error)?;
        let mut bytes = null_mut();
        unsafe {
            buffer
                .Lock(&mut bytes, None, None)
                .map_err(encoding_error)?;
            if bytes.is_null() {
                let _ = buffer.Unlock();
                return Err(CommandError::io("无法分配录屏帧缓存。"));
            }
            write_nv12(
                &frame,
                self.size,
                slice::from_raw_parts_mut(bytes, self.size.sample_size() as usize),
            );
            buffer.Unlock().map_err(encoding_error)?;
            buffer
                .SetCurrentLength(self.size.sample_size())
                .map_err(encoding_error)?;
        }
        let sample: IMFSample =
            create(|out| unsafe { (self.platform.create_sample)(out) }).map_err(encoding_error)?;
        let timestamp = self.last_time.map_or(0, |last| {
            let clock = (elapsed.as_nanos() / 100).min(i64::MAX as u128) as i64;
            clock.max(last + self.duration)
        });
        unsafe {
            sample.AddBuffer(&buffer).map_err(encoding_error)?;
            sample.SetSampleTime(timestamp).map_err(encoding_error)?;
            sample
                .SetSampleDuration(self.duration)
                .map_err(encoding_error)?;
            self.writer
                .WriteSample(self.index, &sample)
                .map_err(encoding_error)?;
        }
        self.last_time = Some(timestamp);
        Ok(())
    }

    pub(super) fn finish(self) -> Result<(), CommandError> {
        unsafe { self.writer.Finalize() }.map_err(encoding_error)
    }
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    #[test]
    fn fits_landscape_and_portrait_without_stretching_or_odd_dimensions() {
        let landscape = FrameSize::fit(3_840, 2_160).unwrap();
        assert_eq!((landscape.width, landscape.height), (1_920, 1_080));
        let portrait = FrameSize::fit(720, 1_281).unwrap();
        assert_eq!((portrait.width, portrait.height), (720, 1_282));
        assert_eq!(portrait.scaled_height, 1_281);
        assert!(FrameSize::fit(10, 100).is_err());
    }

    #[test]
    fn nv12_preserves_top_down_rows_and_repeats_an_odd_edge() {
        let size = FrameSize::fit(17, 17).unwrap();
        let mut frame = RgbaImage::from_pixel(17, 17, Rgba([0, 0, 0, 255]));
        frame.put_pixel(0, 0, Rgba([255, 255, 255, 255]));
        frame.put_pixel(16, 16, Rgba([255, 255, 255, 255]));
        let mut nv12 = vec![0; size.sample_size() as usize];
        write_nv12(&frame, size, &mut nv12);
        assert_eq!(&nv12[..2], &[235, 16]);
        assert_eq!(&nv12[322..324], &[235, 235]);
        assert!(nv12[324..].iter().all(|channel| *channel == 128));
    }
}
