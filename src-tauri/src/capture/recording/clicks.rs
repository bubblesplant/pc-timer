use std::{
    cell::RefCell,
    collections::VecDeque,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::{
        Arc,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use image::{Rgba, RgbaImage};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WPARAM},
    System::{
        LibraryLoader::GetModuleHandleW,
        SystemInformation::GetTickCount,
        Threading::{CreateEventW, INFINITE, SetEvent},
    },
    UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, HC_ACTION, HHOOK, MSG, MSLLHOOKSTRUCT,
        MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_NOREMOVE, PM_REMOVE, PeekMessageW,
        QS_ALLINPUT, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN,
        WM_MBUTTONDOWN, WM_QUIT, WM_RBUTTONDOWN,
    },
};

use super::super::{Rect, desktop::DesktopDpi};

const RIPPLE_LIFETIME: Duration = Duration::from_millis(460);
const HOOK_START_TIMEOUT: Duration = Duration::from_millis(200);
const MAX_PENDING_CLICKS: usize = 64;
const MAX_RIPPLES: usize = 24;

#[derive(Clone, Copy)]
enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    fn down(message: u32) -> Option<Self> {
        match message {
            WM_LBUTTONDOWN => Some(Self::Left),
            WM_RBUTTONDOWN => Some(Self::Right),
            WM_MBUTTONDOWN => Some(Self::Middle),
            _ => None,
        }
    }

    fn colors(self) -> ([u8; 3], [u8; 3]) {
        match self {
            Self::Left => ([127, 118, 255], [157, 237, 255]),
            Self::Right => ([254, 99, 153], [255, 205, 115]),
            Self::Middle => ([33, 220, 174], [145, 255, 205]),
        }
    }
}

struct Click {
    column: u32,
    row: u32,
    button: Button,
    pressed: Instant,
}

impl Click {
    fn within(bounds: Rect, point: POINT, button: Button, pressed: Instant) -> Option<Self> {
        let column = u32::try_from(i64::from(point.x) - i64::from(bounds.x)).ok()?;
        let row = u32::try_from(i64::from(point.y) - i64::from(bounds.y)).ok()?;
        (column < bounds.width && row < bounds.height).then_some(Self {
            column,
            row,
            button,
            pressed,
        })
    }

    fn in_segment(&self, recorded_since: Instant, now: Instant) -> bool {
        self.pressed >= recorded_since
            && now.saturating_duration_since(self.pressed) < RIPPLE_LIFETIME
    }
}

struct Observer {
    bounds: Rect,
    clicks: SyncSender<Click>,
}

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

unsafe extern "system" fn observe_mouse(code: i32, message: WPARAM, info: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && info != 0
        && let Some(button) = Button::down(message as u32)
    {
        let input = unsafe { &*(info as *const MSLLHOOKSTRUCT) };
        let _ = OBSERVER.try_with(|slot| {
            let Ok(observer) = slot.try_borrow() else {
                return;
            };
            let Some(observer) = observer.as_ref() else {
                return;
            };
            let now = Instant::now();
            let delay_ms = unsafe { GetTickCount() }.wrapping_sub(input.time) as i32;
            let delay = Duration::from_millis(delay_ms.max(0) as u64);
            if delay < RIPPLE_LIFETIME
                && let Some(pressed) = now.checked_sub(delay)
                && let Some(click) = Click::within(observer.bounds, input.pt, button, pressed)
            {
                let _ = observer.clicks.try_send(click);
            }
        });
    }
    unsafe { CallNextHookEx(null_mut(), code, message, info) }
}

struct MouseHook(HHOOK);

impl MouseHook {
    fn install(observer: Observer) -> Option<Self> {
        let module = unsafe { GetModuleHandleW(null()) };
        if module.is_null() {
            return None;
        }
        let handle = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(observe_mouse), module, 0) };
        if handle.is_null() {
            return None;
        }
        OBSERVER.with(|slot| slot.replace(Some(observer)));
        Some(Self(handle))
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        let _ = OBSERVER.try_with(|slot| slot.take());
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

