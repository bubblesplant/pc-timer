use std::{cell::RefCell, rc::Rc};

use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow, window::Monitor};
use tokio::sync::oneshot;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    System::SystemServices::MK_LBUTTON,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON,
            VK_RBUTTON,
        },
        Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, GetWindowRect, SM_SWAPBUTTON, SWP_NOACTIVATE,
            SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_CANCELMODE,
            WM_CAPTURECHANGED, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_EXITSIZEMOVE, WM_KEYDOWN,
            WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_SETTINGCHANGE,
        },
    },
};

use super::CommandError;

const SHADOW_INSET_DIP: f64 = 18.0;
const VISIBLE_EDGE_DIP: f64 = 48.0;
const SUBCLASS_ID: usize = 1;

#[cfg(test)]
mod drag_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bounds {
    pub(super) position: PhysicalPosition<i32>,
    pub(super) size: PhysicalSize<u32>,
}

impl Bounds {
    fn for_monitor(monitor: &Monitor) -> Self {
        Self {
            position: monitor.work_area().position,
            size: monitor.work_area().size,
        }
    }

    pub(super) fn for_window(window: &WebviewWindow) -> Result<Self, CommandError> {
        let rect = window_rect(window_handle(window)?)?;
        Ok(Self {
            position: PhysicalPosition::new(rect.left, rect.top),
            size: PhysicalSize::new(
                (rect.right - rect.left).max(1) as u32,
                (rect.bottom - rect.top).max(1) as u32,
            ),
        })
    }

    pub(super) fn center(self) -> PhysicalPosition<i32> {
        PhysicalPosition::new(
            self.position.x + self.size.width as i32 / 2,
            self.position.y + self.size.height as i32 / 2,
        )
    }

    fn centered(self, size: PhysicalSize<u32>) -> Self {
        self.anchored(size, self.center())
    }

    fn anchored(self, size: PhysicalSize<u32>, anchor: PhysicalPosition<i32>) -> Self {
        let anchor_position = |anchor: i32, origin: i32, old: u32, new: u32| {
            let ratio = (f64::from(anchor - origin) / f64::from(old.max(1))).clamp(0.0, 1.0);
            anchor - (f64::from(new) * ratio).round() as i32
        };
        Self {
            size,
            position: PhysicalPosition::new(
                anchor_position(anchor.x, self.position.x, self.size.width, size.width),
                anchor_position(anchor.y, self.position.y, self.size.height, size.height),
            ),
        }
    }

    fn keep_visible(self, area: Self, visible_px: u32) -> Self {
        let clamp = |origin: i32, size: u32, start: i32, available: u32| {
            let visible = visible_px.min(size).min(available) as i32;
            origin.clamp(
                start + visible - size as i32,
                start + available as i32 - visible,
            )
        };
        Self {
            position: PhysicalPosition::new(
                clamp(
                    self.position.x,
                    self.size.width,
                    area.position.x,
                    area.size.width,
                ),
                clamp(
                    self.position.y,
                    self.size.height,
                    area.position.y,
                    area.size.height,
                ),
            ),
            ..self
        }
    }
}

pub(super) fn cursor_position() -> Option<PhysicalPosition<i32>> {
    let mut point = POINT::default();
    (unsafe { GetCursorPos(&mut point) } != 0).then_some(PhysicalPosition::new(point.x, point.y))
}

pub(super) fn monitor_for(
    window: &WebviewWindow,
    preferred: Option<PhysicalPosition<i32>>,
) -> Option<Monitor> {
    preferred
        .and_then(|point| {
            window
                .monitor_from_point(f64::from(point.x), f64::from(point.y))
                .ok()
                .flatten()
        })
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten())
}

fn scale_factor(window: &WebviewWindow, monitor: Option<&Monitor>) -> f64 {
    monitor.map_or_else(
        || window.scale_factor().unwrap_or(1.0),
        Monitor::scale_factor,
    )
}

fn shadow_px(dpi: f64) -> u32 {
    2 * (SHADOW_INSET_DIP * dpi).round() as u32
}

fn visible_edge(dpi: f64) -> u32 {
    ((SHADOW_INSET_DIP + VISIBLE_EDGE_DIP) * dpi).round() as u32
}

fn fit_in_area(image: PhysicalSize<u32>, area: PhysicalSize<u32>, dpi: f64) -> f64 {
    let available = |edge: u32| f64::from(edge.saturating_sub(shadow_px(dpi)).max(1));
    (available(area.width) / f64::from(image.width))
        .min(available(area.height) / f64::from(image.height))
}

