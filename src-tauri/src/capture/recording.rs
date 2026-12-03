mod animated_gif;
mod clicks;
mod encoder;
mod files;
pub(crate) mod preview;

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, WebviewWindow, async_runtime};

use crate::toolbox_error::CommandError;

use super::live::{self, LiveSelection};
use clicks::ClickEffects;
use encoder::{Encoder, FrameSize};
use files::{Clip, ExportFormat};

const MAX_DURATION: Duration = Duration::from_secs(5 * 60);
const MIN_FPS: u32 = 5;
const MAX_FPS: u32 = 30;

#[derive(Clone, Copy, Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Prepared,
    Recording,
    Paused,
    Finalizing,
    Ready,
    Saved,
    Failed,
    Cancelled,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordSnapshot {
    session_id: String,
    revision: u64,
    state: Phase,
    elapsed_ms: u64,
    recording_id: Option<String>,
    error: Option<CommandError>,
}

struct State {
    phase: Phase,
    revision: u64,
    elapsed: Duration,
    since: Option<Instant>,
    error: Option<CommandError>,
    clip: Option<Arc<Clip>>,
    exporting: bool,
    running: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            phase: Phase::Prepared,
            revision: 1,
            elapsed: Duration::ZERO,
            since: None,
            error: None,
            clip: None,
            exporting: false,
            running: false,
        }
    }
}

impl State {
    fn elapsed(&self, now: Instant) -> Duration {
        self.elapsed + self.since.map_or(Duration::ZERO, |since| now - since)
    }

    fn set_phase(&mut self, phase: Phase, now: Instant) {
        if self.phase != phase {
            self.elapsed = self.elapsed(now);
            self.since = (phase == Phase::Recording).then_some(now);
            self.phase = phase;
            self.revision += 1;
        }
    }

    fn begin_start(&mut self) -> Result<(), CommandError> {
        if self.phase == Phase::Cancelled {
            return Err(lost());
        }
        if self.phase != Phase::Prepared {
            return Err(CommandError::stale("录屏已开始或结束，请刷新后重试。"));
        }
        if self.running {
            return Err(CommandError::busy("正在启动录屏，请稍候。"));
        }
        self.running = true;
        Ok(())
    }

    fn mark_started(&mut self, now: Instant) -> Result<(), CommandError> {
        if self.phase != Phase::Prepared || !self.running {
            return Err(lost());
        }
        self.set_phase(Phase::Recording, now);
        Ok(())
    }

    fn finish_worker(&mut self, result: Result<Clip, CommandError>, cancelled: bool, now: Instant) {
        self.running = false;
        if cancelled || self.phase == Phase::Cancelled {
            self.set_phase(Phase::Cancelled, now);
        } else if self.phase != Phase::Prepared {
            match result {
                Ok(clip) => {
                    self.clip = Some(Arc::new(clip));
                    self.set_phase(Phase::Ready, now);
                }
                Err(error) => {
                    self.error = Some(error);
                    self.set_phase(Phase::Failed, now);
                }
            }
        }
    }

    fn begin_export(&mut self) -> Result<(), CommandError> {
        if self.exporting {
            return Err(CommandError::busy("正在保存录屏，请稍候。"));
        }
        if !matches!(self.phase, Phase::Ready | Phase::Saved) || self.clip.is_none() {
            return Err(CommandError::stale("录屏还没准备好保存。"));
        }
        self.exporting = true;
        Ok(())
    }

    fn completed_clip(&self) -> Result<Arc<Clip>, CommandError> {
        self.clip
            .as_ref()
            .filter(|_| matches!(self.phase, Phase::Ready | Phase::Saved))
            .cloned()
            .ok_or_else(|| CommandError::stale("录屏还没准备好预览。"))
    }

    fn finish_export(&mut self, saved: bool, now: Instant) {
        self.exporting = false;
        if saved && self.phase == Phase::Ready {
            self.set_phase(Phase::Saved, now);
        }
    }
}

struct Recording {
    id: String,
    owner: String,
    target: LiveSelection,
    state: Mutex<State>,
    changed: Condvar,
}

fn unavailable() -> CommandError {
    CommandError::unavailable("当前录屏会话不可用。")
}

fn lost() -> CommandError {
    CommandError::cancelled("录屏已取消或选区已关闭。")
}

