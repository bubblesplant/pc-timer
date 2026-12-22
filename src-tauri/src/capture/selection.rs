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

use super::{CaptureManager, CapturePurpose, Phase, Rect, edit_active, registry};
use crate::toolbox_error::CommandError;

const SELECTION_CHANGED: &str = "toolbox-capture-selection";
const POINTER_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Deserialize)]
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

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectionEvent<'a> {
    session_id: &'a str,
    revision: u64,
    selection: Option<Rect>,
}

struct SelectionTracker<'a> {
    app: &'a AppHandle,
    request: &'a TrackSelectionRequest,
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
        let bounds = active.overlay_monitor(label)?.bounds_px;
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
        Ok(Self { app, request })
    }

    fn publish(&self, labels: &[String], selection: Option<Rect>) {
        let event = SelectionEvent {
            session_id: &self.request.session_id,
            revision: self.request.expected_revision,
            selection,
        };
        for label in labels {
            let _ = self.app.emit_to(label.as_str(), SELECTION_CHANGED, &event);
        }
    }

    fn update(&self, changed: Option<Rect>) -> Result<(), CommandError> {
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
) -> Result<Rect, CommandError> {
    let tracker = SelectionTracker::start(window.app_handle(), window.label(), &request)?;
    let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
        VK_LBUTTON
    } else {
        VK_RBUTTON
    };
    let mut previous = None;
    loop {
        let pressed = unsafe { GetAsyncKeyState(i32::from(button)) } < 0;
        let mut cursor = POINT::default();
        if unsafe { GetPhysicalCursorPos(&mut cursor) } == 0 {
            return Err(CommandError::io("无法读取鼠标位置，请重新框选。"));
        }
        let selection = Rect {
            x: request.start.x.min(cursor.x),
            y: request.start.y.min(cursor.y),
            width: request.start.x.abs_diff(cursor.x),
            height: request.start.y.abs_diff(cursor.y),
        };
        tracker.update((previous != Some(selection)).then_some(selection))?;
        if !pressed {
            return Ok(selection);
        }
        previous = Some(selection);
        tokio::time::sleep(POINTER_INTERVAL).await;
    }
}
