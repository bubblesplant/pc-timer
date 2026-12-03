use std::{
    ptr::{null, null_mut},
    sync::{
        OnceLock,
        atomic::{AtomicIsize, Ordering},
    },
};

use tauri::AppHandle;
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, NTSTATUS, RECT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, CombineRgn, CreateRectRgn, CreateSolidBrush, DeleteObject, EndPaint, FillRect,
        FrameRect, HRGN, PAINTSTRUCT, RGN_DIFF, RGN_ERROR, SetWindowRgn, UpdateWindow,
    },
    System::{
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        SystemInformation::OSVERSIONINFOW,
        Threading::GetCurrentThreadId,
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GCW_ATOM, GWLP_USERDATA, GetClassLongW,
        GetClientRect, GetWindowDisplayAffinity, GetWindowLongPtrW, HTTRANSPARENT, HWND_TOPMOST,
        LWA_ALPHA, MA_NOACTIVATE, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW,
        SetWindowPos, WDA_EXCLUDEFROMCAPTURE, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCHITTEST,
        WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_EX_TRANSPARENT, WS_POPUP,
    },
};

use super::{CommandError, Rect, desktop::DesktopDpi};

const EDGE_PX: i32 = 3;
const DARK_EDGE: u32 = 0x0034_2137;
const BRIGHT_EDGE: u32 = 0x00fa_9ce5;
const RECORDING_DARK_EDGE: u32 = 0x0028_186d;
const RECORDING_BRIGHT_EDGE: u32 = 0x0076_8cff;
const RECORDING_MARKER_BIT: isize = 1;
const CAPTURE_EXCLUSION_MIN_BUILD: u32 = 19_041;
static FRAME_CLASS: OnceLock<u16> = OnceLock::new();
static NEXT_MARKER: AtomicIsize = AtomicIsize::new(2);

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub(super) outer: Rect,
    inner: RECT,
}

impl Geometry {
    pub(super) fn around(selection: Rect) -> Self {
        Self::with_insets(selection, [0; 4])
    }

    fn with_insets(selection: Rect, [left_in, top_in, right_in, bottom_in]: [i32; 4]) -> Self {
        let left = selection.x.saturating_sub(EDGE_PX - left_in);
        let top = selection.y.saturating_sub(EDGE_PX - top_in);
        let right = (selection.right() + i64::from(EDGE_PX - right_in)).min(i64::from(i32::MAX));
        let bottom = (selection.bottom() + i64::from(EDGE_PX - bottom_in)).min(i64::from(i32::MAX));
        Self {
            outer: Rect {
                x: left,
                y: top,
                width: (right - i64::from(left)) as u32,
                height: (bottom - i64::from(top)) as u32,
            },
            inner: RECT {
                left: selection.x - left + left_in,
                top: selection.y - top + top_in,
                right: (selection.right() - i64::from(left)) as i32 - right_in,
                bottom: (selection.bottom() - i64::from(top)) as i32 - bottom_in,
            },
        }
    }

    fn at_recording_edge(selection: Rect, display: Rect) -> Option<Self> {
        if display.intersection(selection) != Some(selection) {
            return None;
        }
        let insets = [
            i64::from(selection.x) - i64::from(display.x),
            i64::from(selection.y) - i64::from(display.y),
            display.right() - selection.right(),
            display.bottom() - selection.bottom(),
        ]
        .map(|gap| if gap < i64::from(EDGE_PX) { EDGE_PX } else { 0 });
        let [left, top, right, bottom] = insets;
        if insets == [0; 4]
            || i64::from(selection.width) <= i64::from(left + right)
            || i64::from(selection.height) <= i64::from(top + bottom)
        {
            return None;
        }
        Some(Self::with_insets(selection, insets))
    }