impl Recording {
    fn state(&self) -> Result<MutexGuard<'_, State>, CommandError> {
        self.state.lock().map_err(|_| unavailable())
    }

    fn snapshot(&self) -> Result<RecordSnapshot, CommandError> {
        let state = self.state()?;
        Ok(self.snapshot_at(&state, Instant::now()))
    }

    fn snapshot_at(&self, state: &State, now: Instant) -> RecordSnapshot {
        RecordSnapshot {
            session_id: self.id.clone(),
            revision: state.revision,
            state: state.phase,
            elapsed_ms: state.elapsed(now).as_millis() as u64,
            recording_id: matches!(state.phase, Phase::Ready | Phase::Saved)
                .then(|| self.id.clone()),
            error: state.error.clone(),
        }
    }

    fn cancel(&self, check_export: bool) -> Result<(), CommandError> {
        let mut state = self.state()?;
        if check_export && state.exporting {
            return Err(CommandError::busy("请先关闭录屏保存对话框。"));
        }
        state.set_phase(Phase::Cancelled, Instant::now());
        state.clip = None;
        self.changed.notify_all();
        Ok(())
    }

    fn check_active(&self) -> Result<(), CommandError> {
        if self.target.is_cancelled() || self.state()?.phase == Phase::Cancelled {
            Err(lost())
        } else {
            Ok(())
        }
    }

    fn encode(
        &self,
        app: &AppHandle,
        cache: PathBuf,
        size: FrameSize,
        request: &StartRequest,
        started: impl FnOnce(RecordSnapshot),
    ) -> Result<Clip, CommandError> {
        self.check_active()?;
        let clip = Clip::create(&cache)?;
        let mut encoder = Encoder::open(clip.path(), size, request.fps)?;
        self.check_active()?;
        let initial_frame = self.target.sample_with_cursor(request.show_cursor)?;
        self.check_active()?;
        encoder.write(initial_frame, Duration::ZERO, |_| {})?;

        let mut clicks = if request.show_clicks {
            ClickEffects::start(self.target.bounds())
        } else {
            None
        };
        let mut track_clicks = clicks.is_some();
        let now = Instant::now();
        let snapshot = {
            let mut state = self.state()?;
            if self.target.is_cancelled() {
                return Err(lost());
            }
            state.mark_started(now)?;
            self.snapshot_at(&state, now)
        };
        started(snapshot);

        let interval = Duration::from_secs(1) / request.fps;
        let mut deadline = now + interval;
        let mut size_check = now;
        loop {
            if self.target.is_cancelled() {
                return Err(lost());
            }
            let mut state = self.state()?;
            let now = Instant::now();
            match state.phase {
                Phase::Cancelled => return Err(lost()),
                Phase::Finalizing => break,
                Phase::Paused => {
                    if let Some(effects) = clicks.take() {
                        drop(state);
                        drop(effects);
                        continue;
                    }
                    let _ = self
                        .changed
                        .wait_timeout(state, Duration::from_millis(120))
                        .map_err(|_| unavailable())?;
                    continue;
                }
                Phase::Recording => {}
                _ => return Err(unavailable()),
            }
            if state.elapsed(now) >= MAX_DURATION {
                state.set_phase(Phase::Finalizing, now);
                break;
            }
            if track_clicks && clicks.is_none() {
                drop(state);
                clicks = ClickEffects::start(self.target.bounds());
                track_clicks = clicks.is_some();
                continue;
            }
            if now < deadline {
                let _ = self
                    .changed
                    .wait_timeout(state, deadline - now)
                    .map_err(|_| unavailable())?;
                continue;
            }
            let since = state.since;
            let elapsed = state.elapsed(now);
            drop(state);
            let frame = self.target.sample_with_cursor(request.show_cursor)?;
            deadline = now + interval;
            {
                let state = self.state()?;
                if state.phase != Phase::Recording || state.since != since {
                    continue;
                }
            }
            self.check_active()?;
            encoder.write(frame, elapsed, |frame| {
                if let (Some(effects), Some(since)) = (&mut clicks, since) {
                    effects.paint(frame, since, Instant::now());
                }
            })?;
            let mut state = self.state()?;
            if state.phase == Phase::Recording {
                state.revision += 1;
                if (now - size_check) >= Duration::from_secs(1) {
                    size_check = now;
                    if clip.len() >= files::MAX_CLIP_BYTES - 16 * 1024 * 1024 {
                        state.set_phase(Phase::Finalizing, Instant::now());
                        break;
                    }
                }
            }
        }

        drop(clicks);
        self.target.clear_frame(app);
        self.check_active()?;
        encoder.finish()?;
        self.check_active()?;
        clip.verify()?;
        Ok(clip)
    }

    fn complete(&self, app: &AppHandle, result: Result<Clip, CommandError>) {
        let clear_frame = if let Ok(mut state) = self.state() {
            state.finish_worker(result, self.target.is_cancelled(), Instant::now());
            self.changed.notify_all();
            state.phase != Phase::Prepared
        } else {
            true
        };
        if clear_frame {
            self.target.clear_frame(app);
        }
    }
}

