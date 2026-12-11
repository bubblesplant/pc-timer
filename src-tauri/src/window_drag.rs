use std::{cell::RefCell, io, ptr::null_mut, rc::Rc};

use tauri::{PhysicalPosition, PhysicalSize};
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

const SUBCLASS_ID: usize = 1;

#[cfg(test)]
mod tests;

type DragResult = io::Result<Option<PhysicalPosition<i32>>>;

pub(crate) struct PointerAnchor {
    pub(crate) offset: PhysicalPosition<i32>,
    pub(crate) movement: PhysicalPosition<i32>,
}

struct Drag {
    origin: PhysicalPosition<i32>,
    last_cursor: PhysicalPosition<i32>,
    finish: Box<dyn FnOnce(DragResult)>,
}

struct WindowHandlers {
    layout: Option<Box<dyn Fn()>>,
    drag: RefCell<Option<Drag>>,
}

pub(crate) fn cursor_position() -> Option<PhysicalPosition<i32>> {
    let mut point = POINT::default();
    (unsafe { GetCursorPos(&mut point) } != 0).then_some(PhysicalPosition::new(point.x, point.y))
}

pub(crate) fn window_rect(hwnd: HWND) -> io::Result<RECT> {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(rect)
}

fn window_position(hwnd: HWND) -> io::Result<PhysicalPosition<i32>> {
    let rect = window_rect(hwnd)?;
    Ok(PhysicalPosition::new(rect.left, rect.top))
}

pub(crate) fn set_window_position(
    hwnd: HWND,
    position: PhysicalPosition<i32>,
    size: Option<PhysicalSize<u32>>,
) -> io::Result<()> {
    let (width, height, size_flags) = size.map_or((0, 0, SWP_NOSIZE), |size| {
        (size.width as i32, size.height as i32, 0)
    });
    if unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            position.x,
            position.y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER | size_flags,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn handlers(hwnd: HWND) -> Option<Rc<WindowHandlers>> {
    let mut address = 0;
    if unsafe { GetWindowSubclass(hwnd, Some(window_message), SUBCLASS_ID, &mut address) } == 0 {
        return None;
    }
    Some(unsafe { &*(address as *const Rc<WindowHandlers>) }.clone())
}

fn install(hwnd: HWND, layout: Option<Box<dyn Fn()>>) -> io::Result<Rc<WindowHandlers>> {
    let handlers = Rc::new(WindowHandlers {
        layout,
        drag: RefCell::new(None),
    });
    let address = Box::into_raw(Box::new(handlers.clone()));
    // The window and its subclass are installed and destroyed on the same UI thread.
    if unsafe { SetWindowSubclass(hwnd, Some(window_message), SUBCLASS_ID, address as usize) } == 0
    {
        drop(unsafe { Box::from_raw(address) });
        return Err(io::Error::last_os_error());
    }
    Ok(handlers)
}

pub(crate) fn listen_to_layout(hwnd: HWND, callback: impl Fn() + 'static) -> io::Result<()> {
    install(hwnd, Some(Box::new(callback))).map(|_| ())
}

pub(crate) fn is_dragging(hwnd: HWND) -> bool {
    handlers(hwnd).is_some_and(|state| state.drag.borrow().is_some())
}

pub(crate) fn start(
    hwnd: HWND,
    anchor: Option<PointerAnchor>,
    finish: impl FnOnce(DragResult) + 'static,
) -> io::Result<bool> {
    let primary_button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
        VK_LBUTTON
    } else {
        VK_RBUTTON
    };
    let pressed = || unsafe { GetAsyncKeyState(i32::from(primary_button)) } < 0;
    if anchor.is_none() && !pressed() {
        return Ok(false);
    }

    let state = match handlers(hwnd) {
        Some(state) => state,
        None => install(hwnd, None)?,
    };
    if state.drag.borrow().is_some() {
        return Ok(false);
    }
    let origin = window_position(hwnd)?;
    let button_held = pressed();
    if button_held {
        unsafe { SetCapture(hwnd) };
    }
    if !button_held || !pressed() {
        if unsafe { GetCapture() } == hwnd {
            unsafe { ReleaseCapture() };
        }
        let Some(anchor) = anchor else {
            return Ok(false);
        };
        finish(apply_released_movement(hwnd, origin, anchor.movement));
        return Ok(true);
    }
    if unsafe { GetCapture() } != hwnd {
        return Err(io::Error::other("无法捕获鼠标输入。"));
    }
    let Some(cursor) = cursor_position() else {
        let error = io::Error::last_os_error();
        unsafe { ReleaseCapture() };
        return Err(error);
    };

    *state.drag.borrow_mut() = Some(Drag {
        origin,
        last_cursor: cursor,
        finish: Box::new(finish),
    });
    if let Some(anchor) = anchor {
        // Include movement before the browser handed the gesture to Windows.
        let target = PhysicalPosition::new(
            cursor.x.saturating_sub(anchor.offset.x),
            cursor.y.saturating_sub(anchor.offset.y),
        );
        if let Err(error) = set_window_position(hwnd, target, None) {
            finish_drag(hwnd, &state, Err(error), false);
        }
    }
    Ok(true)
}

