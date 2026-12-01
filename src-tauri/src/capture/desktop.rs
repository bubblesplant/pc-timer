use std::{
    collections::HashSet,
    ffi::c_void,
    ptr::{null, null_mut},
    slice,
};

use image::{RgbaImage, imageops};
use serde::{Deserialize, Serialize};
use tauri::WebviewWindow;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::{
        Dwm::DwmFlush,
        Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
            CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors,
            GdiFlush, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFOEXW,
            ReleaseDC, SRCCOPY, SelectObject,
        },
    },
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
            MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            GetClientRect, GetCursorPos, GetWindowRect, HWND_TOPMOST, IsIconic, IsWindowVisible,
            MONITORINFOF_PRIMARY, SW_HIDE, SW_SHOWNA, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
        },
    },
};

use crate::{
    image_tools::{MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE},
    toolbox_error::CommandError,
};

const MAX_MONITORS: usize = 8;
pub(super) const MAX_DESKTOP_PIXELS: u64 = 64_000_000;
pub(super) const MAX_PREVIEW_EDGE: u32 = 2560;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl Rect {
    fn from_native(bounds: RECT) -> Option<Self> {
        let width = u32::try_from(i64::from(bounds.right) - i64::from(bounds.left)).ok()?;
        let height = u32::try_from(i64::from(bounds.bottom) - i64::from(bounds.top)).ok()?;
        (width != 0 && height != 0).then_some(Self {
            x: bounds.left,
            y: bounds.top,
            width,
            height,
        })
    }

    fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    fn intersection(self, other: Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let width = self.right().min(other.right()) - i64::from(left);
        let height = self.bottom().min(other.bottom()) - i64::from(top);
        if width <= 0 || height <= 0 {
            return None;
        }
        Some(Self {
            x: left,
            y: top,
            width: width as u32,
            height: height as u32,
        })
    }

    fn contains(self, point: POINT) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && i64::from(point.x) < self.right()
            && i64::from(point.y) < self.bottom()
    }

    pub(super) fn scaled(self, max_edge: u32) -> (u32, u32) {
        let ratio = f64::from(max_edge) / f64::from(self.width.max(self.height));
        if ratio >= 1.0 {
            (self.width, self.height)
        } else {
            let scale = |dimension| (f64::from(dimension) * ratio).round().max(1.0) as u32;
            (scale(self.width), scale(self.height))
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Display {
    device: [u16; 32],
    pub(super) bounds: Rect,
    pub(super) work_area: Rect,
    pub(super) dpi: u32,
    primary: bool,
}

struct DesktopDpi(DPI_AWARENESS_CONTEXT);

impl DesktopDpi {
    fn enter() -> Result<Self, CommandError> {
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if previous.is_null() {
            Err(CommandError::unavailable("Windows 未能提供逐屏物理坐标。"))
        } else {
            Ok(Self(previous))
        }
    }
}

impl Drop for DesktopDpi {
    fn drop(&mut self) {
        unsafe { SetThreadDpiAwarenessContext(self.0) };
    }
}

unsafe extern "system" fn add_monitor(
    monitor: HMONITOR,
    _dc: HDC,
    _bounds: *mut RECT,
    parameter: LPARAM,
) -> i32 {
    let monitors = unsafe { &mut *(parameter as *mut Vec<Display>) };
    let mut native = MONITORINFOEXW::default();
    native.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut native.monitorInfo) } == 0 {
        return 0;
    }
    let Some(bounds) = Rect::from_native(native.monitorInfo.rcMonitor) else {
        return 0;
    };
    let Some(work_area) = Rect::from_native(native.monitorInfo.rcWork) else {
        return 0;
    };
    let mut scale_x = 0;
    let mut scale_y = 0;
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut scale_x, &mut scale_y) } < 0
        || scale_x == 0
    {
        return 0;
    }
    monitors.push(Display {
        device: native.szDevice,
        bounds,
        work_area,
        dpi: scale_x,
        primary: native.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    });
    1
}