#[derive(Default)]
struct Registry {
    next_id: u64,
    active: Option<Arc<Recording>>,
}

#[derive(Default)]
pub(crate) struct Recorder(Mutex<Registry>);

impl Recorder {
    fn registry(&self) -> Result<MutexGuard<'_, Registry>, CommandError> {
        self.0.lock().map_err(|_| unavailable())
    }

    fn register(
        &self,
        window: &WebviewWindow,
        target: LiveSelection,
    ) -> Result<Arc<Recording>, CommandError> {
        let mut registry = self.registry()?;
        if target.is_cancelled() {
            return Err(lost());
        }
        if registry
            .active
            .as_ref()
            .is_some_and(|active| !active.target.is_cancelled())
        {
            return Err(CommandError::busy("请先结束当前录屏。"));
        }
        let id = registry.next_id.checked_add(1).ok_or_else(unavailable)?;
        registry.next_id = id;
        let active = Arc::new(Recording {
            id: format!("record-{id}"),
            owner: window.label().to_owned(),
            target,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        });
        registry.active = Some(active.clone());
        Ok(active)
    }

    fn find(&self, window: &WebviewWindow, id: &str) -> Result<Arc<Recording>, CommandError> {
        self.find_owned(window.label(), id)
    }

    fn find_owned(&self, owner: &str, id: &str) -> Result<Arc<Recording>, CommandError> {
        let registry = self.registry()?;
        let active = registry
            .active
            .as_ref()
            .filter(|recording| recording.id == id && !recording.target.is_cancelled())
            .ok_or_else(unavailable)?;
        if owner != active.owner {
            return Err(CommandError::denied("此窗口不属于当前录屏会话。"));
        }
        Ok(active.clone())
    }

    fn preview_clip(&self, owner: &str, id: &str) -> Result<Arc<Clip>, CommandError> {
        let active = self.find_owned(owner, id)?;
        active.state()?.completed_clip()
    }

    fn remove(&self, active: &Arc<Recording>) {
        if let Ok(mut registry) = self.registry()
            && registry
                .active
                .as_ref()
                .is_some_and(|entry| Arc::ptr_eq(entry, active))
        {
            registry.active = None;
        }
    }
}

pub(crate) fn window_closed(app: &AppHandle, label: &str) {
    let Some(recorder) = app.try_state::<Recorder>() else {
        return;
    };
    let active = recorder.registry().ok().and_then(|mut registry| {
        if registry
            .active
            .as_ref()
            .is_some_and(|active| label == "main" || active.owner == label)
        {
            registry.active.take()
        } else {
            None
        }
    });
    if let Some(active) = active {
        let _ = active.cancel(false);
        active.target.clear_frame(app);
        if label == "main"
            && let Ok(state) = active.state()
        {
            let _ = active
                .changed
                .wait_timeout_while(state, Duration::from_millis(800), |state| state.running);
        }
    }
}