fn apply_released_movement(
    hwnd: HWND,
    origin: PhysicalPosition<i32>,
    movement: PhysicalPosition<i32>,
) -> DragResult {
    // A short drag can be released while the browser's request is in transit.
    let target = PhysicalPosition::new(
        origin.x.saturating_add(movement.x),
        origin.y.saturating_add(movement.y),
    );
    set_window_position(hwnd, target, None)?;
    window_position(hwnd).map(|position| (position != origin).then_some(position))
}

pub(crate) fn cancel(hwnd: HWND) {
    if let Some(state) = handlers(hwnd) {
        finish_drag(hwnd, &state, Ok(()), true);
    }
}

fn move_window(hwnd: HWND, state: &WindowHandlers, lparam: LPARAM) -> io::Result<()> {
    let mut point = POINT {
        x: i32::from(lparam as i16),
        y: i32::from((lparam >> 16) as i16),
    };
    if unsafe { ClientToScreen(hwnd, &mut point) } == 0 {
        return Err(io::Error::last_os_error());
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

    // A DPI change can move the window. Apply each mouse delta to its current position.
    let position = window_position(hwnd)?;
    set_window_position(
        hwnd,
        PhysicalPosition::new(position.x + delta.0, position.y + delta.1),
        None,
    )
}

fn finish_drag(hwnd: HWND, state: &WindowHandlers, result: io::Result<()>, cancel: bool) {
    let Some(drag) = state.drag.borrow_mut().take() else {
        return;
    };
    // Capture changes and window moves can synchronously reenter the subclass.
    if unsafe { GetCapture() } == hwnd {
        unsafe { ReleaseCapture() };
    }
    let result = if cancel {
        set_window_position(hwnd, drag.origin, None).map(|()| None)
    } else {
        result.and_then(|()| {
            window_position(hwnd).map(|position| (position != drag.origin).then_some(position))
        })
    };
    (drag.finish)(result);
    if let Some(layout) = &state.layout {
        layout();
    }
}

unsafe extern "system" fn window_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    address: usize,
) -> LRESULT {
    let state = unsafe { &*(address as *const Rc<WindowHandlers>) }.clone();
    let dragging = state.drag.borrow().is_some();
    match message {
        WM_MOUSEMOVE if dragging && wparam & MK_LBUTTON as usize == 0 => {
            finish_drag(hwnd, &state, Ok(()), false);
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if dragging => {
            let result = move_window(hwnd, &state, lparam);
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
            unsafe { RemoveWindowSubclass(hwnd, Some(window_message), id) };
            drop(state.drag.take());
            drop(unsafe { Box::from_raw(address as *mut Rc<WindowHandlers>) });
        }
        _ => {}
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if matches!(
        message,
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_EXITSIZEMOVE | WM_SETTINGCHANGE
    ) && let Some(layout) = &state.layout
    {
        layout();
    }
    result
}