    fn visible_on(self, display: Rect) -> bool {
        self.outer.intersection(display).is_some_and(|visible| {
            let left = i64::from(self.outer.x);
            let top = i64::from(self.outer.y);
            i64::from(visible.x) < left + i64::from(self.inner.left)
                || i64::from(visible.y) < top + i64::from(self.inner.top)
                || visible.right() > left + i64::from(self.inner.right)
                || visible.bottom() > top + i64::from(self.inner.bottom)
        })
    }
}

fn unavailable() -> CommandError {
    CommandError::io("无法显示采集选区边框。")
}

pub(super) fn supports_capture_exclusion() -> bool {
    type QueryVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> NTSTATUS;
    let module = unsafe { GetModuleHandleW(windows::core::w!("ntdll.dll").as_ptr()) };
    if module.is_null() {
        return false;
    }
    let Some(address) = (unsafe { GetProcAddress(module, c"RtlGetVersion".as_ptr().cast()) })
    else {
        return false;
    };
    let query: QueryVersion = unsafe { std::mem::transmute(address) };
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..OSVERSIONINFOW::default()
    };
    (unsafe { query(&mut version) }) >= 0
        && (version.dwMajorVersion, version.dwBuildNumber) >= (10, CAPTURE_EXCLUSION_MIN_BUILD)
}

fn has_capture_exclusion(handle: HWND) -> bool {
    let mut affinity = 0;
    unsafe {
        GetWindowDisplayAffinity(handle, &mut affinity) != 0 && affinity == WDA_EXCLUDEFROMCAPTURE
    }
}

fn exclude_from_capture(handle: HWND) -> bool {
    (unsafe { SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE) }) != 0
        && has_capture_exclusion(handle)
}

extern "system" fn frame_window(handle: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(handle);
            0
        }
        _ => unsafe { DefWindowProcW(handle, message, wp, lp) },
    }
}

fn paint(handle: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let mut bounds = RECT::default();
    let dc = unsafe { BeginPaint(handle, &mut paint) };
    if dc.is_null() {
        return;
    }
    unsafe {
        if GetClientRect(handle, &mut bounds) != 0 {
            let (dark_edge, bright_edge) =
                if GetWindowLongPtrW(handle, GWLP_USERDATA) & RECORDING_MARKER_BIT != 0 {
                    (RECORDING_DARK_EDGE, RECORDING_BRIGHT_EDGE)
                } else {
                    (DARK_EDGE, BRIGHT_EDGE)
                };
            let dark = CreateSolidBrush(dark_edge);
            if !dark.is_null() {
                FillRect(dc, &bounds, dark);
                DeleteObject(dark);
            }
            let bright = CreateSolidBrush(bright_edge);
            if !bright.is_null() {
                bounds.left += 1;
                bounds.top += 1;
                bounds.right -= 1;
                bounds.bottom -= 1;
                FrameRect(dc, &bounds, bright);
                DeleteObject(bright);
            }
        }
        EndPaint(handle, &paint);
    }
}

fn register_class() -> Result<(HINSTANCE, u16), CommandError> {
    let instance = unsafe { GetModuleHandleW(null()) };
    if instance.is_null() {
        return Err(unavailable());
    }
    if let Some(atom) = FRAME_CLASS.get() {
        return Ok((instance, *atom));
    }
    let class = WNDCLASSW {
        hInstance: instance,
        lpfnWndProc: Some(frame_window),
        lpszClassName: windows::core::w!("BubblesPcCaptureSelectionFrame").as_ptr(),
        ..WNDCLASSW::default()
    };
    let atom = unsafe { RegisterClassW(&class) };
    if atom == 0 {
        return Err(unavailable());
    }
    let _ = FRAME_CLASS.set(atom);
    Ok((instance, atom))
}

struct Region(HRGN);

