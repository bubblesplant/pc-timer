use std::{
    io::{self, Write},
    path::Path,
    ptr::null_mut,
    slice,
};

use image::{
    Delay, Frame, RgbaImage,
    codecs::gif::{GifEncoder, Repeat},
    imageops,
};
use windows::{
    Win32::Media::MediaFoundation::{
        IMF2DBuffer2, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader,
        MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_GEOMETRIC_APERTURE,
        MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF2DBuffer_LockFlags_Read,
        MFVideoArea, MFVideoFormat_RGB32,
    },
    core::{GUID, Interface},
};

use crate::toolbox_error::CommandError;

use super::encoder::{LONG_EDGE, RgbSource, SHORT_EDGE, VIDEO_STREAM, decoding_error};

const GIF_EDGE: u32 = 720;
const GIF_SPEED: i32 = 10;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const TICKS_PER_SECOND: i64 = 10_000_000;
const TICKS_PER_CENTISECOND: i64 = TICKS_PER_SECOND / 100;
const H264_MACROBLOCK: u32 = 16;

fn invalid_frame() -> CommandError {
    CommandError::io("录屏帧的像素布局无效，无法导出 GIF。")
}

fn invalid_timing() -> CommandError {
    CommandError::io("录屏帧的时间戳无效，无法导出 GIF。")
}

fn write_failed() -> CommandError {
    CommandError::io("无法写入 GIF，请检查目标文件和磁盘空间。")
}

fn gif_size(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= GIF_EDGE {
        return (width, height);
    }
    let scale = |edge: u32| ((edge * GIF_EDGE + longest / 2) / longest).max(1);
    (scale(width), scale(height))
}

