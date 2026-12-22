mod frame;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use image::RgbaImage;
use tauri::{AppHandle, Manager, WebviewWindow};
use windows_sys::Win32::Foundation::HWND;

use crate::image_tools::release_image_owners;

use super::{
    CaptureManager, CapturePurpose, CaptureSession, CaptureSnapshot, CommandError, Display, End,
    INTERACTION_TIMEOUT, Phase, Rect, check_serial, desktop, edit_active, end_session, longshot,
    no_session, publish, registry, store_image, verify_display, with_main,
};

const CONTROL_WIDTH: u32 = 440;
const CONTROL_HEIGHT: u32 = 124;
const CONTROL_GAP: u32 = 6;
const RECORDING_PREVIEW_WIDTH: u32 = 850;
const RECORDING_PREVIEW_HEIGHT: u32 = 590;
const RECORDING_PREVIEW_MARGIN: u32 = 24;
const MAP_WIDTH: u32 = 220;
const MAP_MIN_WIDTH: u32 = 145;
const MAP_HEIGHT: u32 = 540;
const MAP_STRIP_HEIGHT: u32 = 218;
const MAP_MIN_HEIGHT: u32 = 170;

struct Target {
    serial: u64,
    owner_index: usize,
    owner: String,
    selection: Rect,
    displays: Vec<Display>,
    restore_bounds: Rect,
    restore_focus_index: usize,
    exclusion: bool,
    id: String,
    cancelled: AtomicBool,
}

#[derive(Clone)]
pub(super) struct LiveSelection(Arc<Target>);

impl LiveSelection {
    pub(super) fn size(&self) -> (u32, u32) {
        let bounds = self.bounds();
        (bounds.width, bounds.height)
    }

    pub(super) fn bounds(&self) -> Rect {
        self.0.selection
    }

    pub(super) fn id(&self) -> &str {
        &self.0.id
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Acquire)
    }

    pub(super) fn sample(&self) -> Result<RgbaImage, CommandError> {
        self.sample_with_cursor(false)
    }

    pub(super) fn sample_with_cursor(&self, show_cursor: bool) -> Result<RgbaImage, CommandError> {
        if self.is_cancelled() {
            return Err(no_session());
        }
        verify_display(&self.0.displays)?;
        let frame = desktop::sample_region(self.bounds(), &self.0.displays, show_cursor)?;
        if self.is_cancelled() {
            return Err(no_session());
        }
        Ok(frame)
    }

    pub(super) fn clear_frame(&self, app: &AppHandle) {
        let manager = app.state::<CaptureManager>();
        let Ok(mut registered) = registry(&manager) else {
            return;
        };
        let frame = check_serial(&mut registered, self.0.serial)
            .and_then(|active| lease(active, &self.0.owner, self))
            .ok()
            .and_then(|lease| lease.frame.take());
        drop(registered);
        drop(frame);
    }
}

pub(super) struct Lease {
    pub(super) selection: LiveSelection,
    pub(super) longshot: Option<Arc<longshot::ActiveLongshot>>,
    frame: Option<frame::SelectionFrame>,
}

impl Lease {
    fn contains(&self, selection: &LiveSelection) -> bool {
        Arc::ptr_eq(&self.selection.0, &selection.0)
    }

    pub(super) fn owns(&self, label: &str) -> bool {
        self.selection.0.owner == label
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.selection.0.cancelled.store(true, Ordering::Release);
    }
}

struct Overlay {
    window: WebviewWindow,
    handle: HWND,
}

fn overlays(app: &AppHandle, active: &CaptureSession) -> Result<Vec<Overlay>, CommandError> {
    active
        .overlay_labels
        .iter()
        .map(|label| {
            let window = app.get_webview_window(label).ok_or_else(no_session)?;
            let handle = window.hwnd().map_err(|_| no_session())?.0;
            Ok(Overlay { window, handle })
        })
        .collect()
}