impl Region {
    fn new(left: i32, top: i32, right: i32, bottom: i32) -> Result<Self, CommandError> {
        let handle = unsafe { CreateRectRgn(left, top, right, bottom) };
        if handle.is_null() {
            return Err(unavailable());
        }
        Ok(Self(handle))
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

pub(super) struct SelectionFrame {
    app: AppHandle,
    handle: isize,
    marker: isize,
    atom: u16,
    thread: u32,
}

enum Style {
    Longshot,
    Recording,
}

impl SelectionFrame {
    pub(super) fn show(
        app: &AppHandle,
        owner: HWND,
        selection: Rect,
    ) -> Result<Self, CommandError> {
        Self::show_geometry(
            app,
            owner,
            Geometry::around(selection),
            Style::Longshot,
            false,
        )
    }

    pub(super) fn show_recording(
        app: &AppHandle,
        owner: HWND,
        selection: Rect,
        selection_display: Rect,
        displays: impl IntoIterator<Item = Rect>,
    ) -> Result<Self, CommandError> {
        if let Some(geometry) = Geometry::at_recording_edge(selection, selection_display)
            && supports_capture_exclusion()
            && let Ok(frame) = Self::show_geometry(app, owner, geometry, Style::Recording, true)
        {
            return Ok(frame);
        }
        let geometry = Geometry::around(selection);
        if !displays
            .into_iter()
            .any(|bounds| geometry.visible_on(bounds))
        {
            return Err(CommandError::unavailable(
                "Windows 无法将全屏录屏边框排除出画面，请将选区向内缩几像素后重试。",
            ));
        }
        Self::show_geometry(app, owner, geometry, Style::Recording, false)
    }

    fn show_geometry(
        app: &AppHandle,
        owner: HWND,
        geometry: Geometry,
        style: Style,
        exclude: bool,
    ) -> Result<Self, CommandError> {
        let _dpi = DesktopDpi::enter()?;
        let (instance, atom) = register_class()?;
        let marker = NEXT_MARKER
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(2)
            })
            .map_err(|_| unavailable())?
            | if matches!(style, Style::Recording) {
                RECORDING_MARKER_BIT
            } else {
                0
            };
        let Geometry { outer, inner } = geometry;
        let width = outer.width as i32;
        let height = outer.height as i32;
        let handle = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                atom as usize as *const u16,
                null(),
                WS_POPUP,
                outer.x,
                outer.y,
                width,
                height,
                owner,
                null_mut(),
                instance,
                null(),
            )
        };
        if handle.is_null() {
            return Err(unavailable());
        }
        unsafe {
            SetWindowLongPtrW(handle, GWLP_USERDATA, marker);
            if GetWindowLongPtrW(handle, GWLP_USERDATA) != marker {
                DestroyWindow(handle);
                return Err(unavailable());
            }
        }
        let frame = Self {
            app: app.clone(),
            handle: handle as isize,
            marker,
            atom,
            thread: unsafe { GetCurrentThreadId() },
        };
        let region = Region::new(0, 0, width, height)?;
        let cutout = Region::new(inner.left, inner.top, inner.right, inner.bottom)?;
        if unsafe { CombineRgn(region.0, region.0, cutout.0, RGN_DIFF) } == RGN_ERROR
            || unsafe { SetWindowRgn(handle, region.0, 0) } == 0
        {
            return Err(unavailable());
        }
        std::mem::forget(region);
        if unsafe { SetLayeredWindowAttributes(handle, 0, 255, LWA_ALPHA) } == 0
            || (exclude && !exclude_from_capture(handle))
            || unsafe {
                SetWindowPos(
                    handle,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            } == 0
        {
            return Err(unavailable());
        }
        unsafe { UpdateWindow(handle) };
        Ok(frame)
    }
}