pub(super) fn fit_scale(image: PhysicalSize<u32>, monitor: Option<&Monitor>) -> f64 {
    monitor.map_or(1.0, |monitor| {
        fit_in_area(image, monitor.work_area().size, monitor.scale_factor())
    })
}

fn window_size(image: PhysicalSize<u32>, scale: f64, dpi: f64) -> PhysicalSize<u32> {
    let edge = |pixels| (f64::from(pixels) * scale).round().max(1.0) as u32 + shadow_px(dpi);
    PhysicalSize::new(edge(image.width), edge(image.height))
}

pub(super) fn initial_bounds(
    owner: &WebviewWindow,
    monitor: Option<&Monitor>,
    image: PhysicalSize<u32>,
    scale: f64,
    existing_pins: usize,
) -> Result<Bounds, CommandError> {
    let dpi = scale_factor(owner, monitor);
    let size = window_size(image, scale, dpi);
    let area = match monitor {
        Some(monitor) => Bounds::for_monitor(monitor),
        None => Bounds::for_window(owner)?,
    };
    let mut bounds = area.centered(size);
    let offset = ((existing_pins % 5) as f64 * 18.0 * dpi).round() as i32;
    bounds.position.x += offset;
    bounds.position.y += offset;
    Ok(bounds.keep_visible(area, u32::MAX))
}

pub(super) fn resize_pin(
    window: &WebviewWindow,
    image: PhysicalSize<u32>,
    scale: f64,
    cursor_anchor: bool,
) -> Result<(), CommandError> {
    let old = Bounds::for_window(window)?;
    let monitor = monitor_for(window, None);
    let dpi = scale_factor(window, monitor.as_ref());
    let size = window_size(image, scale, dpi);
    let anchor = if cursor_anchor {
        cursor_position()
    } else {
        None
    };
    // Preserve the point under the mouse when scrolling, and preserve the window center otherwise.
    let mut bounds = if size == old.size {
        old
    } else {
        old.anchored(size, anchor.unwrap_or_else(|| old.center()))
    };
    if let Some(monitor) = monitor.as_ref() {
        bounds = bounds.keep_visible(Bounds::for_monitor(monitor), visible_edge(dpi));
    }
    if bounds != old {
        set_bounds(window, bounds)?;
    }
    Ok(())
}

const CONTROL_WIDTH_DIP: u32 = 164;
const CONTROL_HEIGHT_DIP: u32 = 37;

fn controls_size(dpi: f64) -> PhysicalSize<u32> {
    PhysicalSize::new(
        (f64::from(CONTROL_WIDTH_DIP) * dpi).round() as u32,
        (f64::from(CONTROL_HEIGHT_DIP) * dpi).round() as u32,
    )
}

pub(super) fn place_controls(
    pin: &WebviewWindow,
    controls: &WebviewWindow,
) -> Result<(), CommandError> {
    let pin_bounds = Bounds::for_window(pin)?;
    let monitor = monitor_for(pin, None);
    let dpi = scale_factor(pin, monitor.as_ref());
    let size = controls_size(dpi);
    let gap = (8.0 * dpi).round() as i32;
    let mut bounds = Bounds {
        position: PhysicalPosition::new(
            pin_bounds.center().x - size.width as i32 / 2,
            pin_bounds.position.y + pin_bounds.size.height as i32 + gap,
        ),
        size,
    };
    if let Some(monitor) = monitor.as_ref() {
        let area = Bounds::for_monitor(monitor);
        if bounds.position.y + size.height as i32 > area.position.y + area.size.height as i32 {
            bounds.position.y = pin_bounds.position.y - size.height as i32 - gap;
        }
        bounds = bounds.keep_visible(area, u32::MAX);
    }
    set_bounds(controls, bounds)
}

pub(super) fn keep_controls_visible(window: &WebviewWindow) -> Result<(), CommandError> {
    let old = Bounds::for_window(window)?;
    let Some(monitor) = monitor_for(window, None) else {
        return Ok(());
    };
    let size = controls_size(monitor.scale_factor());
    let bounds = old
        .centered(size)
        .keep_visible(Bounds::for_monitor(&monitor), u32::MAX);
    if bounds != old {
        set_bounds(window, bounds)?;
    }
    Ok(())
}

fn window_handle(window: &WebviewWindow) -> Result<HWND, CommandError> {
    window
        .hwnd()
        .map(|handle| handle.0)
        .map_err(|_| CommandError::io("无法访问贴图窗口。"))
}