fn position_recording_control(
    preferred: (Rect, u32),
    others: impl IntoIterator<Item = (Rect, u32)>,
    frame: Rect,
) -> Rect {
    let positions = |(area, dpi): (Rect, u32)| {
        let scale = |length| (length * dpi + 48) / 96;
        let width = scale(CONTROL_WIDTH).min(area.width);
        let height = scale(CONTROL_HEIGHT).min(area.height);
        let gap = i64::from(scale(CONTROL_GAP));
        let left = i64::from(frame.x);
        let top = i64::from(frame.y);
        let place = |left: i64, top: i64| Rect {
            x: left.clamp(i64::from(area.x), area.right() - i64::from(width)) as i32,
            y: top.clamp(i64::from(area.y), area.bottom() - i64::from(height)) as i32,
            width,
            height,
        };
        [
            place(left, frame.bottom() + gap),
            place(left, top - i64::from(height) - gap),
            place(frame.right() + gap, top),
            place(left - i64::from(width) - gap, top),
        ]
    };
    let preferred = positions(preferred);
    preferred
        .into_iter()
        .chain(others.into_iter().flat_map(positions))
        .find(|bounds| bounds.intersection(frame).is_none())
        .unwrap_or(preferred[0])
}

fn position_recording_preview(area: Rect, dpi: u32) -> Rect {
    let scale = |length: u32| (length * dpi + 48) / 96;
    let margin = scale(RECORDING_PREVIEW_MARGIN);
    let fit = |desired: u32, available: u32| {
        scale(desired).min(available - 2 * margin.min(available / 8))
    };
    let width = fit(RECORDING_PREVIEW_WIDTH, area.width);
    let height = fit(RECORDING_PREVIEW_HEIGHT, area.height);
    Rect {
        x: area.x + ((area.width - width) / 2) as i32,
        y: area.y + ((area.height - height) / 2) as i32,
        width,
        height,
    }
}

struct MapDock {
    area: Rect,
    frame: Rect,
    dpi: u32,
}

impl MapDock {
    fn new((area, dpi): (Rect, u32), frame: Rect) -> Self {
        Self { area, frame, dpi }
    }

    fn scale(&self, length: u32) -> u32 {
        (length * self.dpi + 48) / 96
    }

    fn place(&self, left: i64, top: i64, width: u32, height: u32) -> Rect {
        Rect {
            x: left.clamp(i64::from(self.area.x), self.area.right() - i64::from(width)) as i32,
            y: top.clamp(
                i64::from(self.area.y),
                self.area.bottom() - i64::from(height),
            ) as i32,
            width,
            height,
        }
    }

    fn beside(&self, right: bool) -> Option<Rect> {
        let gap = i64::from(self.scale(CONTROL_GAP));
        let area_left = i64::from(self.area.x);
        let area_right = self.area.right();
        let (edge, room) = if right {
            let edge = (self.frame.right() + gap).max(area_left);
            (edge, area_right - edge)
        } else {
            let edge = (i64::from(self.frame.x) - gap).min(area_right);
            (edge, edge - area_left)
        };
        let width = u32::try_from(room).ok()?.min(self.scale(MAP_WIDTH));
        let height = self.area.height.min(self.scale(MAP_HEIGHT));
        if width < self.scale(MAP_MIN_WIDTH) || height < self.scale(MAP_MIN_HEIGHT) {
            return None;
        }
        let left = if right { edge } else { edge - i64::from(width) };
        Some(self.place(left, i64::from(self.frame.y), width, height))
    }

    fn horizontal(&self, below: bool) -> Option<Rect> {
        let gap = i64::from(self.scale(CONTROL_GAP));
        let area_top = i64::from(self.area.y);
        let area_bottom = self.area.bottom();
        let (edge, room) = if below {
            let edge = (self.frame.bottom() + gap).max(area_top);
            (edge, area_bottom - edge)
        } else {
            let edge = (i64::from(self.frame.y) - gap).min(area_bottom);
            (edge, edge - area_top)
        };
        let width = self.area.width.min(self.scale(CONTROL_WIDTH));
        let height = u32::try_from(room).ok()?.min(self.scale(MAP_STRIP_HEIGHT));
        if width < self.scale(MAP_MIN_WIDTH) || height < self.scale(MAP_MIN_HEIGHT) {
            return None;
        }
        let top = if below {
            edge
        } else {
            edge - i64::from(height)
        };
        Some(self.place(i64::from(self.frame.x), top, width, height))
    }

    fn standalone(&self) -> Rect {
        let width = self.area.width.min(self.scale(MAP_WIDTH));
        let height = self.area.height.min(self.scale(MAP_HEIGHT));
        self.place(self.frame.right(), i64::from(self.frame.y), width, height)
    }