fn observe_clicks(observer: Observer, stop: &OwnedHandle, ready: SyncSender<()>) {
    let Ok(_dpi) = DesktopDpi::enter() else {
        return;
    };
    let mut message = MSG::default();
    unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE) };
    let Some(_hook) = MouseHook::install(observer) else {
        return;
    };
    if ready.try_send(()).is_err() {
        return;
    }
    let handle = stop.as_raw_handle();
    loop {
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(1, &handle, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if result != WAIT_OBJECT_0 + 1 {
            break;
        }
        if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            if message.message == WM_QUIT {
                break;
            }
            unsafe { DispatchMessageW(&message) };
        }
    }
}

#[derive(Default)]
struct Ripples {
    recorded_since: Option<Instant>,
    active: VecDeque<Click>,
}

impl Ripples {
    fn begin_frame(&mut self, recorded_since: Instant, now: Instant) {
        if self.recorded_since != Some(recorded_since) {
            self.active.clear();
            self.recorded_since = Some(recorded_since);
        }
        self.active
            .retain(|click| click.in_segment(recorded_since, now));
    }

    fn add(&mut self, click: Click, recorded_since: Instant, now: Instant) {
        if !click.in_segment(recorded_since, now) {
            return;
        }
        if self.active.len() >= MAX_RIPPLES {
            self.active.pop_front();
        }
        self.active.push_back(click);
    }

    fn paint(&self, frame: &mut RgbaImage, bounds: Rect, now: Instant) {
        if frame.width() == 0 || frame.height() == 0 {
            return;
        }
        for click in &self.active {
            if let Some(age) = now.checked_duration_since(click.pressed) {
                paint_ripple(frame, bounds, click, age);
            }
        }
    }
}

pub(super) struct ClickEffects {
    bounds: Rect,
    pending: Receiver<Click>,
    ripples: Ripples,
    stop: Arc<OwnedHandle>,
    worker: Option<JoinHandle<()>>,
}

impl ClickEffects {
    pub(super) fn start(bounds: Rect) -> Option<Self> {
        if bounds.width == 0 || bounds.height == 0 {
            return None;
        }
        let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
        if handle.is_null() {
            return None;
        }
        let stop = Arc::new(unsafe { OwnedHandle::from_raw_handle(handle) });
        let (clicks, pending) = sync_channel(MAX_PENDING_CLICKS);
        let (ready, installed) = sync_channel(1);
        let worker_stop = stop.clone();
        let worker = thread::Builder::new()
            .name("recording-mouse-effects".into())
            .spawn(move || observe_clicks(Observer { bounds, clicks }, &worker_stop, ready))
            .ok()?;
        let effects = Self {
            bounds,
            pending,
            ripples: Ripples::default(),
            stop,
            worker: Some(worker),
        };
        installed.recv_timeout(HOOK_START_TIMEOUT).ok()?;
        Some(effects)
    }

    pub(super) fn paint(&mut self, frame: &mut RgbaImage, recorded_since: Instant, now: Instant) {
        self.ripples.begin_frame(recorded_since, now);
        for _ in 0..MAX_PENDING_CLICKS {
            let Ok(click) = self.pending.try_recv() else {
                break;
            };
            self.ripples.add(click, recorded_since, now);
        }
        self.ripples.paint(frame, self.bounds, now);
    }
}