fn window_rect(hwnd: HWND) -> Result<RECT, CommandError> {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return Err(CommandError::io("无法读取贴图窗口的位置。"));
    }
    Ok(rect)
}

pub(super) fn set_bounds(window: &WebviewWindow, bounds: Bounds) -> Result<(), CommandError> {
    set_window_position(window_handle(window)?, bounds.position, Some(bounds.size))
}

fn set_window_position(
    hwnd: HWND,
    position: PhysicalPosition<i32>,
    size: Option<PhysicalSize<u32>>,
) -> Result<(), CommandError> {
    let (width, height, size_flags) = size.map_or((0, 0, SWP_NOSIZE), |size| {
        (size.width as i32, size.height as i32, 0)
    });
    if unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            position.x,
            position.y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER | size_flags,
        )
    } == 0
    {
        return Err(CommandError::io("无法调整贴图窗口的位置或大小。"));
    }
    Ok(())
}

struct PinDrag {
    origin: PhysicalPosition<i32>,
    last_cursor: PhysicalPosition<i32>,
    finished: oneshot::Sender<Result<(), CommandError>>,
}

struct PinWindowState {
    layout: Box<dyn Fn()>,
    drag: RefCell<Option<PinDrag>>,
}

fn pin_window_state(hwnd: HWND) -> Result<Rc<PinWindowState>, CommandError> {
    let mut address = 0;
    if unsafe { GetWindowSubclass(hwnd, Some(layout_message), SUBCLASS_ID, &mut address) } == 0 {
        return Err(CommandError::io("无法读取贴图窗口的拖动状态。"));
    }
    Ok(unsafe { &*(address as *const Rc<PinWindowState>) }.clone())
}

pub(super) fn start_dragging(
    window: &WebviewWindow,
) -> Result<Option<oneshot::Receiver<Result<(), CommandError>>>, CommandError> {
    let hwnd = window_handle(window)?;
    let state = pin_window_state(hwnd)?;
    let primary_button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
        VK_LBUTTON
    } else {
        VK_RBUTTON
    };
    let pressed = || unsafe { GetAsyncKeyState(i32::from(primary_button)) } < 0;
    if state.drag.borrow().is_some() || !pressed() {
        return Ok(None);
    }

    let rect = window_rect(hwnd)?;
    let cursor = cursor_position().ok_or_else(|| CommandError::io("无法读取鼠标位置。"))?;
    unsafe { SetCapture(hwnd) };
    if unsafe { GetCapture() } != hwnd {
        return Err(CommandError::io("无法捕获贴图拖动的鼠标输入。"));
    }
    if !pressed() {
        unsafe { ReleaseCapture() };
        return Ok(None);
    }

    let (finished, result) = oneshot::channel();
    *state.drag.borrow_mut() = Some(PinDrag {
        origin: PhysicalPosition::new(rect.left, rect.top),
        last_cursor: cursor,
        finished,
    });
    Ok(Some(result))
}

pub(super) fn cancel_dragging(window: &WebviewWindow) -> Result<(), CommandError> {
    let hwnd = window_handle(window)?;
    let state = pin_window_state(hwnd)?;
    finish_drag(hwnd, &state, Ok(()), true);
    Ok(())
}

fn move_dragged_pin(
    hwnd: HWND,
    state: &PinWindowState,
    lparam: LPARAM,
) -> Result<(), CommandError> {
    let mut point = POINT {
        x: i32::from(lparam as i16),
        y: i32::from((lparam >> 16) as i16),
    };
    if unsafe { ClientToScreen(hwnd, &mut point) } == 0 {
        return Err(CommandError::io("无法读取鼠标位置。"));
    }
    let cursor = PhysicalPosition::new(point.x, point.y);
    let delta = {
        let mut active = state.drag.borrow_mut();
        let Some(drag) = active.as_mut() else {
            return Ok(());
        };
        let delta = (cursor.x - drag.last_cursor.x, cursor.y - drag.last_cursor.y);
        drag.last_cursor = cursor;
        delta
    };
    if delta == (0, 0) {
        return Ok(());
    }

    // DPI changes can move the window during the drag. Apply each mouse delta to its current position.
    let rect = window_rect(hwnd)?;
    set_window_position(
        hwnd,
        PhysicalPosition::new(rect.left + delta.0, rect.top + delta.1),
        None,
    )
}