    fn preferred(&self) -> Option<Rect> {
        self.beside(true)
            .or_else(|| self.beside(false))
            .or_else(|| self.horizontal(true))
    }
}

fn position_longshot_control(
    preferred: (Rect, u32),
    others: impl IntoIterator<Item = (Rect, u32)>,
    frame: Rect,
) -> Rect {
    let dock = MapDock::new(preferred, frame);
    if let Some(bounds) = dock.preferred() {
        return bounds;
    }
    for display in others {
        let alternate = MapDock::new(display, frame);
        if alternate.area.intersection(frame).is_none() {
            return alternate.standalone();
        }
        if let Some(bounds) = alternate
            .preferred()
            .or_else(|| alternate.horizontal(false))
        {
            return bounds;
        }
    }
    dock.horizontal(false).unwrap_or_else(|| dock.standalone())
}

fn restore_overlays(
    windows: &[Overlay],
    target: &Target,
    excluded: bool,
) -> Result<(), CommandError> {
    let owner = &windows[target.owner_index];
    desktop::set_visibility(owner.handle, false)?;
    if excluded {
        desktop::exclude_control(owner.handle, false)?;
    }
    desktop::position_selection(&owner.window, target.restore_bounds)?;
    for (index, overlay) in windows.iter().enumerate() {
        if index != target.restore_focus_index {
            desktop::present_overlay(&overlay.window, false)?;
        }
    }
    let focused = &windows[target.restore_focus_index].window;
    desktop::raise_overlay(focused)?;
    desktop::present_overlay(focused, true)
}

pub(super) async fn enter_recording(
    window: &WebviewWindow,
    session_id: &str,
    expected_revision: u64,
) -> Result<LiveSelection, CommandError> {
    enter_mode(window, session_id, expected_revision, LiveMode::Recording).await
}

pub(super) async fn enter_longshot(
    window: &WebviewWindow,
    session_id: &str,
    expected_revision: u64,
) -> Result<LiveSelection, CommandError> {
    enter_mode(window, session_id, expected_revision, LiveMode::Longshot).await
}

enum LiveMode {
    Recording,
    Longshot,
}