pub(super) fn displays() -> Result<Vec<Display>, CommandError> {
    let _dpi = DesktopDpi::enter()?;
    let mut monitors = Vec::<Display>::new();
    let enumerated = unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(add_monitor),
            (&mut monitors as *mut Vec<Display>) as LPARAM,
        )
    };
    if enumerated == 0 || monitors.is_empty() {
        return Err(CommandError::unavailable(
            "当前 Windows 桌面没有可用的显示器。",
        ));
    }
    monitors.sort_unstable_by_key(|monitor| (!monitor.primary, monitor.device));
    let mut distinct = HashSet::new();
    monitors.retain(|monitor| distinct.insert(monitor.bounds));
    if monitors.len() > MAX_MONITORS
        || monitors.iter().any(|monitor| {
            monitor.bounds.width > MAX_IMAGE_SIDE || monitor.bounds.height > MAX_IMAGE_SIDE
        })
        || monitors
            .iter()
            .map(|monitor| monitor.bounds.area())
            .sum::<u64>()
            > MAX_DESKTOP_PIXELS
    {
        return Err(CommandError::limit(
            "当前显示器组合超过截图的屏幕尺寸或内存限制。",
        ));
    }
    Ok(monitors)
}

pub(super) fn focused_display(monitors: &[Display]) -> usize {
    let mut cursor = POINT::default();
    if unsafe { GetCursorPos(&mut cursor) } != 0
        && let Some(index) = monitors
            .iter()
            .position(|monitor| monitor.bounds.contains(cursor))
    {
        return index;
    }
    monitors
        .iter()
        .position(|monitor| monitor.primary)
        .unwrap_or(0)
}

pub(super) fn selection_valid(rect: Rect, monitors: &[Display]) -> Result<(), CommandError> {
    if rect.width == 0 || rect.height == 0 {
        return Err(CommandError::invalid("请框选至少一个像素。"));
    }
    if rect.width > MAX_IMAGE_SIDE || rect.height > MAX_IMAGE_SIDE || rect.area() > MAX_IMAGE_PIXELS
    {
        return Err(CommandError::limit("选区超过图片尺寸限制，请缩小后重试。"));
    }
    let left = monitors.iter().map(|monitor| monitor.bounds.x).min();
    let top = monitors.iter().map(|monitor| monitor.bounds.y).min();
    let right = monitors.iter().map(|monitor| monitor.bounds.right()).max();
    let bottom = monitors.iter().map(|monitor| monitor.bounds.bottom()).max();
    if left.is_none_or(|left| rect.x < left)
        || top.is_none_or(|top| rect.y < top)
        || right.is_none_or(|right| rect.right() > right)
        || bottom.is_none_or(|bottom| rect.bottom() > bottom)
        || !monitors
            .iter()
            .any(|monitor| rect.intersection(monitor.bounds).is_some())
    {
        return Err(CommandError::invalid("选区不在当前虚拟桌面内。"));
    }
    Ok(())
}

struct ScreenDc(HDC);

impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(null_mut(), self.0) };
    }
}

struct MemoryDc(HDC);

impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe { DeleteDC(self.0) };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

struct SelectedBitmap<'a>(&'a MemoryDc, HGDIOBJ);

impl Drop for SelectedBitmap<'_> {
    fn drop(&mut self) {
        unsafe { SelectObject(self.0.0, self.1) };
    }
}