fn finish_drag(hwnd: HWND, state: &PinWindowState, result: Result<(), CommandError>, cancel: bool) {
    let Some(drag) = state.drag.borrow_mut().take() else {
        return;
    };
    // The capture change and window move can synchronously reenter the subclass.
    if unsafe { GetCapture() } == hwnd {
        unsafe { ReleaseCapture() };
    }
    let result = if cancel {
        set_window_position(hwnd, drag.origin, None)
    } else {
        result
    };
    let _ = drag.finished.send(result);
    (state.layout)();
}

pub(super) fn listen_to_layout(
    window: &WebviewWindow,
    callback: impl Fn() + 'static,
) -> Result<(), CommandError> {
    install_window_handlers(window_handle(window)?, callback)
}

fn install_window_handlers(hwnd: HWND, callback: impl Fn() + 'static) -> Result<(), CommandError> {
    let address = Box::into_raw(Box::new(Rc::new(PinWindowState {
        layout: Box::new(callback),
        drag: RefCell::new(None),
    })));
    // This window and its subclass are installed and destroyed on the Tauri UI thread.
    if unsafe { SetWindowSubclass(hwnd, Some(layout_message), SUBCLASS_ID, address as usize) } == 0
    {
        drop(unsafe { Box::from_raw(address) });
        return Err(CommandError::io("无法监听贴图窗口的屏幕变化。"));
    }
    Ok(())
}

unsafe extern "system" fn layout_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    address: usize,
) -> LRESULT {
    let state = unsafe { &*(address as *const Rc<PinWindowState>) }.clone();
    let dragging = state.drag.borrow().is_some();
    match message {
        WM_MOUSEMOVE if dragging && wparam & MK_LBUTTON as usize == 0 => {
            finish_drag(hwnd, &state, Ok(()), false);
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if dragging => {
            let result = move_dragged_pin(hwnd, &state, lparam);
            if message == WM_LBUTTONUP || result.is_err() {
                finish_drag(hwnd, &state, result, false);
            }
            return 0;
        }
        WM_KEYDOWN if dragging && wparam == usize::from(VK_ESCAPE) => {
            finish_drag(hwnd, &state, Ok(()), true);
            return 0;
        }
        WM_CAPTURECHANGED if lparam as HWND != hwnd => finish_drag(hwnd, &state, Ok(()), false),
        WM_CANCELMODE => finish_drag(hwnd, &state, Ok(()), false),
        WM_NCDESTROY => {
            unsafe { RemoveWindowSubclass(hwnd, Some(layout_message), id) };
            drop(state.drag.take());
            drop(unsafe { Box::from_raw(address as *mut Rc<PinWindowState>) });
        }
        _ => {}
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if matches!(
        message,
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_EXITSIZEMOVE | WM_SETTINGCHANGE
    ) {
        (state.layout)();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_respects_fractional_dpi_and_small_pins() {
        assert_eq!(
            window_size(PhysicalSize::new(1200, 800), 1.0, 1.25),
            PhysicalSize::new(1246, 846)
        );
        assert_eq!(
            window_size(PhysicalSize::new(32, 24), 1.0, 1.25),
            PhysicalSize::new(78, 70)
        );
    }

    #[test]
    fn initial_fit_leaves_room_for_the_shadow_without_distorting_the_image() {
        let image = PhysicalSize::new(3840, 1600);
        let area = PhysicalSize::new(1920, 1040);
        assert_eq!(
            window_size(image, fit_in_area(image, area, 1.0), 1.0),
            PhysicalSize::new(1920, 821)
        );
    }

    #[test]
    fn oversized_windows_remain_grabbable_on_a_monitor_with_negative_coordinates() {
        let area = Bounds {
            position: PhysicalPosition::new(-1920, -150),
            size: PhysicalSize::new(1920, 1080),
        };
        let window = Bounds {
            position: PhysicalPosition::new(-4650, 1270),
            size: PhysicalSize::new(2560, 1440),
        };
        assert_eq!(
            window.keep_visible(area, 90).position,
            PhysicalPosition::new(-4390, 840)
        );
    }

    #[test]
    fn keeps_mouse_anchor_when_zooming() {
        let before = Bounds {
            position: PhysicalPosition::new(100, -400),
            size: PhysicalSize::new(200, 100),
        };
        let after = before.anchored(
            PhysicalSize::new(400, 200),
            PhysicalPosition::new(150, -375),
        );
        assert_eq!(after.position, PhysicalPosition::new(50, -425));
    }
}