async fn enter_mode(
    window: &WebviewWindow,
    session_id: &str,
    expected_revision: u64,
    mode: LiveMode,
) -> Result<LiveSelection, CommandError> {
    let label = window.label().to_owned();
    let session_id = session_id.to_owned();
    with_main(window.app_handle(), move |app| {
        let manager = app.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = edit_active(&mut registered, &session_id)?;
        let direct_recording = matches!(mode, LiveMode::Recording)
            && active.snapshot.purpose == CapturePurpose::Recording;
        active.expect(
            if direct_recording {
                Phase::Selecting
            } else {
                Phase::Editing
            },
            expected_revision,
        )?;
        let owner_index = active
            .overlay_labels
            .iter()
            .position(|owner| owner == &label)
            .ok_or_else(|| CommandError::denied("此窗口不属于当前截图选区。"))?;
        if let Some(error) = active.timeout(Instant::now()) {
            return Err(error);
        }
        let selection = active.snapshot.selection.ok_or_else(no_session)?;
        let displays = active
            .frozen
            .as_ref()
            .ok_or_else(no_session)?
            .displays
            .clone();
        verify_display(&displays)?;
        desktop::selection_valid(selection, &displays)?;
        if direct_recording
            && displays[owner_index].bounds.intersection(selection) != Some(selection)
        {
            return Err(CommandError::invalid("请在同一显示器内框选录屏区域。"));
        }
        let windows = overlays(app, active)?;
        let frame_bounds = frame::Geometry::around(selection).outer;
        let work_area = |display: &Display| (display.work_area, display.dpi);
        let preferred = work_area(&displays[owner_index]);
        let others = displays
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != owner_index)
            .map(|(_, display)| work_area(display));
        let bounds = match mode {
            LiveMode::Recording => position_recording_control(preferred, others, frame_bounds),
            LiveMode::Longshot => position_longshot_control(preferred, others, frame_bounds),
        };
        let exclusion = bounds.intersection(selection).is_some();
        let editor_index = active.editor_index();
        let restore_bounds = if editor_index == Some(owner_index) {
            active
                .snapshot
                .editor_bounds_px
                .unwrap_or(displays[owner_index].bounds)
        } else {
            displays[owner_index].bounds
        };
        let target = Target {
            serial: active.serial,
            owner_index,
            owner: label,
            selection,
            displays,
            restore_bounds,
            restore_focus_index: editor_index.unwrap_or(owner_index),
            exclusion,
            id: format!("{}-{expected_revision}", active.snapshot.session_id),
            cancelled: AtomicBool::new(false),
        };
        let owner = &windows[owner_index];
        let mut excluded = false;
        let shown = (|| {
            for overlay in &windows {
                desktop::set_visibility(overlay.handle, false)?;
            }
            if exclusion {
                if matches!(mode, LiveMode::Recording) && !frame::supports_capture_exclusion() {
                    return Err(CommandError::unavailable(
                        "Windows 无法将录屏控制条排除出画面，请缩小选区，为控制条留出空间。",
                    ));
                }
                desktop::exclude_control(owner.handle, true)?;
                excluded = true;
            }
            desktop::position_selection(&owner.window, bounds)?;
            desktop::present_control(owner.handle)?;
            match mode {
                LiveMode::Recording => frame::SelectionFrame::show_recording(
                    app,
                    owner.handle,
                    selection,
                    target.displays[owner_index].bounds,
                    target.displays.iter().map(|display| display.bounds),
                ),
                LiveMode::Longshot => frame::SelectionFrame::show(app, owner.handle, selection),
            }
        })();
        let frame = match shown {
            Ok(frame) => frame,
            Err(error) => {
                if let Err(recovery) = restore_overlays(&windows, &target, excluded) {
                    drop(registered);
                    let _ = end_session(app, target.serial, |_| Ok(End::Fail(recovery)));
                }
                return Err(error);
            }
        };
        let selection = LiveSelection(Arc::new(target));
        active.live = Some(Lease {
            selection: selection.clone(),
            longshot: None,
            frame: Some(frame),
        });
        active.deadline = Instant::now() + INTERACTION_TIMEOUT;
        Ok(selection)
    })
    .await
}

fn lease<'a>(
    active: &'a mut CaptureSession,
    label: &str,
    selection: &LiveSelection,
) -> Result<&'a mut Lease, CommandError> {
    let live = active.live.as_mut().ok_or_else(no_session)?;
    if !live.owns(label) {
        return Err(CommandError::denied("此窗口不属于当前采集会话。"));
    }
    if !live.contains(selection) {
        return Err(no_session());
    }
    Ok(live)
}

pub(super) async fn show_recording_preview(
    window: &WebviewWindow,
    selection: &LiveSelection,
) -> Result<(), CommandError> {
    let label = window.label().to_owned();
    let selection = selection.clone();
    with_main(window.app_handle(), move |app| {
        let target = &selection.0;
        let manager = app.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = check_serial(&mut registered, target.serial)?;
        let live = lease(active, &label, &selection)?;
        if live.frame.is_some() || live.longshot.is_some() {
            return Err(CommandError::busy("请等录屏结束后再打开预览。"));
        }
        if let Some(error) = active.timeout(Instant::now()) {
            return Err(error);
        }
        verify_display(&target.displays)?;
        let owner = app.get_webview_window(&label).ok_or_else(no_session)?;
        let display = &target.displays[target.owner_index];
        let bounds = position_recording_preview(display.work_area, display.dpi);
        desktop::position_selection(&owner, bounds)?;
        desktop::present_overlay(&owner, true)?;
        desktop::repaint_selection(&owner);
        Ok(())
    })
    .await
}

pub(super) fn install_longshot(
    window: &WebviewWindow,
    selection: &LiveSelection,
    shot: longshot::Longshot,
) -> Result<(), CommandError> {
    let manager = window.state::<CaptureManager>();
    let mut registered = registry(&manager)?;
    let active = check_serial(&mut registered, selection.0.serial)?;
    let live = lease(active, window.label(), selection)?;
    live.longshot = Some(Arc::new(longshot::ActiveLongshot::new(shot)));
    Ok(())
}

