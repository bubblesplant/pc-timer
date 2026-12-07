mod alignment;
mod preview;
#[cfg(test)]
mod scroll_tests;
mod tracking;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, TryLockError};

use image::{RgbaImage, imageops};
use serde::{Deserialize, Serialize};
use tauri::{Manager, WebviewWindow, async_runtime, ipc::Response};

use super::{
    CaptureManager, CaptureSnapshot, CommandError, MAX_CONCURRENT_PREVIEWS, MAX_IMAGE_PIXELS,
    MAX_IMAGE_SIDE, PreviewPermit,
    live::{self, LiveSelection},
    no_session, registry,
};
use tracking::{Alignment, Scanlines, Tracker};

const MIN_SCROLL_LENGTH: u32 = 24;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Axis {
    Vertical,
    Horizontal,
}

impl Axis {
    fn orient<T>(self, horizontal: T, vertical: T) -> (T, T) {
        match self {
            Self::Vertical => (horizontal, vertical),
            Self::Horizontal => (vertical, horizontal),
        }
    }

    fn tail(self, frame: &RgbaImage, length: u32) -> RgbaImage {
        let (cross, full_length) = self.orient(frame.width(), frame.height());
        let (left, top) = self.orient(0, full_length - length);
        let (width, height) = self.orient(cross, length);
        imageops::crop_imm(frame, left, top, width, height).to_image()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Match {
    Initial,
    Added,
    Unchanged,
    Unmatched,
    Limit,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LongshotSnapshot {
    longshot_id: String,
    revision: u64,
    sections: usize,
    width_px: u32,
    height_px: u32,
    viewport_offset_px: Option<u32>,
    #[serde(rename = "match")]
    alignment: Match,
}

struct Stitch {
    axis: Axis,
    width: u32,
    height: u32,
    tracking: Tracker,
    chunks: Vec<Arc<RgbaImage>>,
    viewport_offset: Option<u32>,
}

impl Stitch {
    fn new(axis: Axis, frame: RgbaImage) -> Self {
        let tracking = Tracker::new(Scanlines::read(axis, &frame));
        Self {
            axis,
            width: frame.width(),
            height: frame.height(),
            tracking,
            chunks: vec![Arc::new(frame)],
            viewport_offset: Some(0),
        }
    }

    fn append(&mut self, frame: &RgbaImage) -> Match {
        self.viewport_offset = None;
        if frame.dimensions() != self.chunks[0].dimensions() {
            return Match::Unmatched;
        }
        let current = Scanlines::read(self.axis, frame);
        let shift = match self.tracking.align(&current) {
            Alignment::Existing(offset) => {
                self.viewport_offset = Some(offset);
                return Match::Unchanged;
            }
            Alignment::Unmatched => return Match::Unmatched,
            Alignment::Forward(shift) => shift,
        };
        let (extra_width, extra_height) = self.axis.orient(0, shift);
        let width = self.width + extra_width;
        let height = self.height + extra_height;
        if width > MAX_IMAGE_SIDE
            || height > MAX_IMAGE_SIDE
            || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
        {
            return Match::Limit;
        }
        self.chunks.push(Arc::new(self.axis.tail(frame, shift)));
        self.tracking.extend(current, shift);
        self.width = width;
        self.height = height;
        self.viewport_offset = Some(self.tracking.frontier());
        Match::Added
    }

    fn render(&self) -> RgbaImage {
        let mut image = RgbaImage::new(self.width, self.height);
        let mut offset = 0_u32;
        for chunk in &self.chunks {
            let (left, top) = self.axis.orient(0, i64::from(offset));
            imageops::replace(&mut image, chunk.as_ref(), left, top);
            let (_, length) = self.axis.orient(chunk.width(), chunk.height());
            offset += length;
        }
        image
    }
}

pub(super) struct Longshot {
    snapshot: LongshotSnapshot,
    stitch: Stitch,
    finishing: bool,
}

impl Longshot {
    fn new(longshot_id: String, axis: Axis, frame: RgbaImage) -> Self {
        Self {
            snapshot: LongshotSnapshot {
                longshot_id,
                revision: 1,
                sections: 1,
                width_px: frame.width(),
                height_px: frame.height(),
                viewport_offset_px: Some(0),
                alignment: Match::Initial,
            },
            stitch: Stitch::new(axis, frame),
            finishing: false,
        }
    }

    fn expect(&self, revision: u64) -> Result<(), CommandError> {
        if self.finishing {
            return Err(CommandError::busy("正在生成长截图，请稍候。"));
        }
        if self.snapshot.revision != revision {
            return Err(CommandError::stale("长截图进度已变化，请重试。"));
        }
        Ok(())
    }

    fn add(&mut self, frame: &RgbaImage) -> LongshotSnapshot {
        let alignment = self.stitch.append(frame);
        if alignment == Match::Added
            || self.snapshot.alignment != alignment
            || self.snapshot.viewport_offset_px != self.stitch.viewport_offset
        {
            self.snapshot.alignment = alignment;
            self.snapshot.revision += 1;
            self.snapshot.width_px = self.stitch.width;
            self.snapshot.height_px = self.stitch.height;
            self.snapshot.sections = self.stitch.chunks.len();
            self.snapshot.viewport_offset_px = self.stitch.viewport_offset;
        }
        self.snapshot.clone()
    }
}

pub(super) struct ActiveLongshot {
    state: Mutex<Longshot>,
    committed: Mutex<preview::Committed>,
}

impl ActiveLongshot {
    pub(super) fn new(shot: Longshot) -> Self {
        let committed = preview::Committed::new(shot.stitch.axis, shot.stitch.chunks[0].clone());
        Self {
            state: Mutex::new(shot),
            committed: Mutex::new(committed),
        }
    }

    fn add(
        &self,
        state: &mut Longshot,
        frame: &RgbaImage,
    ) -> Result<LongshotSnapshot, CommandError> {
        let snapshot = state.add(frame);
        if snapshot.alignment == Match::Added {
            self.committed
                .lock()
                .map_err(|_| CommandError::io("无法更新长截图预览。"))?
                .push(state.stitch.chunks[snapshot.sections - 1].clone());
        }
        Ok(snapshot)
    }

    fn preview(
        &self,
        after_sections: usize,
        expected_sections: usize,
    ) -> Result<preview::Tiles, CommandError> {
        self.committed
            .lock()
            .map_err(|_| CommandError::io("无法读取长截图预览。"))?
            .tiles(after_sections, expected_sections)
    }
}

fn try_shot(shot: &Mutex<Longshot>) -> Result<std::sync::MutexGuard<'_, Longshot>, CommandError> {
    shot.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => CommandError::busy("正在拼接长截图，请稍候。"),
        TryLockError::Poisoned(_) => CommandError::io("读取长截图状态失败。"),
    })
}

