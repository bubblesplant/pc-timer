use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::slice::{from_raw_parts, from_raw_parts_mut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use image::RgbaImage;
use tauri::WebviewWindow;
use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, FW_NORMAL, GdiFlush, HDC, HGDIOBJ, OUT_DEFAULT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetSaveFileNameW, OFN_DONTADDTORECENT, OFN_ENABLESIZING, OFN_EXPLORER,
    OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
use windows_sys::core::w;

use super::CommandError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct WindowId(usize);

impl WindowId {
    pub(super) fn handle(self) -> Result<HWND, CommandError> {
        let handle = self.0 as HWND;
        if unsafe { IsWindow(handle) } == 0 {
            return Err(CommandError::cancelled("操作窗口已关闭。"));
        }
        Ok(handle)
    }
}

pub(super) fn owner_window(window: &WebviewWindow) -> Result<WindowId, CommandError> {
    let hwnd = window
        .hwnd()
        .map_err(|_| CommandError::unavailable("找不到此操作的原生窗口。"))?;
    Ok(WindowId(hwnd.0 as usize))
}

pub(super) struct Clipboard;

impl Clipboard {
    pub(super) fn open(window: WindowId) -> Result<Self, CommandError> {
        for attempt in 0..6 {
            if unsafe { OpenClipboard(window.handle()?) } != 0 {
                return Ok(Self);
            }
            thread::sleep(Duration::from_millis(12 * (attempt + 1)));
        }
        Err(CommandError::busy("剪贴板正在使用，请稍后重试。"))
    }

    fn clear(&self) -> Result<(), CommandError> {
        if unsafe { EmptyClipboard() } == 0 {
            return Err(CommandError::io("无法更新 Windows 剪贴板。"));
        }
        Ok(())
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

struct ClipboardMemory(HGLOBAL);

impl ClipboardMemory {
    fn fill(size: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, CommandError> {
        let memory = Self(unsafe { GlobalAlloc(GMEM_MOVEABLE, size) });
        if memory.0.is_null() {
            return Err(CommandError::limit("无法为剪贴板分配图像或文字内存。"));
        }
        let data = unsafe { GlobalLock(memory.0) }.cast::<u8>();
        if data.is_null() {
            return Err(CommandError::io("无法准备剪贴板数据。"));
        }
        unsafe { data.write_bytes(0, size) };
        fill(unsafe { from_raw_parts_mut(data, size) });
        unsafe { GlobalUnlock(memory.0) };
        Ok(memory)
    }

    fn publish(mut self, format: u32) -> Result<(), CommandError> {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return Err(CommandError::io("Windows 未接受剪贴板数据。"));
        }
        self.0 = null_mut();
        Ok(())
    }
}

impl Drop for ClipboardMemory {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { GlobalFree(self.0) };
        }
    }
}

pub(super) fn copy_text(window: WindowId, text: &str) -> Result<(), CommandError> {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let memory = ClipboardMemory::fill(units.len() * size_of::<u16>(), |destination| {
        for (chunk, unit) in destination.chunks_exact_mut(2).zip(units) {
            chunk.copy_from_slice(&unit.to_le_bytes());
        }
    })?;
    let clipboard = Clipboard::open(window)?;
    clipboard.clear()?;
    memory.publish(u32::from(CF_UNICODETEXT))
}

fn clipboard_bitmap(image: &RgbaImage) -> Result<ClipboardMemory, CommandError> {
    let header_size = size_of::<BITMAPINFOHEADER>();
    let row_bytes = image.width() as usize * 3;
    let stride = row_bytes.next_multiple_of(4);
    let pixel_bytes = stride * image.height() as usize;
    ClipboardMemory::fill(header_size + pixel_bytes, |destination| {
        let header = BITMAPINFOHEADER {
            biSize: header_size as u32,
            biWidth: image.width() as i32,
            biHeight: image.height() as i32,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB,
            biSizeImage: pixel_bytes as u32,
            ..BITMAPINFOHEADER::default()
        };
        let (dib_header, pixels) = destination.split_at_mut(header_size);
        unsafe {
            dib_header
                .as_mut_ptr()
                .cast::<BITMAPINFOHEADER>()
                .write_unaligned(header)
        };
        let bottom_up_rows = image.as_raw().rchunks_exact(image.width() as usize * 4);
        for (target_row, source_row) in pixels.chunks_exact_mut(stride).zip(bottom_up_rows) {
            for (target, pixel) in target_row[..row_bytes]
                .chunks_exact_mut(3)
                .zip(source_row.chunks_exact(4))
            {
                target.copy_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
        }
    })
}

pub(super) fn copy_image(
    window: WindowId,
    image: &RgbaImage,
    png: &[u8],
    before_commit: impl FnOnce() -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    let dib = clipboard_bitmap(image)?;
    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let png_bytes = (png_format != 0)
        .then(|| ClipboardMemory::fill(png.len(), |destination| destination.copy_from_slice(png)))
        .and_then(Result::ok);
    let clipboard = Clipboard::open(window)?;
    before_commit()?;
    clipboard.clear()?;
    let png_written = png_bytes.is_some_and(|memory| memory.publish(png_format).is_ok());
    let bitmap_result = dib.publish(u32::from(CF_DIB));
    if png_written { Ok(()) } else { bitmap_result }
}

pub(super) fn choose_png_path(window: WindowId) -> Result<PathBuf, CommandError> {
    choose_picture_path(window, "截图", false)
}

pub(super) fn choose_picture_path(
    window: WindowId,
    name: &str,
    jpeg: bool,
) -> Result<PathBuf, CommandError> {
    let (extension, filter, title) = if jpeg {
        ("jpg", "JPEG 图片\0*.jpg;*.jpeg\0\0", w!("保存 JPEG 图片"))
    } else {
        ("png", "PNG 图片\0*.png\0\0", w!("保存 PNG 图片"))
    };
    let mut filename = vec![0; 32_768];
    let default_name = format!("{name}.{extension}");
    for (slot, unit) in filename.iter_mut().zip(default_name.encode_utf16()) {
        *slot = unit;
    }
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let default_extension: Vec<u16> = extension.encode_utf16().chain([0]).collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window.handle()?,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrTitle: title,
        lpstrDefExt: default_extension.as_ptr(),
        Flags: OFN_OVERWRITEPROMPT
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_EXPLORER
            | OFN_ENABLESIZING
            | OFN_DONTADDTORECENT,
        ..OPENFILENAMEW::default()
    };
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Err(CommandError::cancelled("已取消保存。"))
        } else {
            Err(CommandError::io("无法打开或完成 Windows 保存窗口。"))
        };
    }
    let end = filename.iter().position(|unit| *unit == 0).unwrap_or(0);
    let path = PathBuf::from(OsString::from_wide(&filename[..end]));
    if !path.is_absolute()
        || !path.extension().is_some_and(|suffix| {
            suffix.eq_ignore_ascii_case(extension) || (jpeg && suffix.eq_ignore_ascii_case("jpeg"))
        })
    {
        return Err(CommandError::invalid(format!(
            "请选择以 .{extension} 结尾的保存文件。"
        )));
    }
    Ok(path)
}

