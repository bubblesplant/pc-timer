use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::os::windows::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::slice::from_raw_parts;

use image::codecs::{bmp::BmpDecoder, jpeg::JpegDecoder, png::PngDecoder, webp::WebPDecoder};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, Limits, RgbaImage};
use windows_sys::Win32::Graphics::Gdi::BI_BITFIELDS;
use windows_sys::Win32::System::DataExchange::{GetClipboardData, RegisterClipboardFormatW};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_DIB, CF_DIBV5};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, FNERR_BUFFERTOOSMALL, GetOpenFileNameW, OFN_ALLOWMULTISELECT,
    OFN_DONTADDTORECENT, OFN_ENABLESIZING, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::core::w;

use super::windows_io::{Clipboard, WindowId};
use super::{CommandError, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE};

const MAX_INPUT_BYTES: usize = 160 * 1024 * 1024;

pub(super) fn choose_picture_paths(window: WindowId) -> Result<Vec<PathBuf>, CommandError> {
    let mut filename = vec![0; 65_536];
    let filter: Vec<u16> = "图片文件\0*.png;*.jpg;*.jpeg;*.webp\0\0"
        .encode_utf16()
        .collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window.handle()?,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrTitle: w!("选择图片"),
        Flags: OFN_ALLOWMULTISELECT
            | OFN_DONTADDTORECENT
            | OFN_ENABLESIZING
            | OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_HIDEREADONLY
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST,
        ..OPENFILENAMEW::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
        return Ok(selected_paths(&filename));
    }
    match unsafe { CommDlgExtendedError() } {
        0 => Ok(Vec::new()),
        FNERR_BUFFERTOOSMALL => Err(CommandError::limit("一次选择的图片路径过长，请分批选择。")),
        _ => Err(CommandError::io("无法打开或完成 Windows 图片选择窗口。")),
    }
}

fn selected_paths(filename: &[u16]) -> Vec<PathBuf> {
    let mut fields = filename
        .split(|unit| *unit == 0)
        .take_while(|field| !field.is_empty())
        .map(|field| PathBuf::from(OsString::from_wide(field)))
        .peekable();
    let Some(path) = fields.next() else {
        return Vec::new();
    };
    if fields.peek().is_none() {
        vec![path]
    } else {
        fields.map(|field| path.join(field)).collect()
    }
}

pub(super) fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || "图片".to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

pub(super) fn decode_picture(path: &Path) -> Result<RgbaImage, CommandError> {
    decode_picture_if_present(path)?.ok_or_else(|| CommandError::io("无法读取图片文件。"))
}

pub(super) fn decode_picture_if_present(path: &Path) -> Result<Option<RgbaImage>, CommandError> {
    if !path.is_absolute()
        || matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::DeviceNS(_)))
    {
        return Err(CommandError::invalid("请选择有效的图片文件路径。"));
    }
    let failed = || CommandError::io("无法读取图片文件。");
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(failed()),
    };
    if !metadata.is_file() {
        return Err(CommandError::invalid("请选择图片文件。"));
    }
    if metadata.len() > MAX_INPUT_BYTES as u64 {
        return Err(input_too_large());
    }
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(failed()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed())?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(input_too_large());
    }
    match image::guess_format(&bytes) {
        Ok(ImageFormat::Png) => decode_png(&bytes),
        Ok(ImageFormat::Jpeg) => {
            decode(JpegDecoder::new(Cursor::new(bytes)).map_err(decode_error)?)
        }
        Ok(ImageFormat::WebP) => {
            let decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(decode_error)?;
            if decoder.has_animation() {
                return Err(CommandError::invalid("暂不支持导入动态 WebP 图片。"));
            }
            decode(decoder)
        }
        _ => Err(CommandError::invalid("请选择 PNG、JPEG 或静态 WebP 图片。")),
    }
    .map(Some)
}

fn input_too_large() -> CommandError {
    CommandError::limit("图片文件或剪贴板数据超过大小上限。")
}

fn decode_error(error: ImageError) -> CommandError {
    match error {
        ImageError::Limits(_) => CommandError::limit("图片尺寸超过工具箱上限。"),
        _ => CommandError::invalid("无法解码图片，文件可能已损坏或使用了不支持的格式。"),
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(2 * MAX_INPUT_BYTES as u64);
    limits
}

fn decode(mut decoder: impl ImageDecoder) -> Result<RgbaImage, CommandError> {
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err(CommandError::invalid("图片尺寸必须大于零。"));
    }
    if width > MAX_IMAGE_SIDE
        || height > MAX_IMAGE_SIDE
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err(CommandError::limit("图片尺寸超过工具箱上限。"));
    }
    decoder.set_limits(limits()).map_err(decode_error)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(decode_error)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

