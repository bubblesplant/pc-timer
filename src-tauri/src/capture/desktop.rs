mod cursor;
#[cfg(test)]
mod overlay_tests;
mod snap;

pub(super) use snap::snap_windows;

use std::{
    collections::HashSet,
    ffi::c_void,
    ptr::{null, null_mut},
    slice,
};

use image::{RgbaImage, imageops};
use serde::{Deserialize, Serialize};
use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT},
    Graphics::{
        Dwm::DwmFlush,
        Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
            CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors,
            GdiFlush, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFOEXW,
            RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, ReleaseDC, SRCCOPY,
            SelectObject,
        },
    },
    System::Threading::{
        AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    },
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
            MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, SetActiveWindow, VK_ESCAPE, keybd_event},
        WindowsAndMessaging::{
            BringWindowToTop, FindWindowW, GW_HWNDPREV, GetClassNameW, GetClientRect, GetCursorPos,
            GetForegroundWindow, GetWindow, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST,
            IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY, SW_HIDE, SW_SHOWNA, SWP_HIDEWINDOW,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
            SetForegroundWindow, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
            WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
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
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: u32,
    pub(super) height: u32,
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

    pub(super) fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    pub(super) fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    pub(super) fn intersection(self, other: Self) -> Option<Self> {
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

    pub(super) fn enclosing(self, other: Self) -> Result<Self, CommandError> {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let width = self.right().max(other.right()) - i64::from(x);
        let height = self.bottom().max(other.bottom()) - i64::from(y);
        if width > i64::from(i32::MAX) || height > i64::from(i32::MAX) {
            return Err(CommandError::limit(
                "选区和显示器的组合超出编辑窗口尺寸限制。",
            ));
        }
        Ok(Self {
            x,
            y,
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
}

pub(super) struct Frame(RgbaImage);

impl Frame {
    pub(super) fn as_rgba(&self) -> &RgbaImage {
        &self.0
    }

    fn into_rgba(self) -> RgbaImage {
        self.0
    }

    pub(super) fn bmp_bytes(&self) -> Vec<u8> {
        let width = self.0.width();
        let height = self.0.height();
        let row_bytes = (width as usize * 3 + 3) & !3;
        let image_bytes = row_bytes * height as usize;
        let file_bytes = 54 + image_bytes;
        let mut out = vec![0u8; file_bytes];
        out[0..2].copy_from_slice(b"BM");
        out[2..6].copy_from_slice(&(file_bytes as u32).to_le_bytes());
        out[10..14].copy_from_slice(&54u32.to_le_bytes());
        out[14..18].copy_from_slice(&40u32.to_le_bytes());
        out[18..22].copy_from_slice(&(width as i32).to_le_bytes());
        out[22..26].copy_from_slice(&(height as i32).to_le_bytes());
        out[26..28].copy_from_slice(&1u16.to_le_bytes());
        out[28..30].copy_from_slice(&24u16.to_le_bytes());
        out[34..38].copy_from_slice(&(image_bytes as u32).to_le_bytes());
        out[38..42].copy_from_slice(&2835i32.to_le_bytes());
        out[42..46].copy_from_slice(&2835i32.to_le_bytes());
        let pixels = self.0.as_raw();
        let stride = width as usize * 4;
        for (row, source) in pixels.chunks_exact(stride).rev().enumerate() {
            let target = &mut out[54 + row * row_bytes..54 + row * row_bytes + width as usize * 3];
            for (pixel, bytes) in source.chunks_exact(4).zip(target.chunks_exact_mut(3)) {
                bytes[0] = pixel[2];
                bytes[1] = pixel[1];
                bytes[2] = pixel[0];
            }
        }
        out
    }
}

impl From<RgbaImage> for Frame {
    fn from(image: RgbaImage) -> Self {
        Self(image)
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

pub(crate) struct DesktopDpi(DPI_AWARENESS_CONTEXT);

impl DesktopDpi {
    pub(crate) fn enter() -> Result<Self, CommandError> {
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

fn screen_image(
    screen: &ScreenDc,
    rect: Rect,
    cursor: Option<&cursor::FrameCursor>,
) -> Result<Frame, CommandError> {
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
    let copy_screen = || unsafe {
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
        ) != 0
            && GdiFlush() != 0
    };
    if !copy_screen() {
        return Err(failed());
    }
    if cursor.is_some_and(|cursor| !cursor.draw(memory.0, rect)) && !copy_screen() {
        return Err(failed());
    }
    let raw = unsafe { slice::from_raw_parts(bits.cast::<u8>(), rect.area() as usize * 4) };
    let mut rgba = raw.to_vec();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    RgbaImage::from_raw(rect.width, rect.height, rgba)
        .map(Frame)
        .ok_or_else(failed)
}

fn with_screen<T>(
    read: impl FnOnce(&ScreenDc) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    let _dpi = DesktopDpi::enter()?;
    if unsafe { DwmFlush() } < 0 {
        return Err(CommandError::io("Windows 未能同步桌面画面，截图已取消。"));
    }
    let dc = unsafe { GetDC(null_mut()) };
    if dc.is_null() {
        return Err(CommandError::unavailable("当前 Windows 桌面不可截图。"));
    }
    read(&ScreenDc(dc))
}

pub(super) fn freeze(monitors: &[Display]) -> Result<Vec<Frame>, CommandError> {
    with_screen(|screen| {
        monitors
            .iter()
            .map(|monitor| screen_image(screen, monitor.bounds, None))
            .collect()
    })
}

pub(super) fn sample_region(
    selection: Rect,
    monitors: &[Display],
    show_cursor: bool,
) -> Result<RgbaImage, CommandError> {
    with_screen(|screen| {
        let cursor = if show_cursor {
            cursor::FrameCursor::capture(selection)
        } else {
            None
        };
        let regions = monitors
            .iter()
            .filter_map(|monitor| selection.intersection(monitor.bounds));
        let mut result = None;
        for overlap in regions {
            if overlap == selection {
                return screen_image(screen, selection, cursor.as_ref()).map(Frame::into_rgba);
            }
            let tile = screen_image(screen, overlap, cursor.as_ref())?.into_rgba();
            imageops::replace(
                result.get_or_insert_with(|| RgbaImage::new(selection.width, selection.height)),
                &tile,
                i64::from(overlap.x) - i64::from(selection.x),
                i64::from(overlap.y) - i64::from(selection.y),
            );
        }
        result.ok_or_else(|| CommandError::unavailable("选区已离开当前桌面。"))
    })
}

pub(super) fn crop(selection: Rect, monitors: &[Display], frames: &[Frame]) -> RgbaImage {
    let mut result = RgbaImage::new(selection.width, selection.height);
    for (monitor, frame) in monitors.iter().zip(frames) {
        let Some(overlap) = selection.intersection(monitor.bounds) else {
            continue;
        };
        let tile = imageops::crop_imm(
            frame.as_rgba(),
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

pub(super) fn exclude_control(handle: HWND, excluded: bool) -> Result<(), CommandError> {
    let affinity = if excluded {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    if unsafe { SetWindowDisplayAffinity(handle, affinity) } == 0 {
        return Err(CommandError::unavailable(if excluded {
            "Windows 无法将控制条排除出画面，请缩小选区，为控制条留出空间。"
        } else {
            "Windows 未能恢复截图窗口的显示属性。"
        }));
    }
    Ok(())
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

pub(super) fn hide_overlay(window: &WebviewWindow) -> Result<(), CommandError> {
    let _ = window.hide();
    let handle = window
        .hwnd()
        .map_err(|_| CommandError::io("无法访问截图选区窗口。"))?
        .0;
    set_visibility(handle, false)?;
    let _ = exclude_control(handle, false);
    Ok(())
}

pub(super) fn position_overlay(window: &WebviewWindow, bounds: Rect) -> Result<(), CommandError> {
    let _dpi = DesktopDpi::enter()?;
    let failed = || CommandError::io("无法定位截图选区窗口。");
    let handle = window.hwnd().map_err(|_| failed())?.0;
    for _attempt in 0..2 {
        if unsafe {
            SetWindowPos(
                handle,
                HWND_TOPMOST,
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                SWP_NOACTIVATE,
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

pub(super) fn position_selection(window: &WebviewWindow, bounds: Rect) -> Result<(), CommandError> {
    position_overlay(window, bounds)?;
    let failed = || CommandError::io("无法同步截图选区窗口的画面尺寸。");
    let webview = window.as_ref();
    let size = PhysicalSize::new(bounds.width, bounds.height);
    webview
        .set_bounds(tauri::Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: size.into(),
        })
        .map_err(|_| failed())?;
    if webview.size().map_err(|_| failed())? != size {
        return Err(failed());
    }
    Ok(())
}

pub(super) fn raise_overlay(window: &WebviewWindow) -> Result<(), CommandError> {
    let failed = || CommandError::io("无法将截图编辑窗口置于选区上方。");
    let handle = window.hwnd().map_err(|_| failed())?.0;
    if unsafe {
        SetWindowPos(
            handle,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    } == 0
    {
        return Err(failed());
    }
    Ok(())
}

fn is_shell_host_executable(exe: &str) -> bool {
    matches!(
        exe.to_lowercase().as_str(),
        "explorer.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "shellexperiencehost.exe"
            | "shellhost.exe"
            | "textinputhost.exe"
            | "inputapp.exe"
            | "widgets.exe"
    )
}

fn class_name(window: HWND) -> String {
    let mut buffer = [0u16; 128];
    let length = unsafe { GetClassNameW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

fn process_image_name(process_id: u32) -> String {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id);
        if handle.is_null() {
            return String::new();
        }
        let mut buffer = [0u16; 512];
        let mut length = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(handle);
        if read == 0 {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buffer[..length as usize]);
        path.rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_lowercase()
    }
}

fn is_shell_flyout(window: HWND) -> bool {
    if window.is_null() || class_name(window) != "Windows.UI.Core.CoreWindow" {
        return false;
    }
    let mut process_id = 0;
    if unsafe { GetWindowThreadProcessId(window, &mut process_id) } == 0 {
        return false;
    }
    is_shell_host_executable(&process_image_name(process_id))
}

/// Closes an open Windows shell flyout (Start, Search, Quick Settings, taskbar overflow) that
/// keeps the taskbar in a higher Z-band above ordinary topmost windows. Returns true only when
/// the foreground window was such a flyout and Esc was sent to dismiss it.
pub(super) fn dismiss_shell_flyout() -> bool {
    let foreground = unsafe { GetForegroundWindow() };
    if !is_shell_flyout(foreground) || unsafe { GetForegroundWindow() } != foreground {
        return false;
    }
    unsafe {
        keybd_event(VK_ESCAPE as u8, 0, 0, 0);
        keybd_event(VK_ESCAPE as u8, 0, KEYEVENTF_KEYUP, 0);
    }
    true
}

/// Activates the overlay without tao's `SendInput(Alt)` fallback, which leaks stray Alt key
/// events into the foreground app and triggers menu mnemonics when `Alt+...` hotkeys are used.
fn activate_overlay(handle: HWND) {
    if unsafe { GetForegroundWindow() } == handle {
        return;
    }
    unsafe {
        if SetForegroundWindow(handle) != 0 && GetForegroundWindow() == handle {
            return;
        }
        let foreground = GetForegroundWindow();
        let current_thread = GetCurrentThreadId();
        let foreground_thread = if foreground.is_null() {
            0
        } else {
            let mut process_id = 0;
            GetWindowThreadProcessId(foreground, &mut process_id)
        };
        let attached = foreground_thread != 0
            && foreground_thread != current_thread
            && AttachThreadInput(current_thread, foreground_thread, 1) != 0;
        BringWindowToTop(handle);
        SetForegroundWindow(handle);
        SetActiveWindow(handle);
        if attached {
            AttachThreadInput(current_thread, foreground_thread, 0);
        }
    }
}

fn is_above(overlay: HWND, reference: HWND) -> bool {
    let mut current = reference;
    for _ in 0..1024 {
        current = unsafe { GetWindow(current, GW_HWNDPREV) };
        if current.is_null() {
            return false;
        }
        if current == overlay {
            return true;
        }
    }
    false
}

pub(super) fn any_overlay_below_taskbar(windows: &[WebviewWindow]) -> bool {
    let taskbars: Vec<HWND> = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"]
        .into_iter()
        .filter_map(|name| {
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            let handle = unsafe { FindWindowW(wide.as_ptr(), null()) };
            (!handle.is_null() && unsafe { IsWindowVisible(handle) != 0 }).then_some(handle)
        })
        .collect();
    if taskbars.is_empty() {
        return false;
    }
    windows.iter().any(|window| {
        window.hwnd().ok().is_some_and(|hwnd| {
            let handle = hwnd.0;
            let visible = unsafe { IsWindowVisible(handle) != 0 };
            visible && taskbars.iter().any(|&taskbar| !is_above(handle, taskbar))
        })
    })
}

pub(super) fn present_overlay(window: &WebviewWindow, focus: bool) -> Result<(), CommandError> {
    let failed = || CommandError::io("无法显示截图选区窗口。");
    if focus {
        dismiss_shell_flyout();
    }
    let handle = window.hwnd().map_err(|_| failed())?.0;
    if focus {
        window.show().map_err(|_| failed())?;
    } else if unsafe { IsWindowVisible(handle) } == 0 {
        set_visibility(handle, true)?;
    }
    if unsafe { IsWindowVisible(handle) } == 0 {
        set_visibility(handle, true)?;
    }
    let webview = window.as_ref();
    webview.show().map_err(|_| failed())?;
    if focus {
        activate_overlay(handle);
        if unsafe { GetForegroundWindow() } == handle {
            let _ = webview.set_focus();
        }
    }
    raise_overlay(window)?;
    invalidate_overlay(handle);
    Ok(())
}

pub(super) fn repaint_selection(window: &WebviewWindow) {
    if let Ok(handle) = window.hwnd()
        && unsafe { IsWindowVisible(handle.0) } != 0
    {
        unsafe {
            RedrawWindow(
                handle.0,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            )
        };
    }
}

pub(super) fn present_control(handle: HWND) -> Result<(), CommandError> {
    set_visibility(handle, true)?;
    invalidate_overlay(handle);
    Ok(())
}

fn invalidate_overlay(handle: HWND) {
    unsafe { RedrawWindow(handle, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN) };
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
            Frame::from(RgbaImage::from_pixel(2, 2, Rgba([200, 10, 20, 255]))),
            Frame::from(RgbaImage::from_pixel(2, 2, Rgba([10, 20, 200, 255]))),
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
    fn encodes_a_top_down_rgba_frame_as_bottom_up_24_bit_bmp() {
        let image =
            RgbaImage::from_fn(3, 2, |x, y| Rgba([(x * 10) as u8, (y * 20) as u8, 30, 255]));
        let bmp = Frame::from(image).bmp_bytes();
        let row_bytes = 12;
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(
            u32::from_le_bytes(bmp[2..6].try_into().unwrap()),
            bmp.len() as u32
        );
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 54);
        assert_eq!(u32::from_le_bytes(bmp[14..18].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(bmp[18..22].try_into().unwrap()), 3);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(bmp[26..28].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 24);
        assert_eq!(u32::from_le_bytes(bmp[30..34].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(bmp[34..38].try_into().unwrap()), 24);
        assert_eq!(bmp.len(), 54 + row_bytes * 2);

        let bottom_left = 54;
        assert_eq!(&bmp[bottom_left..bottom_left + 3], &[30, 20, 0]);
        let top_left = 54 + row_bytes;
        assert_eq!(&bmp[top_left..top_left + 3], &[30, 0, 0]);
        let top_right = top_left + 6;
        assert_eq!(&bmp[top_right..top_right + 3], &[30, 0, 20]);
        assert_eq!(&bmp[top_right + 3..top_left + row_bytes], &[0, 0, 0]);
    }

    #[test]
    fn only_windows_shell_hosts_are_treated_as_dismissible_flyout_owners() {
        for name in [
            "SearchHost.exe",
            "explorer.exe",
            "SHELLHOST.EXE",
            "ShellExperienceHost.exe",
        ] {
            assert!(
                is_shell_host_executable(name),
                "{name} should be a shell host"
            );
        }
        for name in [
            "SystemSettings.exe",
            "ApplicationFrameHost.exe",
            "pc-timer.exe",
            "chrome.exe",
        ] {
            assert!(
                !is_shell_host_executable(name),
                "{name} must not be dismissed"
            );
        }
    }
}