static SAVE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct PendingFile {
    path: PathBuf,
    committed: bool,
}

impl PendingFile {
    fn create(parent: &Path) -> Result<(Self, File), CommandError> {
        for _ in 0..10 {
            let sequence = SAVE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".pc-timer-{}-{sequence}.tmp", std::process::id()));
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => {
                    return Ok((
                        Self {
                            path,
                            committed: false,
                        },
                        file,
                    ));
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(CommandError::io("无法在选定目录创建临时图片。")),
            }
        }
        Err(CommandError::io("无法为选定目录分配临时文件。"))
    }
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(super) fn save_png(
    path: &Path,
    png: &[u8],
    before_commit: impl FnOnce() -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    save_verified_file(path, png, before_commit)
}

pub(super) fn save_verified_file(
    path: &Path,
    bytes: &[u8],
    before_commit: impl FnOnce() -> Result<(), CommandError>,
) -> Result<(), CommandError> {
    let parent = path
        .parent()
        .ok_or_else(|| CommandError::invalid("保存目录无效。"))?;
    let (mut pending, mut file) = PendingFile::create(parent)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        file.seek(SeekFrom::Start(0))?;
        let mut buffer = [0; 32_768];
        for chunk in bytes.chunks(buffer.len()) {
            let actual = &mut buffer[..chunk.len()];
            file.read_exact(actual)?;
            if actual != chunk {
                return Ok(false);
            }
        }
        Ok(file.read(&mut buffer[..1])? == 0)
    })();
    drop(file);
    if !matches!(result, Ok::<bool, std::io::Error>(true)) {
        return Err(CommandError::io("写入或校验临时文件失败。"));
    }
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>()
    };
    let temporary = wide(&pending.path);
    let destination = wide(path);
    before_commit()?;
    if unsafe {
        MoveFileExW(
            temporary.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(CommandError::io("无法提交文件，请检查目标是否被占用。"));
    }
    pending.committed = true;
    Ok(())
}