fn screen_image(screen: &ScreenDc, rect: Rect) -> Result<RgbaImage, CommandError> {
    let failed = || CommandError::io("无法冻结当前桌面的画面。请返回普通桌面后重试。");
    let width = rect.width as i32;
    let height = rect.height as i32;
    let memory = unsafe { CreateCompatibleDC(screen.0) };
    if memory.is_null() {
        return Err(failed());
    }
    let memory = MemoryDc(memory);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = null_mut();
    let bitmap =
        unsafe { CreateDIBSection(screen.0, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
    if bitmap.is_null() {
        return Err(failed());
    }
    let bitmap = Bitmap(bitmap);
    if bits.is_null() {
        return Err(failed());
    }
    let previous = unsafe { SelectObject(memory.0, bitmap.0) };
    if previous.is_null() || previous as isize == -1 {
        return Err(failed());
    }
    let _selected = SelectedBitmap(&memory, previous);
    if unsafe {
        BitBlt(
            memory.0,
            0,
            0,
            width,
            height,
            screen.0,
            rect.x,
            rect.y,
            SRCCOPY | CAPTUREBLT,
        )
    } == 0
        || unsafe { GdiFlush() } == 0
    {
        return Err(failed());
    }
    let raw = unsafe { slice::from_raw_parts(bits.cast::<u8>(), rect.area() as usize * 4) };
    let mut rgba = raw.to_vec();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    RgbaImage::from_raw(rect.width, rect.height, rgba).ok_or_else(failed)
}

pub(super) fn freeze(monitors: &[Display]) -> Result<Vec<RgbaImage>, CommandError> {
    let _dpi = DesktopDpi::enter()?;
    if unsafe { DwmFlush() } < 0 {
        return Err(CommandError::io("Windows 未能同步桌面画面，截图已取消。"));
    }
    let dc = unsafe { GetDC(null_mut()) };
    if dc.is_null() {
        return Err(CommandError::unavailable("当前 Windows 桌面不可截图。"));
    }
    let screen = ScreenDc(dc);
    monitors
        .iter()
        .map(|monitor| screen_image(&screen, monitor.bounds))
        .collect()
}

pub(super) fn crop(selection: Rect, monitors: &[Display], frames: &[RgbaImage]) -> RgbaImage {
    let mut result = RgbaImage::new(selection.width, selection.height);
    for (monitor, frame) in monitors.iter().zip(frames) {
        let Some(overlap) = selection.intersection(monitor.bounds) else {
            continue;
        };
        let tile = imageops::crop_imm(
            frame,
            (overlap.x - monitor.bounds.x) as u32,
            (overlap.y - monitor.bounds.y) as u32,
            overlap.width,
            overlap.height,
        );
        imageops::replace(
            &mut result,
            &*tile,
            i64::from(overlap.x) - i64::from(selection.x),
            i64::from(overlap.y) - i64::from(selection.y),
        );
    }
    result
}

pub(super) fn needs_hide(handle: HWND) -> bool {
    unsafe { IsWindowVisible(handle) != 0 && IsIconic(handle) == 0 }
}

pub(super) fn set_visibility(handle: HWND, visible: bool) -> Result<(), CommandError> {
    let visibility = if visible {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    unsafe {
        SetWindowPos(
            handle,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | visibility,
        );
        if (IsWindowVisible(handle) != 0) != visible {
            ShowWindow(handle, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }
    if (unsafe { IsWindowVisible(handle) } != 0) != visible {
        return Err(CommandError::io("无法切换工具箱窗口的可见性。"));
    }
    Ok(())
}

pub(super) fn position_overlay(
    window: &WebviewWindow,
    bounds: Rect,
    visible: bool,
) -> Result<(), CommandError> {
    let _dpi = DesktopDpi::enter()?;
    let failed = || CommandError::io("无法定位截图选区窗口。");
    let handle = window.hwnd().map_err(|_| failed())?.0;
    let visibility = if visible {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    for _attempt in 0..2 {
        if unsafe {
            SetWindowPos(
                handle,
                HWND_TOPMOST,
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                SWP_NOACTIVATE | visibility,
            )
        } == 0
        {
            break;
        }
        let mut outer = RECT::default();
        let mut client = RECT::default();
        if unsafe {
            GetWindowRect(handle, &mut outer) != 0 && GetClientRect(handle, &mut client) != 0
        } && Rect::from_native(outer) == Some(bounds)
            && Rect::from_native(client)
                .is_some_and(|rect| rect.width == bounds.width && rect.height == bounds.height)
        {
            return Ok(());
        }
    }
    Err(failed())
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    fn display(x: i32, y: i32) -> Display {
        let bounds = Rect {
            x,
            y,
            width: 2,
            height: 2,
        };
        Display {
            device: [0; 32],
            bounds,
            work_area: bounds,
            dpi: 96,
            primary: false,
        }
    }

    #[test]
    fn crops_across_negative_coordinates_and_keeps_gaps_transparent() {
        let monitors = [display(-2, -1), display(1, 0)];
        let frames = [
            RgbaImage::from_pixel(2, 2, Rgba([200, 10, 20, 255])),
            RgbaImage::from_pixel(2, 2, Rgba([10, 20, 200, 255])),
        ];
        let selection = Rect {
            x: -2,
            y: 0,
            width: 4,
            height: 1,
        };
        selection_valid(selection, &monitors).unwrap();
        let output = crop(selection, &monitors, &frames);
        assert_eq!(output.dimensions(), (4, 1));
        assert_eq!(*output.get_pixel(0, 0), Rgba([200, 10, 20, 255]));
        assert_eq!(*output.get_pixel(2, 0), Rgba([0, 0, 0, 0]));
        assert_eq!(*output.get_pixel(3, 0), Rgba([10, 20, 200, 255]));
        assert!(
            selection_valid(
                Rect {
                    x: 0,
                    width: 1,
                    ..selection
                },
                &monitors
            )
            .is_err()
        );
    }

    #[test]
    fn computes_the_advertised_preview_size_without_enlarging() {
        let screen = Rect {
            x: 0,
            y: 0,
            width: 3840,
            height: 2160,
        };
        assert_eq!(screen.scaled(MAX_PREVIEW_EDGE), (2560, 1440));
        assert_eq!(display(0, 0).bounds.scaled(MAX_PREVIEW_EDGE), (2, 2));
    }
}
