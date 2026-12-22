use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use windows_sys::Win32::{
    Foundation::POINT,
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
        WindowsAndMessaging::{GetPhysicalCursorPos, GetSystemMetrics, SM_SWAPBUTTON},
    },
};

use super::{CaptureManager, CapturePurpose, Phase, edit_active, registry};
use crate::toolbox_error::CommandError;

const SELECTION_CHANGED: &str = "toolbox-capture-selection";
const POINTER_INTERVAL: Duration = Duration::from_millis(16);
const DRAG_THRESHOLD_CSS: f64 = 3.0;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Point {
    x: i32,
    y: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TrackSelectionRequest {
    session_id: String,
    expected_revision: u64,
    start: Point,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct DragSample {
    start: Point,
    point: Point,
    dragged: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectionEvent<'a> {
    session_id: &'a str,
    revision: u64,
    drag: Option<DragSample>,
}

struct SelectionTracker<'a> {
    app: &'a AppHandle,
    request: &'a TrackSelectionRequest,
    drag_threshold: f64,
}

impl<'a> SelectionTracker<'a> {
    fn start(
        app: &'a AppHandle,
        label: &str,
        request: &'a TrackSelectionRequest,
    ) -> Result<Self, CommandError> {
        let manager = app.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = edit_active(&mut registered, &request.session_id)?;
        let monitor = active.overlay_monitor(label)?;
        let bounds = monitor.bounds_px;
        let drag_threshold = monitor.scale_factor * DRAG_THRESHOLD_CSS;
        active.expect(Phase::Selecting, request.expected_revision)?;
        if active.snapshot.purpose == CapturePurpose::Recording
            || active.snapshot.monitors.len() < 2
        {
            return Err(CommandError::invalid("当前截图会话无法跨屏框选。"));
        }
        let start = &request.start;
        if start.x < bounds.x
            || start.y < bounds.y
            || i64::from(start.x) > bounds.right()
            || i64::from(start.y) > bounds.bottom()
        {
            return Err(CommandError::invalid("框选起点不在当前显示器内。"));
        }
        if active.tracking_selection {
            return Err(CommandError::busy("正在拖动选区，请先松开鼠标。"));
        }
        active.tracking_selection = true;
        Ok(Self {
            app,
            request,
            drag_threshold,
        })
    }

    fn publish(&self, labels: &[String], drag: Option<DragSample>) {
        let event = SelectionEvent {
            session_id: &self.request.session_id,
            revision: self.request.expected_revision,
            drag,
        };
        for label in labels {
            let _ = self.app.emit_to(label.as_str(), SELECTION_CHANGED, &event);
        }
    }

    fn update(&self, changed: Option<DragSample>) -> Result<(), CommandError> {
        let labels = {
            let manager = self.app.state::<CaptureManager>();
            let mut registered = registry(&manager)?;
            let active = edit_active(&mut registered, &self.request.session_id)?;
            active.expect(Phase::Selecting, self.request.expected_revision)?;
            if let Some(error) = active.timeout(Instant::now()) {
                return Err(error);
            }
            changed.map(|_| active.overlay_labels.clone())
        };
        if let Some(labels) = labels {
            self.publish(&labels, changed);
        }
        Ok(())
    }
}

impl Drop for SelectionTracker<'_> {
    fn drop(&mut self) {
        let manager = self.app.state::<CaptureManager>();
        let labels = registry(&manager).ok().and_then(|mut registered| {
            let active = edit_active(&mut registered, &self.request.session_id).ok()?;
            (active.snapshot.state == Phase::Selecting
                && active.snapshot.revision == self.request.expected_revision)
                .then(|| active.overlay_labels.clone())
        });
        // Queue the clear while this drag still owns the tracker slot.
        if let Some(labels) = labels {
            self.publish(&labels, None);
        }
        if let Ok(mut registered) = registry(&manager)
            && let Ok(active) = edit_active(&mut registered, &self.request.session_id)
        {
            active.tracking_selection = false;
        }
    }
}

#[tauri::command]
pub(crate) async fn capture_track_selection(
    window: WebviewWindow,
    request: TrackSelectionRequest,
) -> Result<DragSample, CommandError> {
    let tracker = SelectionTracker::start(window.app_handle(), window.label(), &request)?;
    let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
        VK_LBUTTON
    } else {
        VK_RBUTTON
    };
    let start = request.start;
    let mut dragged = false;
    let mut previous = None;
    loop {
        let pressed = unsafe { GetAsyncKeyState(i32::from(button)) } < 0;
        let mut cursor = POINT::default();
        if unsafe { GetPhysicalCursorPos(&mut cursor) } == 0 {
            return Err(CommandError::io("无法读取鼠标位置，请重新框选。"));
        }
        let point = Point {
            x: cursor.x,
            y: cursor.y,
        };
        let dx = f64::from(start.x.abs_diff(point.x));
        let dy = f64::from(start.y.abs_diff(point.y));
        dragged |= dx.hypot(dy) >= tracker.drag_threshold;
        let drag = DragSample {
            start,
            point,
            dragged,
        };
        tracker.update((previous != Some(drag)).then_some(drag))?;
        if !pressed {
            return Ok(drag);
        }
        previous = Some(drag);
        tokio::time::sleep(POINTER_INTERVAL).await;
    }
}