fn copy_bgrx(
    raw: &[u8],
    (width, height): (u32, u32),
    scanline: usize,
    stride: i32,
) -> Option<RgbaImage> {
    let row_bytes = width as usize * 4;
    if (stride.unsigned_abs() as usize) < row_bytes {
        return None;
    }
    let start = i64::try_from(scanline).ok()?;
    let end = start.checked_add(i64::from(height.checked_sub(1)?) * i64::from(stride))?;
    if start.min(end) < 0
        || usize::try_from(start.max(end))
            .ok()?
            .checked_add(row_bytes)?
            > raw.len()
    {
        return None;
    }
    let mut pixels = Vec::with_capacity(row_bytes * height as usize);
    for row in 0..height {
        let offset = (start + i64::from(row) * i64::from(stride)) as usize;
        for pixel in raw[offset..offset + row_bytes].chunks_exact(4) {
            pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
    }
    RgbaImage::from_raw(width, height, pixels)
}

struct Aperture {
    column: u32,
    row: u32,
    size: (u32, u32),
}

impl Aperture {
    fn read(media: &IMFMediaType, key: &GUID, coded: (u32, u32)) -> Option<Self> {
        let mut blob = [0; size_of::<MFVideoArea>()];
        let mut length = 0;
        unsafe { media.GetBlob(key, &mut blob, Some(&mut length)) }.ok()?;
        if length as usize != blob.len() {
            return None;
        }
        let area = unsafe { blob.as_ptr().cast::<MFVideoArea>().read_unaligned() };
        let (column, row) = (
            u32::try_from(area.OffsetX.value).ok()?,
            u32::try_from(area.OffsetY.value).ok()?,
        );
        let (width, height) = (
            u32::try_from(area.Area.cx).ok()?,
            u32::try_from(area.Area.cy).ok()?,
        );
        if area.OffsetX.fract != 0
            || area.OffsetY.fract != 0
            || width.min(height) == 0
            || column.checked_add(width)? > coded.0
            || row.checked_add(height)? > coded.1
        {
            return None;
        }
        Some(Self {
            column,
            row,
            size: (width, height),
        })
    }
}

struct VideoLayout {
    coded: (u32, u32),
    visible: Aperture,
    stride: i32,
    frame_ticks: i64,
}

impl VideoLayout {
    fn read(reader: &IMFSourceReader) -> Result<Self, CommandError> {
        let media = unsafe { reader.GetCurrentMediaType(VIDEO_STREAM) }.map_err(decoding_error)?;
        if unsafe { media.GetGUID(&MF_MT_SUBTYPE) }.map_err(decoding_error)? != MFVideoFormat_RGB32
        {
            return Err(invalid_frame());
        }
        let dimensions = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE) }.map_err(decoding_error)?;
        let (width, height) = ((dimensions >> 32) as u32, dimensions as u32);
        let coded = (width, height);
        if width.min(height) == 0
            || width.max(height) > LONG_EDGE.next_multiple_of(H264_MACROBLOCK)
            || width.min(height) > SHORT_EDGE.next_multiple_of(H264_MACROBLOCK)
        {
            return Err(invalid_frame());
        }
        let visible = [MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_GEOMETRIC_APERTURE]
            .iter()
            .find_map(|attribute| Aperture::read(&media, attribute, coded))
            .unwrap_or(Aperture {
                column: 0,
                row: 0,
                size: coded,
            });
        if visible.size.0.max(visible.size.1) > LONG_EDGE
            || visible.size.0.min(visible.size.1) > SHORT_EDGE
        {
            return Err(invalid_frame());
        }
        let stride = unsafe { media.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
            .map(|stride| stride as i32)
            .unwrap_or(-(width as i32) * 4);
        let frame_ticks = unsafe { media.GetUINT64(&MF_MT_FRAME_RATE) }
            .ok()
            .and_then(|rate| {
                let (numerator, denominator) = ((rate >> 32) as i64, i64::from(rate as u32));
                (TICKS_PER_SECOND * denominator)
                    .checked_div(numerator)
                    .filter(|duration| *duration > 0)
            })
            .unwrap_or(TICKS_PER_SECOND / i64::from(super::MAX_FPS));
        Ok(Self {
            coded,
            visible,
            stride,
            frame_ticks,
        })
    }

    fn copy_visible(&self, raw: &[u8], scanline: usize, stride: i32) -> Option<RgbaImage> {
        if stride.unsigned_abs() < self.coded.0 * 4 {
            return None;
        }
        let offset = i64::try_from(scanline).ok()?.checked_add(
            i64::from(self.visible.row) * i64::from(stride) + i64::from(self.visible.column) * 4,
        )?;
        copy_bgrx(
            raw,
            self.visible.size,
            usize::try_from(offset).ok()?,
            stride,
        )
    }

    fn pixels(&self, sample: &IMFSample) -> Result<RgbaImage, CommandError> {
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(decoding_error)?;
        let image = if let Ok(surface) = buffer.cast::<IMF2DBuffer2>() {
            self.pixels_2d(&surface)?
        } else {
            self.pixels_linear(&buffer)?
        };
        let (width, height) = gif_size(self.visible.size.0, self.visible.size.1);
        if image.dimensions() == (width, height) {
            Ok(image)
        } else {
            Ok(imageops::resize(
                &image,
                width,
                height,
                imageops::FilterType::Triangle,
            ))
        }
    }

    fn pixels_2d(&self, surface: &IMF2DBuffer2) -> Result<RgbaImage, CommandError> {
        let (mut scanline, mut start, mut length, mut pitch) = (null_mut(), null_mut(), 0, 0);
        unsafe {
            surface.Lock2DSize(
                MF2DBuffer_LockFlags_Read,
                &mut scanline,
                &mut pitch,
                &mut start,
                &mut length,
            )
        }
        .map_err(decoding_error)?;
        let image =
            if !start.is_null() && !scanline.is_null() && length as usize <= isize::MAX as usize {
                (scanline as usize)
                    .checked_sub(start as usize)
                    .and_then(|offset| {
                        let raw = unsafe { slice::from_raw_parts(start, length as usize) };
                        self.copy_visible(raw, offset, pitch)
                    })
            } else {
                None
            };
        unsafe { surface.Unlock2D() }.map_err(decoding_error)?;
        image.ok_or_else(invalid_frame)
    }

    fn pixels_linear(&self, buffer: &IMFMediaBuffer) -> Result<RgbaImage, CommandError> {
        let (mut start, mut length) = (null_mut(), 0);
        unsafe { buffer.Lock(&mut start, None, Some(&mut length)) }.map_err(decoding_error)?;
        let image = if !start.is_null() && length as usize <= isize::MAX as usize {
            let raw = unsafe { slice::from_raw_parts(start, length as usize) };
            let scanline = if self.stride < 0 {
                (self.stride.unsigned_abs() as usize).checked_mul((self.coded.1 - 1) as usize)
            } else {
                Some(0)
            };
            scanline.and_then(|offset| self.copy_visible(raw, offset, self.stride))
        } else {
            None
        };
        unsafe { buffer.Unlock() }.map_err(decoding_error)?;
        image.ok_or_else(invalid_frame)
    }
}

