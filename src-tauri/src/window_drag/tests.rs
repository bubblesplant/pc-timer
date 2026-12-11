use std::ptr::{null, null_mut};

use tokio::sync::oneshot;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SendMessageW, WS_POPUP,
};

use super::*;

struct HiddenWindow(HWND);

impl HiddenWindow {
    fn new() -> Self {
        let class: Vec<_> = "STATIC\0".encode_utf16().collect();
        let window = Self(unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                WS_POPUP,
                100,
                100,
                240,
                160,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        });
        assert!(!window.0.is_null(), "{}", std::io::Error::last_os_error());
        install(window.0, None).unwrap();
        window
    }

    fn position(&self) -> PhysicalPosition<i32> {
        window_position(self.0).unwrap()
    }

    fn begin_drag(&self, x: i16, y: i16) -> oneshot::Receiver<DragResult> {
        let mut cursor = POINT {
            x: i32::from(x),
            y: i32::from(y),
        };
        assert_ne!(unsafe { ClientToScreen(self.0, &mut cursor) }, 0);
        let (finished, result) = oneshot::channel();
        // Seed the state reached after capture. The test sends input only to this HWND.
        *handlers(self.0).unwrap().drag.borrow_mut() = Some(Drag {
            origin: self.position(),
            last_cursor: PhysicalPosition::new(cursor.x, cursor.y),
            finish: Box::new(move |outcome| {
                let _ = finished.send(outcome);
            }),
        });
        result
    }

    fn send_mouse(&self, message: u32, buttons: WPARAM, x: i16, y: i16) {
        let position = u32::from(x as u16) | (u32::from(y as u16) << 16);
        unsafe { SendMessageW(self.0, message, buttons, position as LPARAM) };
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DestroyWindow(self.0) };
        }
    }
}

#[test]
fn window_moves_before_button_up_and_reports_the_drop_position() {
    let window = HiddenWindow::new();
    let origin = window.position();
    let mut finished = window.begin_drag(30, 30);

    window.send_mouse(WM_MOUSEMOVE, MK_LBUTTON as WPARAM, 74, -8);
    assert_eq!(
        window.position(),
        PhysicalPosition::new(origin.x + 44, origin.y - 38)
    );
    assert!(matches!(
        finished.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));

    // Button-up coordinates use the client origin after the first move.
    window.send_mouse(WM_LBUTTONUP, 0, 36, 24);
    let released = PhysicalPosition::new(origin.x + 50, origin.y - 44);
    assert_eq!(window.position(), released);
    assert_eq!(finished.try_recv().unwrap().unwrap(), Some(released));

    window.send_mouse(WM_MOUSEMOVE, 0, 72, 72);
    assert_eq!(window.position(), released);
}

#[test]
fn applies_the_observed_movement_when_the_button_was_released_before_capture() {
    let window = HiddenWindow::new();
    let origin = window.position();
    let movement = PhysicalPosition::new(-42, -16);
    let target = PhysicalPosition::new(origin.x - 42, origin.y - 16);

    let position = apply_released_movement(window.0, origin, movement).unwrap();

    assert_eq!(position, Some(target));
    assert_eq!(window.position(), target);
    assert!(!is_dragging(window.0));
}

#[test]
fn escape_restores_the_window_position_without_reporting_a_drop() {
    let window = HiddenWindow::new();
    let origin = window.position();
    let mut finished = window.begin_drag(30, 30);

    window.send_mouse(WM_MOUSEMOVE, MK_LBUTTON as WPARAM, 70, 64);
    assert_ne!(window.position(), origin);

    unsafe { SendMessageW(window.0, WM_KEYDOWN, usize::from(VK_ESCAPE), 0) };
    assert_eq!(window.position(), origin);
    assert_eq!(finished.try_recv().unwrap().unwrap(), None);
}
