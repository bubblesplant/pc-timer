use std::{
    cell::RefCell,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::Arc,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{CreateEventW, SetEvent, WaitForSingleObject},
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
            MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
            MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SendInput,
            VK_ESCAPE,
        },
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, GA_ROOT, GetAncestor, HC_ACTION, HHOOK, HOOKPROC,
            KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT,
            MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_NOREMOVE, PM_REMOVE, PeekMessageW,
            QS_ALLINPUT, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
            WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL,
            WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
            WM_XBUTTONDOWN, WM_XBUTTONUP, WindowFromPoint, XBUTTON1, XBUTTON2,
        },
    },
};

use crate::{capture::desktop::DesktopDpi, toolbox_error::CommandError};

use super::{
    Finished, RecordingSummary,
    timeline::{Button, Capture, MAX_DURATION, MouseAction, MouseEvent, ReplayInput, Timeline},
};

const COUNTDOWN: Duration = Duration::from_secs(3);
const DISPLAY_CHECK_INTERVAL: Duration = Duration::from_millis(250);

pub(super) struct Signal(OwnedHandle);

impl Signal {
    pub(super) fn new() -> Result<Self, CommandError> {
        let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
        if handle.is_null() {
            return Err(CommandError::unavailable("无法创建鼠标录制的停止事件。"));
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    pub(super) fn stop(&self) {
        unsafe { SetEvent(self.0.as_raw_handle()) };
    }

    fn wait_until(&self, deadline: Instant) -> Result<bool, CommandError> {
        let handle = self.0.as_raw_handle();
        let mut message = MSG::default();
        loop {
            if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
                return Ok(false);
            }
            if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
                if message.message == WM_QUIT {
                    return Ok(false);
                }
                unsafe { DispatchMessageW(&message) };
            }
            if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
                return Ok(false);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(true);
            }
            let timeout = (remaining.as_millis() + 1).min(u128::from(u32::MAX - 1)) as u32;
            let wake = unsafe {
                MsgWaitForMultipleObjectsEx(1, &handle, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
            };
            if wake == WAIT_OBJECT_0 {
                return Ok(false);
            }
            if wake != WAIT_OBJECT_0 + 1 && wake != WAIT_TIMEOUT {
                return Err(CommandError::io("鼠标录制的 Windows 消息循环已中断。"));
            }
        }
    }
}

struct Hook(HHOOK);

impl Hook {
    fn install(kind: i32, callback: HOOKPROC, message: &str) -> Result<Self, CommandError> {
        let module = unsafe { GetModuleHandleW(null()) };
        if module.is_null() {
            return Err(CommandError::unavailable(message));
        }
        let hook = unsafe { SetWindowsHookExW(kind, callback, module, 0) };
        if hook.is_null() {
            Err(CommandError::unavailable(message))
        } else {
            Ok(Self(hook))
        }
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

struct ActiveCapture {
    started_at: Instant,
    control_window: HWND,
    capture: Capture,
}

struct Observer {
    stop: Arc<Signal>,
    recording: Option<ActiveCapture>,
}

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

struct ObserveGuard {
    _keyboard: Hook,
    _mouse: Option<Hook>,
}

impl ObserveGuard {
    fn install(signal: &Arc<Signal>, record: bool) -> Result<Self, CommandError> {
        let mut message = MSG::default();
        unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE) };
        let keyboard = Hook::install(
            WH_KEYBOARD_LL,
            Some(observe_escape),
            "无法监听停止快捷键 Esc。",
        )?;
        let mouse = if record {
            Some(Hook::install(
                WH_MOUSE_LL,
                Some(observe_mouse),
                "无法监听当前桌面的鼠标动作。",
            )?)
        } else {
            None
        };
        OBSERVER.with(|slot| {
            slot.replace(Some(Observer {
                stop: signal.clone(),
                recording: None,
            }))
        });
        Ok(Self {
            _keyboard: keyboard,
            _mouse: mouse,
        })
    }
}

impl Drop for ObserveGuard {
    fn drop(&mut self) {
        let _ = OBSERVER.try_with(|slot| slot.take());
    }
}