struct DecodedFrame {
    image: RgbaImage,
    timestamp: i64,
    duration: i64,
}

struct Decoder {
    source: RgbSource,
    layout: VideoLayout,
    ended: bool,
}

impl Decoder {
    fn open(path: &Path) -> Result<Self, CommandError> {
        let source = RgbSource::open(path)?;
        let layout = VideoLayout::read(&source.reader)?;
        Ok(Self {
            source,
            layout,
            ended: false,
        })
    }

    fn next(
        &mut self,
        check_active: &impl Fn() -> Result<(), CommandError>,
    ) -> Result<Option<DecodedFrame>, CommandError> {
        while !self.ended {
            check_active()?;
            let (mut flags, mut timestamp, mut sample) = (0, 0, None);
            unsafe {
                self.source.reader.ReadSample(
                    VIDEO_STREAM,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
            }
            .map_err(decoding_error)?;
            check_active()?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(CommandError::io("Windows 读取录屏帧时发生错误。"));
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                let layout = VideoLayout::read(&self.source.reader)?;
                if layout.visible.size != self.layout.visible.size {
                    return Err(invalid_frame());
                }
                self.layout = layout;
            }
            self.ended = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            if let Some(sample) = sample {
                let duration = unsafe { sample.GetSampleDuration() }
                    .ok()
                    .filter(|duration| *duration > 0)
                    .unwrap_or(self.layout.frame_ticks);
                return Ok(Some(DecodedFrame {
                    timestamp,
                    duration,
                    image: self.layout.pixels(&sample)?,
                }));
            }
        }
        Ok(None)
    }
}

fn delay_ms(origin: i64, start: i64, end: i64) -> Result<u32, CommandError> {
    let quantize = |timestamp: i64| {
        timestamp.checked_sub(origin).and_then(|offset| {
            offset
                .checked_add(TICKS_PER_CENTISECOND / 2)
                .map(|rounded| rounded / TICKS_PER_CENTISECOND)
        })
    };
    if start < origin || end < start {
        return Err(invalid_timing());
    }
    let start = quantize(start).ok_or_else(invalid_timing)?;
    let end = quantize(end).ok_or_else(invalid_timing)?;
    let centiseconds = u16::try_from(end - start).map_err(|_| invalid_timing())?;
    Ok(u32::from(centiseconds) * 10)
}

struct CheckedOutput<'a, Destination, Check> {
    destination: &'a mut Destination,
    check_active: &'a Check,
    failure: Option<CommandError>,
    written: u64,
    header: [u8; 6],
    last: Option<u8>,
}

impl<Destination: Write, Check: Fn() -> Result<(), CommandError>>
    CheckedOutput<'_, Destination, Check>
{
    fn guard(&mut self, bytes: usize) -> io::Result<()> {
        if self.failure.is_some() {
            return Err(io::Error::other("GIF output was interrupted"));
        }
        if let Err(error) = (self.check_active)() {
            return Err(self.fail(error));
        }
        if bytes as u64 > MAX_BYTES - self.written {
            return Err(self.fail(CommandError::limit(
                "GIF 超过 256 MiB，请缩短录制时间、缩小选区或改存 MP4。",
            )));
        }
        Ok(())
    }

    fn fail(&mut self, error: CommandError) -> io::Error {
        self.failure = Some(error);
        io::Error::other("GIF output was interrupted")
    }

    fn finish(mut self, conversion: Result<(), CommandError>) -> Result<(), CommandError> {
        if let Some(error) = self.failure.take() {
            return Err(error);
        }
        conversion?;
        if &self.header != b"GIF89a" || self.last != Some(b';') {
            return Err(CommandError::io("生成的 GIF 不完整，未保存文件。"));
        }
        self.flush()
            .map_err(|_| self.failure.unwrap_or_else(write_failed))
    }
}