pub(super) async fn leave(
    window: &WebviewWindow,
    selection: &LiveSelection,
    image: Option<RgbaImage>,
) -> Result<CaptureSnapshot, CommandError> {
    let label = window.label().to_owned();
    let selection = selection.clone();
    with_main(window.app_handle(), move |app| {
        let target = &selection.0;
        let manager = app.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = check_serial(&mut registered, target.serial)?;
        lease(active, &label, &selection)?;
        verify_display(&target.displays)?;
        let windows = overlays(app, active)?;
        let image = image
            .map(|image| store_image(app, image, &active.overlay_labels))
            .transpose()?;
        active.live = None;
        if let Err(error) = restore_overlays(&windows, target, target.exclusion) {
            drop(registered);
            let _ = end_session(app, target.serial, |_| Ok(End::Fail(error.clone())));
            return Err(error);
        }
        if let Some(image) = image
            && let Some(previous) = active.snapshot.image.replace(image)
        {
            release_image_owners(app, &previous, &active.overlay_labels);
        }
        active.deadline = Instant::now() + INTERACTION_TIMEOUT;
        active.snapshot.revision += 1;
        let snapshot = active.snapshot.clone();
        let labels = active.overlay_labels.clone();
        drop(registered);
        publish(app, &snapshot, &labels);
        Ok(snapshot)
    })
    .await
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
    fn map_prefers_the_right_and_narrows_for_mixed_dpi() {
        let work = rect(-1600, -200, 1600, 1000);
        let frame = rect(-1150, 500, 910, 288);
        let dock = position_longshot_control((work, 144), [], frame);
        assert_eq!(dock, rect(-231, -10, 231, 810));
        assert!(dock.intersection(frame).is_none());
    }

    #[test]
    fn map_falls_back_from_the_left_to_a_sufficiently_tall_strip() {
        let work = rect(0, 0, 1200, 900);
        let frame = rect(250, 40, 900, 640);
        let dock = position_longshot_control((work, 96), [], frame);
        assert_eq!(dock, rect(24, 40, 220, 540));

        let frame = rect(50, 40, 1100, 640);
        let dock = position_longshot_control((work, 96), [], frame);
        assert_eq!(dock, rect(50, 686, 440, 214));
    }

    #[test]
    fn map_uses_another_monitor_before_overlapping_a_full_screen_selection() {
        let work = rect(0, 0, 1600, 900);
        let second = rect(1600, 0, 1920, 1080);
        let frame = frame::Geometry::around(work).outer;
        let dock = position_longshot_control((work, 96), [(second, 120)], frame);
        assert_eq!(dock, rect(1611, 0, 275, 675));
        assert!(dock.intersection(frame).is_none());

        let dock = position_longshot_control((work, 96), [], frame);
        assert_eq!(dock, rect(1380, 0, 220, 540));
        assert_eq!(dock.intersection(work), Some(dock));
    }

    #[test]
    fn recording_controls_stay_outside_the_frame_when_space_is_available() {
        let work = rect(0, 0, 1600, 900);
        let frame = frame::Geometry::around(rect(100, 200, 1100, 571)).outer;
        let dock = position_recording_control((work, 144), [], frame);
        assert_eq!(dock, rect(97, 2, 660, 186));
        assert!(dock.intersection(frame).is_none());

        let second = rect(-1600, 0, 1600, 1000);
        let frame = frame::Geometry::around(work).outer;
        let dock = position_recording_control((work, 96), [(second, 120)], frame);
        assert!(dock.intersection(frame).is_none());
        assert_eq!(dock.intersection(second), Some(dock));
    }

    #[test]
    fn recording_preview_centers_on_a_scaled_negative_origin_work_area() {
        let work = rect(-1920, -150, 1920, 1040);
        let preview = position_recording_preview(work, 144);
        assert_eq!(preview, rect(-1598, -73, 1275, 885));
        assert_eq!(preview.intersection(work), Some(preview));
    }

    #[test]
    fn recording_preview_keeps_margins_when_the_work_area_is_small() {
        let work = rect(50, 30, 800, 600);
        assert_eq!(
            position_recording_preview(work, 192),
            rect(98, 78, 704, 504)
        );

        let tiny = rect(-30, 20, 80, 36);
        assert_eq!(position_recording_preview(tiny, 192), rect(-20, 24, 60, 28));
    }
}