struct DrawingContext(HDC);

impl Drop for DrawingContext {
    fn drop(&mut self) {
        unsafe { DeleteDC(self.0) };
    }
}

struct DrawingObject(HGDIOBJ);

impl Drop for DrawingObject {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0) };
        }
    }
}

pub(super) fn text_mask(
    text: &str,
    size: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, CommandError> {
    let context = DrawingContext(unsafe { CreateCompatibleDC(null_mut()) });
    if context.0.is_null() {
        return Err(CommandError::io("无法建立 Windows 文字绘图环境。"));
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut pixel_data = null_mut();
    let bitmap = DrawingObject(unsafe {
        CreateDIBSection(
            context.0,
            &info,
            DIB_RGB_COLORS,
            &mut pixel_data,
            null_mut(),
            0,
        )
    });
    let font = DrawingObject(unsafe {
        CreateFontW(
            -(size as i32),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            OUT_DEFAULT_PRECIS.into(),
            CLIP_DEFAULT_PRECIS.into(),
            ANTIALIASED_QUALITY.into(),
            DEFAULT_PITCH.into(),
            w!("Microsoft YaHei UI"),
        )
    });
    if bitmap.0.is_null() || pixel_data.is_null() || font.0.is_null() {
        return Err(CommandError::io("无法分配文字标注位图或字体。"));
    }
    let pixel_data = pixel_data.cast::<u8>();
    let buffer_len = width as usize * height as usize * 4;
    unsafe { pixel_data.write_bytes(0, buffer_len) };
    let previous_bitmap = unsafe { SelectObject(context.0, bitmap.0) };
    let previous_font = unsafe { SelectObject(context.0, font.0) };
    let usable = |object: HGDIOBJ| object != null_mut() && object != usize::MAX as HGDIOBJ;
    let result = if usable(previous_bitmap) && usable(previous_font) {
        unsafe {
            SetBkMode(context.0, TRANSPARENT as i32);
            SetTextColor(context.0, 0x00ff_ffff);
        }
        let lines_drawn = text.split('\n').enumerate().all(|(index, line)| {
            let row = index as u32 * size * 2;
            let units: Vec<u16> = line.trim_end_matches('\r').encode_utf16().collect();
            if units.is_empty() || row >= height {
                return true;
            }
            (unsafe { TextOutW(context.0, 0, row as i32, units.as_ptr(), units.len() as i32) }) != 0
        });
        let flushed = unsafe { GdiFlush() } != 0;
        if lines_drawn && flushed {
            let pixels = unsafe { from_raw_parts(pixel_data, buffer_len) };
            Ok(pixels
                .chunks_exact(4)
                .map(|pixel| pixel[0].max(pixel[1]).max(pixel[2]))
                .collect())
        } else {
            Err(CommandError::io("Windows 未能绘制文字标注。"))
        }
    } else {
        Err(CommandError::io("无法为文字标注选择位图或字体。"))
    };
    unsafe {
        if usable(previous_font) {
            SelectObject(context.0, previous_font);
        }
        if usable(previous_bitmap) {
            SelectObject(context.0, previous_bitmap);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_draws_mixed_text_into_a_png_compatible_coverage_mask() {
        let mask = text_mask("时区 TIME", 24, 120, 48).unwrap();
        assert_eq!(mask.len(), 120 * 48);
        assert!(mask.iter().any(|&coverage| coverage == 255));
        assert!(mask.iter().any(|&coverage| coverage == 0));
        assert!(mask[120 * 40..].iter().all(|&coverage| coverage == 0));
    }
}