fn find(
    window: &WebviewWindow,
    longshot_id: &str,
) -> Result<(LiveSelection, Arc<ActiveLongshot>), CommandError> {
    let manager = window.state::<CaptureManager>();
    let registered = registry(&manager)?;
    let live = registered
        .active
        .as_ref()
        .and_then(|session| session.live.as_ref())
        .filter(|live| live.selection.id() == longshot_id)
        .ok_or_else(no_session)?;
    if !live.owns(window.label()) {
        return Err(CommandError::denied("此窗口不属于当前长截图会话。"));
    }
    let shot = live.longshot.clone().ok_or_else(no_session)?;
    Ok((live.selection.clone(), shot))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BeginRequest {
    session_id: String,
    expected_revision: u64,
    axis: Axis,
}

#[tauri::command]
pub(crate) async fn longshot_begin(
    window: WebviewWindow,
    request: BeginRequest,
) -> Result<LongshotSnapshot, CommandError> {
    let selection =
        live::enter_longshot(&window, &request.session_id, request.expected_revision).await?;
    let for_sample = selection.clone();
    let started = async_runtime::spawn_blocking(move || {
        let (width, height) = for_sample.size();
        let (cross, length) = request.axis.orient(width, height);
        if cross < 4 || length < MIN_SCROLL_LENGTH {
            return Err(CommandError::invalid("选区太小，无法可靠匹配滚动画面。"));
        }
        let frame = for_sample.sample()?;
        Ok(Longshot::new(
            for_sample.id().to_owned(),
            request.axis,
            frame,
        ))
    })
    .await
    .map_err(|_| CommandError::io("长截图采集任务异常退出。"))
    .and_then(|result| result)
    .and_then(|shot| {
        let snapshot = shot.snapshot.clone();
        live::install_longshot(&window, &selection, shot)?;
        Ok(snapshot)
    });
    if started.is_err() {
        let _ = live::leave(&window, &selection, None).await;
    }
    started
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UpdateRequest {
    longshot_id: String,
    expected_revision: u64,
}

#[tauri::command]
pub(crate) async fn longshot_step(
    window: WebviewWindow,
    request: UpdateRequest,
) -> Result<LongshotSnapshot, CommandError> {
    let (selection, shot) = find(&window, &request.longshot_id)?;
    async_runtime::spawn_blocking(move || {
        let mut state = try_shot(&shot.state)?;
        state.expect(request.expected_revision)?;
        let frame = selection.sample()?;
        shot.add(&mut state, &frame)
    })
    .await
    .map_err(|_| CommandError::io("滚动画面采样未完成。"))?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PreviewRequest {
    longshot_id: String,
    after_sections: usize,
    expected_sections: usize,
    max_edge_px: u32,
}

#[tauri::command]
pub(crate) async fn longshot_preview(
    window: WebviewWindow,
    request: PreviewRequest,
) -> Result<Response, CommandError> {
    if request.max_edge_px == 0 || request.after_sections >= request.expected_sections {
        return Err(CommandError::invalid("长截图预览范围或尺寸无效。"));
    }
    let (selection, shot) = find(&window, &request.longshot_id)?;
    let app = window.app_handle().clone();
    async_runtime::spawn_blocking(move || {
        let manager = app.state::<CaptureManager>();
        manager
            .previews
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_CONCURRENT_PREVIEWS).then_some(count + 1)
            })
            .map_err(|_| CommandError::busy("正在生成截图预览，请稍候。"))?;
        let _permit = PreviewPermit(&manager.previews);
        if selection.is_cancelled() {
            return Err(no_session());
        }
        let tiles = shot.preview(request.after_sections, request.expected_sections)?;
        let png = tiles.encode(request.max_edge_px)?;
        if selection.is_cancelled() {
            return Err(no_session());
        }
        Ok(Response::new(png))
    })
    .await
    .map_err(|_| CommandError::io("长截图预览任务异常退出。"))?
}