unsafe extern "system" fn observe_escape(code: i32, message: WPARAM, info: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && info != 0 && matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN)
    {
        let key = unsafe { &*(info as *const KBDLLHOOKSTRUCT) };
        if key.vkCode == u32::from(VK_ESCAPE) && key.flags & LLKHF_INJECTED == 0 {
            let interrupted = OBSERVER.try_with(|slot| {
                let Ok(observer) = slot.try_borrow() else {
                    return false;
                };
                let Some(observer) = observer.as_ref() else {
                    return false;
                };
                observer.stop.stop();
                true
            });
            if interrupted == Ok(true) {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, message, info) }
}

fn mouse_action(message: u32, data: u32) -> Option<MouseAction> {
    let button = |button, pressed| Some(MouseAction::Button { button, pressed });
    let high_word = (data >> 16) as u16;
    match message {
        WM_MOUSEMOVE => Some(MouseAction::Move),
        WM_LBUTTONDOWN | WM_LBUTTONUP => button(Button::Left, message == WM_LBUTTONDOWN),
        WM_MBUTTONDOWN | WM_MBUTTONUP => button(Button::Middle, message == WM_MBUTTONDOWN),
        WM_RBUTTONDOWN | WM_RBUTTONUP => button(Button::Right, message == WM_RBUTTONDOWN),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let side = match high_word {
                XBUTTON1 => Button::Back,
                XBUTTON2 => Button::Forward,
                _ => return None,
            };
            button(side, message == WM_XBUTTONDOWN)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Some(MouseAction::Scroll {
            horizontal: message == WM_MOUSEHWHEEL,
            delta: high_word as i16,
        }),
        _ => None,
    }
}

unsafe extern "system" fn observe_mouse(code: i32, message: WPARAM, info: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && info != 0 {
        let input = unsafe { &*(info as *const MSLLHOOKSTRUCT) };
        if input.flags & LLMHF_INJECTED == 0
            && let Some(action) = mouse_action(message as u32, input.mouseData)
        {
            let _ = OBSERVER.try_with(|slot| {
                let Ok(mut observer) = slot.try_borrow_mut() else {
                    return;
                };
                let Some(observer) = observer.as_mut() else {
                    return;
                };
                let Some(active) = observer.recording.as_mut() else {
                    return;
                };
                let elapsed = active.started_at.elapsed();
                let window = unsafe { GetAncestor(WindowFromPoint(input.pt), GA_ROOT) };
                let over_controls = window == active.control_window;
                active.capture.push(
                    elapsed,
                    MouseEvent {
                        point: [input.pt.x, input.pt.y],
                        action,
                    },
                    over_controls,
                );
                if active.capture.is_full() {
                    observer.stop.stop();
                }
            });
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, message, info) }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Display {
    device: [u16; 32],
    bounds: [i32; 4],
    dpi: [u32; 2],
}

unsafe extern "system" fn read_display(
    monitor: HMONITOR,
    _dc: HDC,
    _bounds: *mut RECT,
    param: LPARAM,
) -> i32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } == 0 {
        return 0;
    }
    let (mut dpi_x, mut dpi_y) = (0, 0);
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } < 0 {
        return 0;
    }
    let bounds = info.monitorInfo.rcMonitor;
    let displays = unsafe { &mut *(param as *mut Vec<Display>) };
    displays.push(Display {
        device: info.szDevice,
        bounds: [bounds.left, bounds.top, bounds.right, bounds.bottom],
        dpi: [dpi_x, dpi_y],
    });
    1
}

struct Desktop {
    displays: Vec<Display>,
    bounds: [i32; 4],
}

impl Desktop {
    fn current() -> Result<Self, CommandError> {
        let mut displays = Vec::<Display>::new();
        if unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(read_display),
                (&mut displays as *mut Vec<Display>) as LPARAM,
            )
        } == 0
            || displays.is_empty()
        {
            return Err(CommandError::unavailable("无法读取当前显示器布局。"));
        }
        displays.sort_unstable();
        let mut bounds = displays[0].bounds;
        for display in &displays[1..] {
            bounds[0] = bounds[0].min(display.bounds[0]);
            bounds[1] = bounds[1].min(display.bounds[1]);
            bounds[2] = bounds[2].max(display.bounds[2]);
            bounds[3] = bounds[3].max(display.bounds[3]);
        }
        let width = i64::from(bounds[2]) - i64::from(bounds[0]);
        let height = i64::from(bounds[3]) - i64::from(bounds[1]);
        if !(1..=65_536).contains(&width) || !(1..=65_536).contains(&height) {
            return Err(CommandError::limit("当前虚拟桌面过大，无法准确定位鼠标。"));
        }
        Ok(Self { displays, bounds })
    }

    fn verify(&self) -> Result<(), CommandError> {
        if self.displays == Self::current()?.displays {
            Ok(())
        } else {
            Err(CommandError::unavailable(
                "显示器布局已改变。恢复原来的布局或重新录制后再播放。",
            ))
        }
    }

    fn absolute(&self, point: [i32; 2]) -> Result<[i32; 2], CommandError> {
        let [left, top, right, bottom] = self.bounds;
        let [x, y] = point;
        match (
            absolute_coordinate(x, left, right),
            absolute_coordinate(y, top, bottom),
        ) {
            (Some(x), Some(y)) => Ok([x, y]),
            _ => Err(CommandError::unavailable(
                "录制位置已超出当前屏幕。请重新录制。",
            )),
        }
    }
}