fn decode_png(bytes: &[u8]) -> Result<RgbaImage, CommandError> {
    decode(PngDecoder::with_limits(Cursor::new(bytes), limits()).map_err(decode_error)?)
}

fn decode_dib(bytes: &[u8]) -> Result<RgbaImage, CommandError> {
    let header = |offset: usize| {
        bytes
            .get(offset..offset + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let size = header(0);
    if let Some(size @ (108 | 124)) = size
        && header(16) == Some(BI_BITFIELDS)
    {
        // V4/V5 store the channel masks inside the DIB header. Pass the BMP decoder
        // an explicit pixel offset so it does not skip an additional set of masks.
        let offset = 14 + size;
        let mut bmp = Vec::with_capacity(bytes.len() + 14);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&((bytes.len() + 14) as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&offset.to_le_bytes());
        bmp.extend_from_slice(bytes);
        return decode(BmpDecoder::new(Cursor::new(bmp)).map_err(decode_error)?);
    }
    decode(BmpDecoder::new_without_file_header(Cursor::new(bytes)).map_err(decode_error)?)
}

fn read_clipboard_bytes(window: WindowId, format: u32) -> Result<Option<Vec<u8>>, CommandError> {
    let _clipboard = Clipboard::open(window)?;
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return Ok(None);
    }
    let size = unsafe { GlobalSize(handle) };
    if size == 0 {
        return Err(CommandError::io("无法读取剪贴板图片数据。"));
    }
    if size > MAX_INPUT_BYTES {
        return Err(input_too_large());
    }
    let data = unsafe { GlobalLock(handle) }.cast::<u8>();
    if data.is_null() {
        return Err(CommandError::io("无法读取剪贴板图片数据。"));
    }
    let bytes = unsafe { from_raw_parts(data, size) }.to_vec();
    unsafe { GlobalUnlock(handle) };
    Ok(Some(bytes))
}

pub(super) fn clipboard_image(window: WindowId) -> Result<RgbaImage, CommandError> {
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let mut error = None;
    for format in [png, u32::from(CF_DIBV5), u32::from(CF_DIB)] {
        if format == 0 {
            continue;
        }
        let decoded = match read_clipboard_bytes(window, format) {
            Ok(Some(bytes)) if format == png => decode_png(&bytes),
            Ok(Some(bytes)) => decode_dib(&bytes),
            Ok(None) => continue,
            Err(failed) if failed.code == "BUSY" || failed.code == "CANCELLED" => {
                return Err(failed);
            }
            Err(failed) => Err(failed),
        };
        match decoded {
            Ok(image) => return Ok(image),
            Err(failed) => {
                error.get_or_insert(failed);
            }
        }
    }
    Err(error.unwrap_or_else(|| CommandError::invalid("剪贴板中没有可导入的图片。")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_and_multiple_windows_picker_paths() {
        let paths = |value: &str| selected_paths(&value.encode_utf16().collect::<Vec<_>>());
        assert_eq!(
            paths("C:\\图片\\一.png\0\0"),
            [PathBuf::from("C:\\图片\\一.png")]
        );
        assert_eq!(
            paths("C:\\图片\0一.png\0二.webp\0\0"),
            [
                PathBuf::from("C:\\图片\\一.png"),
                PathBuf::from("C:\\图片\\二.webp")
            ]
        );
    }

    #[test]
    fn decodes_dib_v5_alpha_with_embedded_masks() {
        let mut dib = vec![0; 124];
        for (offset, value) in [
            (0, 124u32),
            (4, 1),
            (8, (-1i32) as u32),
            (16, BI_BITFIELDS),
            (20, 4),
            (40, 0x00ff_0000),
            (44, 0x0000_ff00),
            (48, 0x0000_00ff),
            (52, 0xff00_0000),
        ] {
            dib[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&[3, 2, 1, 160]);
        let image = decode_dib(&dib).unwrap();
        assert_eq!(image.dimensions(), (1, 1));
        assert_eq!(image.get_pixel(0, 0).0, [1, 2, 3, 160]);
    }
}