impl Drop for ClickEffects {
    fn drop(&mut self) {
        unsafe { SetEvent(self.stop.as_raw_handle()) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn scaled_coordinate(pixel: u32, source: u32, target: u32) -> f32 {
    (u64::from(pixel) * u64::from(target) / u64::from(source)) as f32
}

fn tint(pixel: &mut Rgba<u8>, color: [u8; 3], opacity: f32) {
    for (channel, tone) in pixel.0.iter_mut().zip(color) {
        let current = f32::from(*channel);
        *channel = (current + (f32::from(tone) - current) * opacity).round() as u8;
    }
}

fn paint_ripple(frame: &mut RgbaImage, bounds: Rect, click: &Click, age: Duration) {
    let progress = (age.as_secs_f32() / RIPPLE_LIFETIME.as_secs_f32()).clamp(0.0, 1.0);
    let remaining = 1.0 - progress;
    let opacity = remaining * (0.5 + 0.5 * remaining);
    let side = frame.width().min(frame.height()) as f32;
    let scale = (side / 720.0).clamp(0.82, 1.5);
    let outer = (25.0 * scale).min(side * 0.46);
    let radius = outer * (0.29 + 0.71 * (1.0 - remaining * remaining));
    let stroke = (2.0 * scale).min(outer * 0.32).max(0.35);
    let dot = (3.0 * scale).min(outer * 0.33).max(0.55);
    let halo = (1.25 * scale).max(0.7);
    let margin = radius + stroke + halo + 1.0;
    let center_x = scaled_coordinate(click.column, bounds.width, frame.width());
    let center_y = scaled_coordinate(click.row, bounds.height, frame.height());
    let left = (center_x - margin).floor().max(0.0) as u32;
    let top = (center_y - margin).floor().max(0.0) as u32;
    let right = ((center_x + margin).ceil() as u32).min(frame.width() - 1);
    let bottom = ((center_y + margin).ceil() as u32).min(frame.height() - 1);
    let (ring_color, dot_color) = click.button.colors();

    for row in top..=bottom {
        for column in left..=right {
            let offset_x = column as f32 - center_x;
            let offset_y = row as f32 - center_y;
            let distance = (offset_x * offset_x + offset_y * offset_y).sqrt();
            let edge = (distance - radius).abs();
            let ring = (stroke + 0.65 - edge).clamp(0.0, 1.0);
            let outline = (stroke + halo + 0.65 - edge).clamp(0.0, 1.0);
            let fill = (radius + 0.5 - distance).clamp(0.0, 1.0);
            let center = (dot + 0.5 - distance).clamp(0.0, 1.0);
            if outline > 0.0 || fill > 0.0 || center > 0.0 {
                let pixel = frame.get_pixel_mut(column, row);
                tint(pixel, [19, 12, 31], outline * (1.0 - ring) * opacity * 0.62);
                tint(
                    pixel,
                    ring_color,
                    (ring * 0.92 + fill * 0.13).min(1.0) * opacity,
                );
                tint(pixel, dot_color, center * opacity * 0.95);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: Rgba<u8> = Rgba([24, 24, 24, 217]);

    fn canvas() -> (Rect, RgbaImage) {
        let bounds = Rect {
            x: -300,
            y: 50,
            width: 128,
            height: 128,
        };
        (
            bounds,
            RgbaImage::from_pixel(bounds.width, bounds.height, BASE),
        )
    }

    #[test]
    fn ripple_expands_around_the_press_and_fades_out() {
        let (bounds, original) = canvas();
        let pressed = Instant::now();
        let mut ripples = Ripples::default();
        ripples.begin_frame(pressed, pressed);
        let click =
            Click::within(bounds, POINT { x: -236, y: 114 }, Button::Left, pressed).unwrap();
        ripples.add(click, pressed, pressed);

        let mut initial = original.clone();
        ripples.paint(&mut initial, bounds, pressed);
        let later_at = pressed + Duration::from_millis(290);
        let mut later = original.clone();
        ripples.paint(&mut later, bounds, later_at);
        assert_ne!(initial.get_pixel(64, 64), &BASE);
        assert!(initial.get_pixel(64, 64)[2] > later.get_pixel(64, 64)[2]);
        assert_eq!(initial.get_pixel(82, 64), &BASE);
        assert_ne!(later.get_pixel(82, 64), &BASE);
        assert_eq!(later.get_pixel(64, 64)[3], BASE[3]);

        let expired = pressed + RIPPLE_LIFETIME;
        ripples.begin_frame(pressed, expired);
        let mut finished = original.clone();
        ripples.paint(&mut finished, bounds, expired);
        assert!(ripples.active.is_empty());
        assert_eq!(finished, original);
    }

    #[test]
    fn the_three_buttons_use_distinct_colors() {
        let (bounds, original) = canvas();
        let pressed = Instant::now();
        let color_at_press = |button| {
            let click = Click::within(bounds, POINT { x: -236, y: 114 }, button, pressed).unwrap();
            let mut rendered = original.clone();
            paint_ripple(&mut rendered, bounds, &click, Duration::ZERO);
            *rendered.get_pixel(64, 64)
        };
        let left = color_at_press(Button::Left);
        let right = color_at_press(Button::Right);
        let middle = color_at_press(Button::Middle);
        assert!(left[2] > left[1] && left[1] > left[0]);
        assert!(right[0] > right[1] && right[1] > right[2]);
        assert!(middle[1] > middle[2] && middle[2] > middle[0]);
    }

    #[test]
    fn scales_and_clips_at_the_edges_of_a_tiny_output() {
        let bounds = Rect {
            x: -1_900,
            y: -1_300,
            width: 300,
            height: 200,
        };
        let pressed = Instant::now();
        let click = |x, y| Click::within(bounds, POINT { x, y }, Button::Right, pressed);
        assert!(click(-1_901, -1_101).is_none());
        assert!(click(-1_600, -1_101).is_none());
        assert!(click(-1_601, -1_100).is_none());

        let mut frame = RgbaImage::from_pixel(30, 20, BASE);
        paint_ripple(
            &mut frame,
            bounds,
            &click(-1_601, -1_101).unwrap(),
            Duration::ZERO,
        );
        assert_ne!(frame.get_pixel(29, 19), &BASE);
        assert_eq!(frame.get_pixel(0, 0), &BASE);
        paint_ripple(
            &mut frame,
            bounds,
            &click(-1_900, -1_300).unwrap(),
            Duration::ZERO,
        );
        assert_ne!(frame.get_pixel(0, 0), &BASE);
    }

    #[test]
    fn resumed_frames_discard_both_active_and_queued_clicks_from_the_pause() {
        let (bounds, mut frame) = canvas();
        let started = Instant::now();
        let paused = started + Duration::from_millis(90);
        let resumed = started + Duration::from_millis(180);
        let frame_at = resumed + Duration::from_millis(10);
        let click = |x, y, at| Click::within(bounds, POINT { x, y }, Button::Middle, at).unwrap();
        let mut ripples = Ripples::default();
        ripples.begin_frame(started, started);
        ripples.add(click(-268, 82, started), started, started);
        ripples.begin_frame(resumed, frame_at);
        ripples.add(click(-236, 114, paused), resumed, frame_at);
        ripples.add(click(-204, 146, resumed), resumed, frame_at);
        ripples.paint(&mut frame, bounds, frame_at);

        assert_eq!(frame.get_pixel(32, 32), &BASE);
        assert_eq!(frame.get_pixel(64, 64), &BASE);
        assert_ne!(frame.get_pixel(96, 96), &BASE);
    }

    #[test]
    fn caps_the_active_queue_and_does_not_draw_after_the_sample_time() {
        let (bounds, mut frame) = canvas();
        let started = Instant::now();
        let target = POINT { x: -236, y: 114 };
        let mut ripples = Ripples::default();
        ripples.begin_frame(started, started);
        for index in 0..=MAX_RIPPLES {
            let pressed = started + Duration::from_millis(index as u64 + 1);
            let click = Click::within(bounds, target, Button::Left, pressed).unwrap();
            ripples.add(click, started, started);
        }
        assert_eq!(ripples.active.len(), MAX_RIPPLES);
        assert_eq!(
            ripples.active.front().unwrap().pressed,
            started + Duration::from_millis(2)
        );
        ripples.paint(&mut frame, bounds, started);
        assert_eq!(frame.get_pixel(64, 64), &BASE);
    }
}
