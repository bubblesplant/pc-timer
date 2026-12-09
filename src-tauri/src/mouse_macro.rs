mod native;
mod timeline;

use std::{
    sync::{Arc, Mutex, MutexGuard},
    thread::{self, JoinHandle},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::{app_update, auto_clicker, shortcuts, toolbox_error::CommandError};

use self::native::{Recording, Signal};

const STATE_CHANGED: &str = "mouse-macro-changed";

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Idle,
    ArmingRecord,
    Recording,
    ArmingPlay,
    Playing,
    Stopping,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecordingSummary {
    event_count: usize,
    duration_ms: u64,
}

#[derive(Clone, Serialize)]
struct PlaybackProgress {
    iteration: u32,
    repeats: u32,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MouseMacroSnapshot {
    revision: u64,
    phase: Phase,
    recording: Option<RecordingSummary>,
    playback: Option<PlaybackProgress>,
    notice: Option<String>,
    error: Option<CommandError>,
}

struct Operation {
    signal: Arc<Signal>,
    worker: JoinHandle<()>,
}

#[derive(Default)]
struct State {
    snapshot: MouseMacroSnapshot,
    recording: Option<Arc<Recording>>,
    operation: Option<Operation>,
    closed: bool,
}

impl State {
    fn changed(&mut self) -> MouseMacroSnapshot {
        self.snapshot.revision += 1;
        self.snapshot.clone()
    }

    fn owns(&self, signal: &Signal) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|current| std::ptr::eq(current.signal.as_ref(), signal))
    }
}

#[derive(Default)]
pub(crate) struct MouseMacro(Mutex<State>);

impl MouseMacro {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("无法锁定鼠标录制状态")
    }
}

enum Action {
    Record { control_window: isize },
    Play { repeats: u32 },
}

enum Work {
    Record {
        control_window: isize,
    },
    Play {
        recording: Arc<Recording>,
        repeats: u32,
    },
}

enum Finished {
    Recorded { recording: Recording, limited: bool },
    Empty,
    Cancelled,
    Playback { completed: bool },
}

fn emit(app: &AppHandle, snapshot: &MouseMacroSnapshot) {
    let _ = app.emit_to("main", STATE_CHANGED, snapshot);
}

fn require_main(window: &WebviewWindow) -> Result<&AppHandle, CommandError> {
    if window.label() == "main" {
        Ok(window.app_handle())
    } else {
        Err(CommandError::denied("只有工具箱主窗口能控制鼠标录制。"))
    }
}

fn start(app: &AppHandle, action: Action) -> Result<MouseMacroSnapshot, CommandError> {
    let _work = app_update::begin_work(app)?;
    let snapshot = shortcuts::while_not_recording(app, || {
        if auto_clicker::is_running(app) {
            return Err(CommandError::busy("请先停止鼠标连点。"));
        }
        let managed = app.state::<MouseMacro>();
        let mut state = managed.state();
        if state.closed || state.operation.is_some() {
            return Err(CommandError::busy("请先结束当前鼠标录制或播放。"));
        }
        let (work, phase, playback) = match action {
            Action::Record { control_window } => {
                (Work::Record { control_window }, Phase::ArmingRecord, None)
            }
            Action::Play { repeats } => {
                let recording = state
                    .recording
                    .clone()
                    .ok_or_else(|| CommandError::invalid("请先录制一段鼠标操作。"))?;
                (
                    Work::Play { recording, repeats },
                    Phase::ArmingPlay,
                    Some(PlaybackProgress {
                        iteration: 0,
                        repeats,
                    }),
                )
            }
        };

        let signal = Arc::new(Signal::new()?);
        let worker_signal = signal.clone();
        let worker_app = app.clone();
        let worker = thread::Builder::new()
            .name("mouse-macro".into())
            .spawn(move || {
                let result = match work {
                    Work::Record { control_window } => {
                        native::record(&worker_signal, control_window, || {
                            enter_phase(&worker_app, &worker_signal, Phase::Recording, None)
                        })
                    }
                    Work::Play { recording, repeats } => {
                        native::play(&worker_signal, &recording, repeats, |iteration| {
                            enter_phase(
                                &worker_app,
                                &worker_signal,
                                Phase::Playing,
                                Some(iteration),
                            )
                        })
                    }
                };
                finish(&worker_app, &worker_signal, result);
            })
            .map_err(|_| CommandError::unavailable("无法启动鼠标录制线程。"))?;

        state.operation = Some(Operation { signal, worker });
        state.snapshot.phase = phase;
        state.snapshot.playback = playback;
        state.snapshot.notice = None;
        state.snapshot.error = None;
        Ok(state.changed())
    })?;
    emit(app, &snapshot);
    Ok(snapshot)
}