impl<Destination: Write, Check: Fn() -> Result<(), CommandError>> Write
    for CheckedOutput<'_, Destination, Check>
{
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.guard(bytes.len())?;
        let count = match self.destination.write(bytes) {
            Ok(0) if !bytes.is_empty() => return Err(self.fail(write_failed())),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(_) => return Err(self.fail(write_failed())),
        };
        let header_offset = (self.written as usize).min(self.header.len());
        let header_count = count.min(self.header.len() - header_offset);
        self.header[header_offset..header_offset + header_count]
            .copy_from_slice(&bytes[..header_count]);
        self.last = bytes[..count].last().copied().or(self.last);
        self.written += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.guard(0)?;
        self.destination
            .flush()
            .map_err(|_| self.fail(write_failed()))
    }
}

pub(super) fn convert(
    source: &Path,
    destination: &mut impl Write,
    check_active: impl Fn() -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    check_active()?;
    let mut decoder = Decoder::open(source)?;
    let mut frame = decoder
        .next(&check_active)?
        .ok_or_else(|| CommandError::io("录屏没有可导出的画面。"))?;
    let origin = frame.timestamp;
    let mut output = CheckedOutput {
        destination,
        check_active: &check_active,
        failure: None,
        written: 0,
        header: [0; 6],
        last: None,
    };
    let conversion = (|| {
        let mut gif = GifEncoder::new_with_speed(&mut output, GIF_SPEED);
        gif.set_repeat(Repeat::Infinite)
            .map_err(|_| write_failed())?;
        loop {
            let next = decoder.next(&check_active)?;
            let end = if let Some(next) = &next {
                next.timestamp
            } else {
                frame
                    .timestamp
                    .checked_add(frame.duration)
                    .ok_or_else(invalid_timing)?
            };
            let delay = delay_ms(origin, frame.timestamp, end)?;
            check_active()?;
            if delay > 0 {
                gif.encode_frame(Frame::from_parts(
                    frame.image,
                    0,
                    0,
                    Delay::from_numer_denom_ms(delay, 1),
                ))
                .map_err(|_| write_failed())?;
            }
            let Some(decoded) = next else {
                return Ok(());
            };
            frame = decoded;
        }
    })();
    output.finish(conversion)
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, io::Cursor, time::Duration};

    use image::{AnimationDecoder, Rgba, codecs::gif::GifDecoder};

    use super::*;
    use crate::capture::recording::{
        encoder::{Encoder, FrameSize, available, gif_available},
        files::Clip,
    };

    #[test]
    fn decodes_padded_top_down_and_bottom_up_bgrx() {
        let data = [8, 7, 6, 0, 0, 0, 0, 0, 5, 4, 3, 0, 0, 0, 0, 0];
        let top_down = copy_bgrx(&data, (1, 2), 0, 8).unwrap();
        assert_eq!(top_down.into_raw(), [6, 7, 8, 255, 3, 4, 5, 255]);
        let bottom_up = copy_bgrx(&data, (1, 2), 8, -8).unwrap();
        assert_eq!(bottom_up.into_raw(), [3, 4, 5, 255, 6, 7, 8, 255]);
        assert!(copy_bgrx(&data, (1, 2), 0, -8).is_none());
        assert!(copy_bgrx(&data, (1, 2), 8, -3).is_none());
        assert!(copy_bgrx(&data[..10], (1, 2), 8, -8).is_none());
    }

    #[test]
    fn quantizes_absolute_boundaries_without_accumulating_rounding() {
        let origin = 7_000;
        let delays = (0..30_i64)
            .map(|frame| {
                let at = |index| origin + index * TICKS_PER_SECOND / 30;
                delay_ms(origin, at(frame), at(frame + 1)).unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(delays.iter().sum::<u32>(), 1_000);
        assert_eq!(&delays[..4], &[30, 40, 30, 30]);
        assert!(delay_ms(origin, origin + 1, origin).is_err());
        assert_eq!(gif_size(1_080, 1_920), (405, 720));
        assert_eq!(gif_size(500, 300), (500, 300));
    }

    #[test]
    fn output_refuses_partial_trailers_and_size_overflow() {
        let mut partial = Vec::new();
        let mut output = CheckedOutput {
            destination: &mut partial,
            check_active: &|| Ok(()),
            failure: None,
            written: 0,
            header: [0; 6],
            last: None,
        };
        output.write_all(b"GIF89").unwrap();
        output.write_all(b"a?").unwrap();
        assert_eq!(output.finish(Ok(())).unwrap_err().code, "IO_FAILED");

        let mut output = CheckedOutput {
            destination: &mut partial,
            check_active: &|| Ok(()),
            failure: None,
            written: MAX_BYTES - 1,
            header: [0; 6],
            last: None,
        };
        assert!(output.write_all(b"0;").is_err());
        assert_eq!(output.finish(Ok(())).unwrap_err().code, "LIMIT_EXCEEDED");
        assert_eq!(partial, b"GIF89a?");
    }

    #[test]
    fn converts_synthetic_mp4_to_gif_with_the_same_frames_and_timeline() {
        if !available() || !gif_available() {
            eprintln!("跳过 GIF 兼容性测试：当前系统未提供 H.264 编码或解码组件。");
            return;
        }
        let clip = Clip::create(&std::env::temp_dir()).unwrap();
        let (width, height) = (1_936, 1_089);
        let mut mp4 =
            Encoder::open(clip.path(), FrameSize::fit(width, height).unwrap(), 30).unwrap();
        let colors = [[220, 30, 30], [30, 220, 30], [30, 30, 220], [220, 220, 30]];
        for (offset_ms, color) in [0, 33, 66, 167].into_iter().zip(colors) {
            let frame = RgbaImage::from_fn(width, height, |_, row| {
                if row < height / 2 {
                    Rgba([color[0], color[1], color[2], 255])
                } else {
                    Rgba([25, 190, 190, 255])
                }
            });
            mp4.write(frame, Duration::from_millis(offset_ms), |frame| {
                assert_eq!(frame.dimensions(), (1_920, 1_080));
                for row in frame.rows_mut().skip(1_080 - 24) {
                    for pixel in row {
                        *pixel = Rgba([70, 30, 205, 255]);
                    }
                }
            })
            .unwrap();
        }
        mp4.finish().unwrap();
        clip.verify().unwrap();
        let mut animated = Vec::new();
        convert(clip.path(), &mut animated, || Ok(())).unwrap();
        assert!(animated.starts_with(b"GIF89a") && animated.ends_with(b";"));
        let gif = GifDecoder::new(Cursor::new(animated)).unwrap();
        let frames = gif.into_frames().collect_frames().unwrap();
        assert_eq!(frames.len(), colors.len());
        for (frame, color) in frames.iter().zip(colors) {
            assert_eq!(frame.buffer().dimensions(), (720, 405));
            for (position, expected) in [
                ((40, 40), color),
                ((40, 365), [25, 190, 190]),
                ((40, 401), [70, 30, 205]),
            ] {
                let pixel = frame.buffer().get_pixel(position.0, position.1);
                assert!(
                    pixel.0[..3]
                        .iter()
                        .zip(expected)
                        .all(|(actual, expected)| actual.abs_diff(expected) < 45),
                    "{:?} != {expected:?}",
                    pixel.0
                );
                assert_eq!(pixel.0[3], 255);
            }
        }
        let delays = frames
            .iter()
            .map(|frame| frame.delay().numer_denom_ms())
            .collect::<Vec<_>>();
        assert_eq!(delays, [(30, 1), (40, 1), (100, 1), (30, 1)]);

        let checks = Cell::new(0);
        let mut cancelled = Vec::new();
        let error = convert(clip.path(), &mut cancelled, || {
            checks.set(checks.get() + 1);
            if checks.get() > 9 {
                Err(CommandError::cancelled("录屏已取消。"))
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(error.code, "CANCELLED");
    }
}