impl Drop for SelectionFrame {
    fn drop(&mut self) {
        let (handle, marker, atom) = (self.handle, self.marker, self.atom);
        let close = move || unsafe {
            let handle = handle as HWND;
            if GetClassLongW(handle, GCW_ATOM) == u32::from(atom)
                && GetWindowLongPtrW(handle, GWLP_USERDATA) == marker
            {
                DestroyWindow(handle);
            }
        };
        if unsafe { GetCurrentThreadId() } == self.thread {
            close();
        } else {
            let _ = self.app.run_on_main_thread(close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn frame_keeps_the_entire_selection_in_the_hole_in_physical_pixels() {
        let selection = Rect {
            x: -1920,
            y: -100,
            width: 1700,
            height: 900,
        };
        let frame = Geometry::around(selection);
        assert_eq!(frame.outer.x, selection.x - EDGE_PX);
        assert_eq!(frame.outer.y, selection.y - EDGE_PX);
        assert_eq!(frame.outer.width, selection.width + 2 * EDGE_PX as u32);
        assert_eq!(frame.outer.height, selection.height + 2 * EDGE_PX as u32);
        assert_eq!(frame.inner.left + frame.outer.x, selection.x);
        assert_eq!(frame.inner.top + frame.outer.y, selection.y);
        assert_eq!(
            i64::from(frame.inner.right + frame.outer.x),
            selection.right()
        );
        assert_eq!(
            i64::from(frame.inner.bottom + frame.outer.y),
            selection.bottom()
        );
    }

    #[test]
    fn recording_region_with_margin_uses_the_regular_outline() {
        let display = rect(0, 0, 1920, 1080);
        let selection = rect(3, 40, 500, 250);
        assert!(Geometry::at_recording_edge(selection, display).is_none());
        assert!(Geometry::around(selection).visible_on(display));
    }

    #[test]
    fn recording_only_insets_the_edges_that_touch_the_display() {
        let display = rect(0, 0, 1920, 1080);
        let selection = rect(120, 0, 500, 250);
        let frame = Geometry::at_recording_edge(selection, display).unwrap();
        assert_eq!(frame.outer, rect(117, 0, 506, 253));
        assert_eq!(frame.inner.left, 3);
        assert_eq!(frame.inner.top, 3);
        assert_eq!(frame.inner.right, 503);
        assert_eq!(frame.inner.bottom, 250);
        assert!(Geometry::around(selection).visible_on(display));
    }

    #[test]
    fn recording_uses_a_full_thickness_border_even_with_a_single_pixel_margin() {
        let display = rect(0, 0, 1920, 1080);
        let selection = rect(1, 1, 1918, 1078);
        let frame = Geometry::at_recording_edge(selection, display).unwrap();
        assert_eq!(frame.outer, selection);
        assert_eq!(frame.inner.left, EDGE_PX);
        assert_eq!(frame.inner.top, EDGE_PX);
        assert_eq!(frame.inner.right, selection.width as i32 - EDGE_PX);
        assert_eq!(frame.inner.bottom, selection.height as i32 - EDGE_PX);
        assert!(frame.visible_on(display));
        assert!(Geometry::around(selection).visible_on(display));
    }

    #[test]
    fn fullscreen_recording_requires_an_inset_without_an_adjacent_display() {
        let display = rect(0, 0, 1920, 1080);
        let frame = Geometry::at_recording_edge(display, display).unwrap();
        assert_eq!(frame.outer, display);
        assert!(frame.visible_on(display));
        let fallback = Geometry::around(display);
        assert!(!fallback.visible_on(display));
        assert!(fallback.visible_on(rect(-1920, 0, 1920, 1080)));
        assert!(!fallback.visible_on(rect(-1924, 0, 1920, 1080)));
    }

    #[test]
    fn recording_edges_remain_in_physical_coordinates_on_a_negative_display() {
        let display = rect(-1920, -160, 1920, 1080);
        let selection = rect(-1920, -140, 1919, 500);
        let frame = Geometry::at_recording_edge(selection, display).unwrap();
        assert_eq!(frame.outer, rect(-1920, -143, 1919, 506));
        assert_eq!(frame.inner.left + frame.outer.x, -1917);
        assert_eq!(frame.inner.top + frame.outer.y, -140);
        assert_eq!(frame.inner.right + frame.outer.x, -4);
        assert_eq!(frame.inner.bottom + frame.outer.y, 360);
        let envelope = Geometry::around(selection).outer;
        assert_eq!(envelope.intersection(frame.outer), Some(frame.outer));
    }
}