#[tauri::command]
pub(crate) async fn longshot_finish(
    window: WebviewWindow,
    request: UpdateRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let (selection, shot) = find(&window, &request.longshot_id)?;
    let for_render = shot.clone();
    let image = async_runtime::spawn_blocking(move || {
        let mut shot = try_shot(&for_render.state)?;
        shot.expect(request.expected_revision)?;
        let image = shot.stitch.render();
        shot.finishing = true;
        Ok::<_, CommandError>(image)
    })
    .await
    .map_err(|_| CommandError::io("生成长截图的任务异常退出。"))??;
    let result = live::leave(&window, &selection, Some(image)).await;
    if result.is_err()
        && let Ok(mut shot) = shot.state.lock()
    {
        shot.finishing = false;
    }
    result
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CancelRequest {
    longshot_id: String,
}

#[tauri::command]
pub(crate) async fn longshot_cancel(
    window: WebviewWindow,
    request: CancelRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let (selection, _) = find(&window, &request.longshot_id)?;
    live::leave(&window, &selection, None).await
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    fn page(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |column, row| {
            let mix = column
                .wrapping_mul(28_669)
                .wrapping_add(row.wrapping_mul(118_189))
                .wrapping_mul(2_654_435_761);
            let [red, green, blue, _] = mix.to_le_bytes();
            Rgba([red, green, blue, 255])
        })
    }

    #[test]
    fn stitches_vertical_and_horizontal_without_repeating_overlap() {
        for axis in [Axis::Vertical, Axis::Horizontal] {
            let (width, height) = axis.orient(48, 146);
            let (view_width, view_height) = axis.orient(48, 80);
            let page = page(width, height);
            let view = |offset| {
                let (left, top) = axis.orient(0, offset);
                imageops::crop_imm(&page, left, top, view_width, view_height).to_image()
            };
            let mut stitch = Stitch::new(axis, view(0));
            assert_eq!(stitch.append(&view(0)), Match::Unchanged);
            assert_eq!(stitch.append(&view(39)), Match::Added);
            assert_eq!(stitch.append(&view(66)), Match::Added);
            assert_eq!(stitch.render(), page);
        }
    }

    #[test]
    fn retains_chunks_after_a_missed_overlap_and_then_recovers() {
        let page = page(48, 200);
        let view = |offset| imageops::crop_imm(&page, 0, offset, 48, 70).to_image();
        let first = view(0);
        let mut stitch = Stitch::new(Axis::Vertical, first.clone());
        assert_eq!(stitch.append(&view(121)), Match::Unmatched);
        assert_eq!(stitch.render(), first);
        assert_eq!(stitch.append(&view(35)), Match::Added);
        assert_eq!(
            stitch.render(),
            imageops::crop_imm(&page, 0, 0, 48, 105).to_image()
        );
    }

    #[test]
    fn serves_only_the_requested_committed_stripes_without_locking_sampling() {
        let decode = |tiles: preview::Tiles| {
            image::load_from_memory_with_format(
                &tiles.encode(512).unwrap(),
                image::ImageFormat::Png,
            )
            .unwrap()
            .to_rgba8()
        };
        for axis in [Axis::Vertical, Axis::Horizontal] {
            let (width, height) = axis.orient(48, 105);
            let (view_width, view_height) = axis.orient(48, 70);
            let page = page(width, height);
            let view = |offset| {
                let (left, top) = axis.orient(0, offset);
                imageops::crop_imm(&page, left, top, view_width, view_height).to_image()
            };
            let first = view(0);
            let shot = ActiveLongshot::new(Longshot::new("test".to_owned(), axis, first.clone()));
            let mut state = try_shot(&shot.state).unwrap();
            assert_eq!(shot.add(&mut state, &first).unwrap().sections, 1);
            assert!(shot.preview(1, 2).is_err());
            assert_eq!(shot.add(&mut state, &view(35)).unwrap().sections, 2);

            assert_eq!(decode(shot.preview(0, 1).unwrap()), first);
            assert_eq!(decode(shot.preview(1, 2).unwrap()), axis.tail(&page, 35));
            assert_eq!(decode(shot.preview(0, 2).unwrap()), page);
            assert!(shot.preview(2, 2).is_err());
            assert!(shot.preview(2, 3).is_err());
            assert_eq!(state.stitch.render(), page);
        }
    }

    #[test]
    fn repositions_viewport_without_changing_stitched_content_on_either_axis() {
        for axis in [Axis::Vertical, Axis::Horizontal] {
            let (width, height) = axis.orient(48, 340);
            let (view_width, view_height) = axis.orient(48, 80);
            let page = page(width, height);
            let view = |offset| {
                let (left, top) = axis.orient(0, offset);
                imageops::crop_imm(&page, left, top, view_width, view_height).to_image()
            };
            let mut shot = Longshot::new("test".to_owned(), axis, view(0));
            assert_eq!(shot.snapshot.viewport_offset_px, Some(0));
            assert_eq!(shot.add(&view(39)).viewport_offset_px, Some(39));
            let frontier = shot.add(&view(78));
            assert_eq!(frontier.viewport_offset_px, Some(78));
            let stitched = shot.stitch.render();

            let rolled_back = shot.add(&view(20));
            assert_eq!(rolled_back.alignment, Match::Unchanged);
            assert_eq!(rolled_back.viewport_offset_px, Some(20));
            assert_eq!(rolled_back.sections, frontier.sections);
            let moved_again = shot.add(&view(9));
            assert_eq!(moved_again.alignment, Match::Unchanged);
            assert_eq!(moved_again.viewport_offset_px, Some(9));
            assert_eq!(moved_again.revision, rolled_back.revision + 1);
            assert_eq!(shot.add(&view(9)).revision, moved_again.revision);

            let outside = shot.add(&view(222));
            assert_eq!(outside.alignment, Match::Unmatched);
            assert_eq!(outside.viewport_offset_px, None);
            let recovered = shot.add(&view(57));
            assert_eq!(recovered.viewport_offset_px, Some(57));
            assert_eq!(recovered.sections, frontier.sections);
            assert_eq!(shot.stitch.render(), stitched);

            let appended = shot.add(&view(109));
            assert_eq!(appended.alignment, Match::Added);
            assert_eq!(appended.viewport_offset_px, Some(109));
            assert_eq!(appended.sections, frontier.sections + 1);
        }
    }

    #[test]
    fn applies_image_limits_before_expanding_a_stitch() {
        let page = page(48, 120);
        let view = |offset| imageops::crop_imm(&page, 0, offset, 48, 70).to_image();
        let mut stitch = Stitch::new(Axis::Vertical, view(0));
        stitch.height = MAX_IMAGE_SIDE - 20;
        assert_eq!(stitch.append(&view(35)), Match::Limit);
        assert_eq!(stitch.viewport_offset, None);
        assert_eq!(stitch.chunks.len(), 1);
        assert_eq!(stitch.height, MAX_IMAGE_SIDE - 20);
    }
}