pub(crate) fn recording_formats() -> &'static [&'static str] {
    if !encoder::available() {
        &[]
    } else if encoder::gif_available() {
        &["mp4", "gif"]
    } else {
        &["mp4"]
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PrepareRequest {
    session_id: String,
    expected_revision: u64,
}

#[tauri::command]
pub(crate) async fn record_prepare(
    window: WebviewWindow,
    request: PrepareRequest,
) -> Result<RecordSnapshot, CommandError> {
    let target =
        live::enter_recording(&window, &request.session_id, request.expected_revision).await?;
    let recorder = window.state::<Recorder>();
    let prepared = recorder
        .register(&window, target.clone())
        .and_then(|recording| recording.snapshot());
    if prepared.is_err() {
        let _ = live::leave(&window, &target, None).await;
    }
    prepared
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StartRequest {
    session_id: String,
    fps: u32,
    #[serde(default = "enabled_by_default")]
    show_cursor: bool,
    #[serde(default = "enabled_by_default")]
    show_clicks: bool,
}

fn enabled_by_default() -> bool {
    true
}

async fn start_worker(
    window: &WebviewWindow,
    recording: Arc<Recording>,
    cache: PathBuf,
    request: StartRequest,
) -> Result<RecordSnapshot, CommandError> {
    let (width, height) = recording.target.size();
    let size = FrameSize::fit(width, height)?;
    recording.check_active()?;
    recording.state()?.begin_start()?;
    let worker = recording.clone();
    let app = window.app_handle().clone();
    let (started, mut ready) = async_runtime::channel(1);
    if thread::Builder::new()
        .name("selection-mp4-recording".into())
        .spawn(move || {
            let mut announced = false;
            let result = catch_unwind(AssertUnwindSafe(|| {
                worker.encode(&app, cache, size, &request, |snapshot| {
                    announced = true;
                    let _ = started.try_send(Ok(snapshot));
                })
            }))
            .unwrap_or_else(|_| Err(CommandError::io("录屏任务异常退出。")));
            let error = result.as_ref().err().cloned();
            worker.complete(&app, result);
            if !announced {
                let _ = started.try_send(Err(error.unwrap_or_else(unavailable)));
            }
        })
        .is_err()
    {
        let error = CommandError::io("无法启动录屏线程。");
        recording.complete(window.app_handle(), Err(error.clone()));
        return Err(error);
    }
    let snapshot = ready.recv().await.unwrap_or_else(|| Err(unavailable()))?;
    recording.check_active()?;
    Ok(snapshot)
}

#[tauri::command]
pub(crate) async fn record_start(
    window: WebviewWindow,
    request: StartRequest,
) -> Result<RecordSnapshot, CommandError> {
    if !(MIN_FPS..=MAX_FPS).contains(&request.fps) {
        return Err(CommandError::invalid("录屏帧率须在 5 至 30 FPS 之间。"));
    }
    let recording = window
        .state::<Recorder>()
        .find(&window, &request.session_id)?;
    if !encoder::available() {
        return Err(CommandError::unavailable(
            "系统缺少可用的 H.264 视频编码器。请检查 Windows 媒体功能组件。",
        ));
    }
    let cache = window
        .app_handle()
        .path()
        .app_cache_dir()
        .map_err(|_| CommandError::unavailable("无法访问工具箱本地缓存。"))?
        .join("recordings");
    start_worker(&window, recording, cache, request).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GetRequest {
    session_id: String,
}

#[tauri::command]
pub(crate) fn record_get(
    window: WebviewWindow,
    request: GetRequest,
) -> Result<RecordSnapshot, CommandError> {
    window
        .state::<Recorder>()
        .find(&window, &request.session_id)?
        .snapshot()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PreviewRequest {
    recording_id: String,
}

#[derive(Serialize)]
pub(crate) struct PreviewSource {
    url: String,
}

#[tauri::command]
pub(crate) async fn record_preview(
    window: WebviewWindow,
    request: PreviewRequest,
) -> Result<PreviewSource, CommandError> {
    let recording = window
        .state::<Recorder>()
        .find(&window, &request.recording_id)?;
    recording.state()?.completed_clip()?;
    live::show_recording_preview(&window, &recording.target).await?;
    recording.check_active()?;
    Ok(PreviewSource {
        url: preview::url(&recording.id),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Action {
    Pause,
    Resume,
    Stop,
    Cancel,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ControlRequest {
    session_id: String,
    action: Action,
}

#[tauri::command]
pub(crate) async fn record_control(
    window: WebviewWindow,
    request: ControlRequest,
) -> Result<RecordSnapshot, CommandError> {
    let recorder = window.state::<Recorder>();
    let recording = recorder.find(&window, &request.session_id)?;
    if matches!(request.action, Action::Cancel) {
        recording.cancel(true)?;
        recording.target.clear_frame(window.app_handle());
        live::leave(&window, &recording.target, None).await?;
        recorder.remove(&recording);
    } else {
        let mut state = recording.state()?;
        let now = Instant::now();
        match (&request.action, state.phase) {
            (Action::Pause, Phase::Recording) => state.set_phase(Phase::Paused, now),
            (Action::Resume, Phase::Paused) => state.set_phase(Phase::Recording, now),
            (Action::Stop, Phase::Recording | Phase::Paused) => {
                state.set_phase(Phase::Finalizing, now)
            }
            (Action::Pause, Phase::Paused)
            | (Action::Resume, Phase::Recording)
            | (Action::Stop, Phase::Finalizing | Phase::Ready | Phase::Saved | Phase::Failed) => {}
            _ => return Err(CommandError::stale("录屏状态已变化，请刷新后重试。")),
        }
        recording.changed.notify_all();
        drop(state);
        if matches!(request.action, Action::Stop) {
            recording.target.clear_frame(window.app_handle());
        }
    }
    recording.snapshot()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExportRequest {
    recording_id: String,
    format: String,
}

#[derive(Serialize)]
pub(crate) struct SaveResult {
    saved: bool,
}

async fn save_recording(
    recording: Arc<Recording>,
    owner: usize,
    format: ExportFormat,
) -> Result<SaveResult, CommandError> {
    let dialog = recording.clone();
    let path = async_runtime::spawn_blocking(move || {
        dialog.check_active()?;
        files::choose_path(owner, format)
    })
    .await
    .map_err(|_| CommandError::io("录屏保存窗口意外退出。"))??;
    let Some(path) = path else {
        return Ok(SaveResult { saved: false });
    };

    let (finished, mut result) = async_runtime::channel(1);
    thread::Builder::new()
        .name("selection-recording-export".into())
        .spawn(move || {
            let saved = (|| {
                recording.check_active()?;
                let clip = recording.state()?.clip.clone().ok_or_else(lost)?;
                clip.save(&path, format, || recording.check_active())?;
                Ok(SaveResult { saved: true })
            })();
            let _ = finished.try_send(saved);
        })
        .map_err(|_| CommandError::io("无法启动录屏保存任务。"))?;
    result
        .recv()
        .await
        .ok_or_else(|| CommandError::io("录屏保存任务意外退出。"))?
}

#[tauri::command]
pub(crate) async fn record_export(
    window: WebviewWindow,
    request: ExportRequest,
) -> Result<SaveResult, CommandError> {
    let _work = crate::app_update::begin_work(window.app_handle())?;
    let recording = window
        .state::<Recorder>()
        .find(&window, &request.recording_id)?;
    let format = ExportFormat::parse(&request.format)?;
    if format == ExportFormat::Gif && !encoder::gif_available() {
        return Err(CommandError::unavailable(
            "当前 Windows 媒体组件不支持 GIF 导出，仍可保存 MP4。",
        ));
    }
    let owner = window
        .hwnd()
        .map_err(|_| CommandError::unavailable("录屏操作窗口已关闭。"))?
        .0 as usize;
    recording.state()?.begin_export()?;

    let result = save_recording(recording.clone(), owner, format).await;
    recording.state()?.finish_export(
        result.as_ref().is_ok_and(|result| result.saved),
        Instant::now(),
    );
    result
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;

    #[test]
    fn recording_cursor_and_click_effects_default_on_and_can_be_disabled_independently() {
        let mut payload = serde_json::json!({ "sessionId": "record-1", "fps": 20 });
        let defaults: StartRequest = serde_json::from_value(payload.clone()).unwrap();
        assert!(defaults.show_cursor && defaults.show_clicks);

        for (cursor, clicks) in [(true, false), (false, true), (false, false)] {
            payload["showCursor"] = cursor.into();
            payload["showClicks"] = clicks.into();
            let request: StartRequest = serde_json::from_value(payload.clone()).unwrap();
            assert_eq!((request.show_cursor, request.show_clicks), (cursor, clicks));
        }
    }

    #[test]
    fn pausing_preserves_a_continuous_elapsed_timeline() {
        let now = Instant::now();
        let mut state = State::default();
        state.begin_start().unwrap();
        state.mark_started(now).unwrap();
        state.set_phase(Phase::Paused, now + Duration::from_secs(1));
        assert_eq!(
            state.elapsed(now + Duration::from_secs(4)),
            Duration::from_secs(1)
        );
        state.set_phase(Phase::Recording, now + Duration::from_secs(4));
        state.set_phase(Phase::Finalizing, now + Duration::from_secs(5));
        assert_eq!(
            state.elapsed(now + Duration::from_secs(6)),
            Duration::from_secs(2)
        );
    }

    #[test]
    fn startup_stays_prepared_until_the_first_frame_and_can_retry_on_failure() {
        let now = Instant::now();
        let mut state = State::default();
        assert_eq!(state.phase, Phase::Prepared);
        assert!(!state.running);
        state.begin_start().unwrap();
        assert_eq!(state.phase, Phase::Prepared);
        assert_eq!(state.elapsed(now + Duration::from_secs(1)), Duration::ZERO);
        assert_eq!(state.begin_start().unwrap_err().code, "BUSY");

        let error = CommandError::io("首帧写入失败。");
        state.finish_worker(Err(error.clone()), false, now);
        assert_eq!(state.phase, Phase::Prepared);
        assert_eq!(state.revision, 1);
        assert!(!state.running);

        state.begin_start().unwrap();
        state.mark_started(now).unwrap();
        assert_eq!(state.phase, Phase::Recording);
        assert_eq!(state.revision, 2);
        assert_eq!(state.begin_start().unwrap_err().code, "STALE_REVISION");
        state.finish_worker(Err(error.clone()), false, now + Duration::from_secs(1));
        assert_eq!(state.phase, Phase::Failed);
        assert_eq!(state.error, Some(error));
    }

    #[test]
    fn cancelled_startup_cannot_reopen_a_recording() {
        let now = Instant::now();
        let mut state = State::default();
        state.begin_start().unwrap();
        state.set_phase(Phase::Cancelled, now);
        assert_eq!(state.mark_started(now).unwrap_err().code, "CANCELLED");
        state.finish_worker(Err(lost()), false, now);
        assert_eq!(state.phase, Phase::Cancelled);
        assert_eq!(state.begin_start().unwrap_err().code, "CANCELLED");
        assert!(!state.running);
    }

    #[test]
    fn saving_keeps_the_source_for_other_formats_and_cancelled_exports() {
        let clip = Arc::new(Clip::create(&std::env::temp_dir()).unwrap());
        let mut state = State {
            phase: Phase::Ready,
            clip: Some(clip.clone()),
            ..State::default()
        };
        let now = Instant::now();

        assert!(Arc::ptr_eq(&state.completed_clip().unwrap(), &clip));
        state.begin_export().unwrap();
        assert_eq!(state.begin_export().unwrap_err().code, "BUSY");
        state.finish_export(false, now);
        assert_eq!(state.phase, Phase::Ready);

        state.begin_export().unwrap();
        state.finish_export(true, now);
        assert_eq!(state.phase, Phase::Saved);

        state.begin_export().unwrap();
        state.finish_export(false, now);
        state.begin_export().unwrap();
        state.finish_export(true, now);
        assert!(Arc::ptr_eq(state.clip.as_ref().unwrap(), &clip));
        assert_eq!(state.phase, Phase::Saved);
        assert!(Arc::ptr_eq(&state.completed_clip().unwrap(), &clip));

        state.set_phase(Phase::Cancelled, now);
        assert!(state.completed_clip().is_err());
    }

    #[test]
    fn encodes_synthetic_frames_to_mp4() {
        if !encoder::available() {
            eprintln!("跳过 Media Foundation 编码烟测：当前系统未提供 H.264 编码器。");
            return;
        }
        let scratch = Clip::create(&std::env::temp_dir()).unwrap();
        let clip = Clip::create(scratch.path().parent().unwrap()).unwrap();
        let (width, height) = (981, 511);
        let size = FrameSize::fit(width, height).unwrap();
        let mut encoder = Encoder::open(clip.path(), size, 20).unwrap();
        for index in 0..8 {
            let frame = RgbaImage::from_fn(width, height, |column, row| {
                Rgba([(column / 4) as u8, (row / 2) as u8, (index * 24) as u8, 255])
            });
            encoder
                .write(frame, Duration::from_millis(index * 50), |_| {})
                .unwrap();
        }
        encoder.finish().unwrap();
        clip.verify().unwrap();
        clip.save(scratch.path(), ExportFormat::Mp4, || Ok(()))
            .unwrap();
        scratch.verify().unwrap();
        assert_eq!(
            std::fs::read(clip.path()).unwrap(),
            std::fs::read(scratch.path()).unwrap()
        );
        let cache_path = clip.path().to_owned();
        drop(clip);
        assert!(!cache_path.parent().unwrap().exists());
    }
}
