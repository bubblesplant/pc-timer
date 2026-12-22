use std::process;

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetClassNameW, GetShellWindow, GetWindowLongW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    },
};

use super::{DesktopDpi, Display, Rect, selection_valid};

const MAX_SNAP_WINDOWS: usize = 128;

struct WindowScan<'a> {
    displays: &'a [Display],
    process_id: u32,
    shell: HWND,
    bounds: Vec<Rect>,
}

fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let status = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    status >= 0 && cloaked != 0
}

fn desktop_layer(window: HWND) -> bool {
    let mut buffer = [0; 32];
    let count = unsafe { GetClassNameW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    let name = &buffer[..count as usize];
    ["Progman", "WorkerW"]
        .iter()
        .any(|class| name.iter().copied().eq(class.encode_utf16()))
}

fn frame_bounds(window: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    let status = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if status >= 0
        && let Some(bounds) = Rect::from_native(rect)
    {
        return Some(bounds);
    }
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return None;
    }
    Rect::from_native(rect)
}

fn window_bounds(window: HWND, scan: &WindowScan<'_>) -> Option<Rect> {
    if window == scan.shell || unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 } {
        return None;
    }
    let mut process_id = 0;
    if unsafe { GetWindowThreadProcessId(window, &mut process_id) } == 0
        || process_id == scan.process_id
        || desktop_layer(window)
        || is_cloaked(window)
    {
        return None;
    }

    let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32;
    let click_through = WS_EX_LAYERED | WS_EX_TRANSPARENT;
    if style & click_through == click_through {
        return None;
    }

    let rect = frame_bounds(window)?;
    let visible = scan
        .displays
        .iter()
        .filter_map(|display| rect.intersection(display.bounds))
        .reduce(|first, second| {
            let x = first.x.min(second.x);
            let y = first.y.min(second.y);
            Rect {
                x,
                y,
                width: (first.right().max(second.right()) - i64::from(x)) as u32,
                height: (first.bottom().max(second.bottom()) - i64::from(y)) as u32,
            }
        })?;
    selection_valid(visible, scan.displays).ok()?;
    Some(visible)
}

unsafe extern "system" fn scan_window(window: HWND, state: LPARAM) -> i32 {
    let scan = unsafe { &mut *(state as *mut WindowScan<'_>) };
    if scan.bounds.len() < MAX_SNAP_WINDOWS
        && let Some(bounds) = window_bounds(window, scan)
        && !scan.bounds.contains(&bounds)
    {
        scan.bounds.push(bounds);
    }
    1
}

pub(in crate::capture) fn snap_windows(displays: &[Display]) -> Vec<Rect> {
    let Ok(_dpi) = DesktopDpi::enter() else {
        return Vec::new();
    };
    let mut scan = WindowScan {
        displays,
        process_id: process::id(),
        shell: unsafe { GetShellWindow() },
        bounds: Vec::new(),
    };
    // Preserve the enumeration order so the first match is the frontmost window.
    let enumerated = unsafe { EnumWindows(Some(scan_window), (&raw mut scan) as LPARAM) };
    if enumerated != 0 {
        scan.bounds
    } else {
        Vec::new()
    }
}