fn enter_phase(app: &AppHandle, signal: &Signal, phase: Phase, iteration: Option<u32>) {
    let managed = app.state::<MouseMacro>();
    let mut state = managed.state();
    if !state.owns(signal) || state.snapshot.phase == Phase::Stopping {
        return;
    }
    state.snapshot.phase = phase;
    if let (Some(progress), Some(iteration)) = (&mut state.snapshot.playback, iteration) {
        progress.iteration = iteration;
    }
    let snapshot = state.changed();
    drop(state);
    emit(app, &snapshot);
}

fn finish(app: &AppHandle, signal: &Signal, outcome: Result<Finished, CommandError>) {
    let managed = app.state::<MouseMacro>();
    let mut state = managed.state();
    if !state.owns(signal) {
        return;
    }
    state.operation = None;
    state.snapshot.phase = Phase::Idle;
    state.snapshot.playback = None;
    let notice = match outcome {
        Ok(Finished::Recorded { recording, limited }) => {
            state.snapshot.recording = Some(recording.summary());
            state.recording = Some(Arc::new(recording));
            Some(if limited {
                "录制已结束。本次达到 2 分钟或动作数上限。"
            } else {
                "录制完成，可以播放。"
            })
        }
        Ok(Finished::Empty) => Some("这次没有录到鼠标动作。"),
        Ok(Finished::Cancelled) => Some("已取消倒计时。"),
        Ok(Finished::Playback { completed: true }) => Some("播放完成。"),
        Ok(Finished::Playback { completed: false }) => Some("播放已停止。"),
        Err(error) => {
            state.snapshot.error = Some(error);
            None
        }
    };
    state.snapshot.notice = notice.map(str::to_owned);
    let snapshot = state.changed();
    drop(state);
    emit(app, &snapshot);
}

pub(crate) fn is_active(app: &AppHandle) -> bool {
    app.try_state::<MouseMacro>()
        .is_some_and(|managed| managed.state().operation.is_some())
}

fn request_stop(mouse_macro: &MouseMacro) -> (MouseMacroSnapshot, bool) {
    let mut state = mouse_macro.state();
    if let Some(operation) = &state.operation
        && state.snapshot.phase != Phase::Stopping
    {
        operation.signal.stop();
        state.snapshot.phase = Phase::Stopping;
        return (state.changed(), true);
    }
    (state.snapshot.clone(), false)
}

pub(crate) fn stop(app: &AppHandle) {
    if let Some(managed) = app.try_state::<MouseMacro>() {
        let (snapshot, changed) = request_stop(&managed);
        if changed {
            emit(app, &snapshot);
        }
    }
}

pub(crate) fn shutdown(app: &AppHandle) {
    let Some(managed) = app.try_state::<MouseMacro>() else {
        return;
    };
    let mut state = managed.state();
    state.closed = true;
    let active = state.operation.take();
    drop(state);
    if let Some(operation) = active {
        operation.signal.stop();
        let _ = operation.worker.join();
    }
}

#[tauri::command]
pub(crate) fn mouse_macro_get(window: WebviewWindow) -> Result<MouseMacroSnapshot, CommandError> {
    let app = require_main(&window)?;
    let snapshot = app.state::<MouseMacro>().state().snapshot.clone();
    emit(app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn mouse_macro_record(
    window: WebviewWindow,
) -> Result<MouseMacroSnapshot, CommandError> {
    let app = require_main(&window)?;
    let control_window = window
        .hwnd()
        .map_err(|_| CommandError::unavailable("无法读取工具箱主窗口。"))?
        .0 as isize;
    start(app, Action::Record { control_window })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlayRequest {
    repeats: u32,
}

#[tauri::command]
pub(crate) fn mouse_macro_play(
    window: WebviewWindow,
    request: PlayRequest,
) -> Result<MouseMacroSnapshot, CommandError> {
    let app = require_main(&window)?;
    if !(1..=100).contains(&request.repeats) {
        return Err(CommandError::invalid("播放次数必须为 1 到 100 的整数。"));
    }
    start(
        app,
        Action::Play {
            repeats: request.repeats,
        },
    )
}

#[tauri::command]
pub(crate) fn mouse_macro_stop(window: WebviewWindow) -> Result<MouseMacroSnapshot, CommandError> {
    let app = require_main(&window)?;
    let (snapshot, _) = request_stop(&app.state::<MouseMacro>());
    emit(app, &snapshot);
    Ok(snapshot)
}