fn absolute_coordinate(point: i32, minimum: i32, maximum: i32) -> Option<i32> {
    let size = i64::from(maximum) - i64::from(minimum);
    let pixel = i64::from(point) - i64::from(minimum);
    if size <= 0 || pixel < 0 || pixel >= size {
        return None;
    }
    // SendInput maps 65,536 units over the desktop. Round up to land inside the target pixel.
    Some(((pixel * 65_536 + size - 1) / size) as i32)
}

fn button_input(button: Button, pressed: bool) -> (u32, u32) {
    match (button, pressed) {
        (Button::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (Button::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
        (Button::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (Button::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (Button::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (Button::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (Button::Back, true) => (MOUSEEVENTF_XDOWN, u32::from(XBUTTON1)),
        (Button::Back, false) => (MOUSEEVENTF_XUP, u32::from(XBUTTON1)),
        (Button::Forward, true) => (MOUSEEVENTF_XDOWN, u32::from(XBUTTON2)),
        (Button::Forward, false) => (MOUSEEVENTF_XUP, u32::from(XBUTTON2)),
    }
}

fn input_for(desktop: &Desktop, event: ReplayInput) -> Result<INPUT, CommandError> {
    let (position, flags, data) = match event {
        ReplayInput::Release(button) => {
            let (flags, data) = button_input(button, false);
            ([0, 0], flags, data)
        }
        ReplayInput::Action(event) => {
            let (flags, data) = match event.action {
                MouseAction::Move => (0, 0),
                MouseAction::Button { button, pressed } => button_input(button, pressed),
                MouseAction::Scroll { horizontal, delta } => (
                    if horizontal {
                        MOUSEEVENTF_HWHEEL
                    } else {
                        MOUSEEVENTF_WHEEL
                    },
                    i32::from(delta) as u32,
                ),
            };
            (
                desktop.absolute(event.point)?,
                flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                data,
            )
        }
    };
    Ok(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: position[0],
                dy: position[1],
                dwFlags: flags,
                mouseData: data,
                ..Default::default()
            },
        },
    })
}

pub(super) struct Recording {
    desktop: Desktop,
    timeline: Timeline,
}

impl Recording {
    pub(super) fn summary(&self) -> RecordingSummary {
        RecordingSummary {
            event_count: self.timeline.event_count(),
            duration_ms: self.timeline.duration_ms(),
        }
    }
}

pub(super) fn record(
    signal: &Arc<Signal>,
    control_window: isize,
    started: impl FnOnce(),
) -> Result<Finished, CommandError> {
    let _dpi = DesktopDpi::enter()?;
    let _hooks = ObserveGuard::install(signal, true)?;
    if !signal.wait_until(Instant::now() + COUNTDOWN)? {
        return Ok(Finished::Cancelled);
    }
    let desktop = Desktop::current()?;
    let started_at = Instant::now();
    OBSERVER.with(|slot| {
        if let Some(observer) = slot.borrow_mut().as_mut() {
            observer.recording = Some(ActiveCapture {
                started_at,
                control_window: control_window as HWND,
                capture: Capture::default(),
            });
        }
    });
    started();
    let timed_out = signal.wait_until(started_at + MAX_DURATION)?;
    let capture = OBSERVER.with(|slot| {
        slot.borrow_mut()
            .as_mut()
            .and_then(|observer| observer.recording.take())
    });
    let Some(capture) = capture else {
        return Err(CommandError::unavailable("鼠标录制监听已停止。"));
    };
    let limited = timed_out || capture.capture.is_full();
    Ok(match capture.capture.finish(started_at.elapsed()) {
        Some(timeline) => Finished::Recorded {
            recording: Recording { desktop, timeline },
            limited,
        },
        None => Finished::Empty,
    })
}

pub(super) fn play(
    signal: &Arc<Signal>,
    recording: &Recording,
    repeats: u32,
    progress: impl FnMut(u32),
) -> Result<Finished, CommandError> {
    let _dpi = DesktopDpi::enter()?;
    let _hooks = ObserveGuard::install(signal, false)?;
    if !signal.wait_until(Instant::now() + COUNTDOWN)? {
        return Ok(Finished::Cancelled);
    }
    recording.desktop.verify()?;
    let mut next_check = Instant::now() + DISPLAY_CHECK_INTERVAL;
    let completed = recording.timeline.play(
        repeats,
        |deadline| signal.wait_until(deadline),
        progress,
        |event| {
            if let ReplayInput::Action(_) = event
                && Instant::now() >= next_check
            {
                recording.desktop.verify()?;
                next_check = Instant::now() + DISPLAY_CHECK_INTERVAL;
            }
            let input = input_for(&recording.desktop, event)?;
            if unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } == 1 {
                Ok(())
            } else {
                Err(CommandError::io(
                    "Windows 未能发送鼠标操作，播放已停止。请确认目标窗口未以管理员身份运行。",
                ))
            }
        },
    )?;
    Ok(Finished::Playback { completed })
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread};

    use super::*;

    #[test]
    fn requesting_stop_interrupts_a_pending_windows_message_wait() {
        let signal = Arc::new(Signal::new().unwrap());
        let worker_signal = signal.clone();
        let (ready, waiting) = mpsc::channel();
        let (finished, result) = mpsc::channel();
        let worker = thread::spawn(move || {
            ready.send(()).unwrap();
            let wait = worker_signal.wait_until(Instant::now() + Duration::from_secs(10));
            finished.send(wait).unwrap();
        });
        waiting.recv_timeout(Duration::from_secs(1)).unwrap();
        signal.stop();
        assert_eq!(
            result.recv_timeout(Duration::from_secs(1)).unwrap(),
            Ok(false)
        );
        worker.join().unwrap();
    }

    #[test]
    fn maps_each_virtual_desktop_pixel_to_the_containing_absolute_bucket() {
        for (minimum, maximum) in [
            (0, 1),
            (0, 1920),
            (-2560, 3840),
            (0, 65_535),
            (-32_768, 32_768),
        ] {
            assert_eq!(absolute_coordinate(minimum - 1, minimum, maximum), None);
            assert_eq!(absolute_coordinate(maximum, minimum, maximum), None);
            for point in minimum..maximum {
                let coordinate = absolute_coordinate(point, minimum, maximum).unwrap();
                let width = i64::from(maximum - minimum);
                assert_eq!(
                    i64::from(coordinate) * width / 65_536 + i64::from(minimum),
                    i64::from(point)
                );
            }
        }
    }

    #[test]
    fn reads_signed_wheel_offsets_and_keeps_button_release_position() {
        let negative_scroll = ((-120i16) as u16 as u32) << 16;
        let action = mouse_action(WM_MOUSEHWHEEL, negative_scroll).unwrap();
        assert_eq!(
            action,
            MouseAction::Scroll {
                horizontal: true,
                delta: -120
            }
        );
        assert_eq!(
            mouse_action(WM_XBUTTONUP, u32::from(XBUTTON2) << 16),
            Some(MouseAction::Button {
                button: Button::Forward,
                pressed: false
            })
        );
        let desktop = Desktop {
            displays: Vec::new(),
            bounds: [-1920, 0, 3840, 2160],
        };
        let release = input_for(&desktop, ReplayInput::Release(Button::Left)).unwrap();
        assert_eq!(unsafe { release.Anonymous.mi.dwFlags }, MOUSEEVENTF_LEFTUP);
        let scroll = input_for(
            &desktop,
            ReplayInput::Action(MouseEvent {
                point: [-300, 150],
                action,
            }),
        )
        .unwrap();
        let mouse = unsafe { scroll.Anonymous.mi };
        assert_eq!(
            mouse.dwFlags,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_HWHEEL
        );
        assert_eq!(mouse.mouseData as i32, -120);
        assert_eq!([mouse.dx, mouse.dy], desktop.absolute([-300, 150]).unwrap());
    }
}
