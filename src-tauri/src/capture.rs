pub(crate) mod desktop;
mod live;
pub(crate) mod longshot;
pub(crate) mod recording;
pub(crate) mod selection;

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, async_runtime,
    ipc::Response, webview::Color,
};

use crate::{
    app_update, compact,
    image_tools::{
        ImageRef, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE, collage, grant_current_image, ocr_languages,
        release_image_owner, store_image,
    },
    toolbox_error::CommandError,
};
use desktop::{Display, MAX_DESKTOP_PIXELS, MAX_PREVIEW_EDGE, Rect};

const CAPTURE_CHANGED: &str = "toolbox-capture-changed";
const PREPARE_TIMEOUT: Duration = Duration::from_secs(30);
const INTERACTION_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const MONITOR_INTERVAL: Duration = Duration::from_millis(400);
const MAX_CONCURRENT_PREVIEWS: usize = 4;

#[derive(Clone, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Preparing,
    Selecting,
    Editing,
    Finished,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum CapturePurpose {
    #[default]
    Screenshot,
    Recording,
    Collage,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
struct MonitorSnapshot {
    monitor_id: String,
    bounds_px: Rect,
    work_area_px: Rect,
    scale_factor: f64,
    preview_width_px: u32,
    preview_height_px: u32,
}

impl MonitorSnapshot {
    fn new(index: usize, display: &Display) -> Self {
        Self {
            monitor_id: format!("monitor-{index}"),
            bounds_px: display.bounds,
            work_area_px: display.work_area,
            scale_factor: f64::from(display.dpi) / 96.0,
            preview_width_px: display.bounds.width,
            preview_height_px: display.bounds.height,
        }
    }
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CaptureSnapshot {
    session_id: String,
    revision: u64,
    state: Phase,
    purpose: CapturePurpose,
    topology_epoch: u64,
    monitors: Vec<MonitorSnapshot>,
    snap_windows: Vec<Rect>,
    selection: Option<Rect>,
    editor_monitor_id: Option<String>,
    editor_bounds_px: Option<Rect>,
    image: Option<ImageRef>,
    error: Option<CommandError>,
}

struct FrozenDesktop {
    displays: Vec<Display>,
    frames: Vec<desktop::Frame>,
}

struct HiddenWindow {
    label: String,
    handle: isize,
}

struct CaptureSession {
    snapshot: CaptureSnapshot,
    serial: u64,
    overlay_labels: Vec<String>,
    frozen: Option<Arc<FrozenDesktop>>,
    hidden: Vec<HiddenWindow>,
    tracking_selection: bool,
    committing: bool,
    live: Option<live::Lease>,
    focus_index: usize,
    revealed: HashSet<String>,
    deadline: Instant,
}

impl CaptureSession {
    fn new(serial: u64, now: Instant, purpose: CapturePurpose) -> Self {
        Self {
            snapshot: CaptureSnapshot {
                session_id: format!("capture-{serial}"),
                revision: 1,
                state: Phase::Preparing,
                purpose,
                topology_epoch: serial,
                monitors: Vec::new(),
                snap_windows: Vec::new(),
                selection: None,
                editor_monitor_id: None,
                editor_bounds_px: None,
                image: None,
                error: None,
            },
            serial,
            overlay_labels: Vec::new(),
            frozen: None,
            hidden: Vec::new(),
            tracking_selection: false,
            committing: false,
            live: None,
            focus_index: 0,
            revealed: HashSet::new(),
            deadline: now + PREPARE_TIMEOUT,
        }
    }

    fn timeout(&self, now: Instant) -> Option<CommandError> {
        (now >= self.deadline).then(|| match self.snapshot.state {
            Phase::Preparing => CommandError::io("准备截图超时，已停止准备。请重试。"),
            _ => CommandError::cancelled("选区等待超时，已关闭截图。"),
        })
    }

    fn start_selection(&mut self, now: Instant) -> Result<CaptureSnapshot, CommandError> {
        if let Some(error) = self.timeout(now) {
            return Err(error);
        }
        self.deadline = now + INTERACTION_TIMEOUT;
        self.snapshot.state = Phase::Selecting;
        self.snapshot.revision += 1;
        Ok(self.snapshot.clone())
    }

    fn owns(&self, label: &str) -> bool {
        self.overlay_labels.iter().any(|overlay| overlay == label)
    }

    fn overlay_monitor(&self, label: &str) -> Result<&MonitorSnapshot, CommandError> {
        self.overlay_labels
            .iter()
            .position(|overlay| overlay == label)
            .and_then(|index| self.snapshot.monitors.get(index))
            .ok_or_else(|| CommandError::denied("此窗口不属于当前截图会话。"))
    }

    fn editor_index(&self) -> Option<usize> {
        let monitor_id = self.snapshot.editor_monitor_id.as_deref()?;
        self.snapshot
            .monitors
            .iter()
            .position(|monitor| monitor.monitor_id == monitor_id)
    }

    fn editor_above(&self, label: &str) -> Option<&str> {
        if self.snapshot.state != Phase::Editing || self.live.is_some() {
            return None;
        }
        let owner = self.overlay_labels.get(self.editor_index()?)?;
        if owner == label {
            return None;
        }
        let monitor = self.overlay_monitor(label).ok()?;
        self.snapshot
            .editor_bounds_px?
            .intersection(monitor.bounds_px)?;
        Some(owner)
    }

    fn authorize(&self, label: &str, workspace_allowed: bool) -> Result<(), CommandError> {
        if (workspace_allowed && label == "main") || self.owns(label) {
            Ok(())
        } else {
            Err(CommandError::denied("此窗口不属于当前截图会话。"))
        }
    }

    fn expect(&self, phase: Phase, revision: u64) -> Result<(), CommandError> {
        if self.snapshot.state != phase || self.snapshot.revision != revision {
            return Err(CommandError::stale("截图状态已变化，请刷新后重试。"));
        }
        if self.committing {
            return Err(CommandError::busy("正在生成选区图片，请稍候。"));
        }
        if self.live.is_some() {
            return Err(CommandError::busy("请先结束选区的长截图或录屏。"));
        }
        Ok(())
    }

    fn reveal_overlay(
        &mut self,
        label: &str,
        revision: u64,
    ) -> Result<(usize, bool), CommandError> {
        self.authorize(label, false)?;
        if !matches!(self.snapshot.state, Phase::Selecting | Phase::Editing) {
            return Err(CommandError::stale("截图状态已变化，请刷新后重试。"));
        }
        if self.live.is_some() {
            return Err(CommandError::busy("请先结束选区的长截图或录屏。"));
        }
        if revision > self.snapshot.revision {
            return Err(CommandError::stale("截图状态已变化，请刷新后重试。"));
        }
        let index = self
            .overlay_labels
            .iter()
            .position(|overlay| overlay == label)
            .ok_or_else(|| CommandError::denied("此窗口不属于当前截图会话。"))?;
        let newly_revealed = self.revealed.insert(label.to_owned());
        Ok((index, newly_revealed))
    }
}

struct EndedCapture {
    snapshot: CaptureSnapshot,
    overlays: Vec<String>,
}

#[derive(Default)]
struct Registry {
    active: Option<CaptureSession>,
    last: Option<EndedCapture>,
    next_serial: u64,
    preparing: Option<u64>,
    restoring: Option<u64>,
    closing: bool,
}

impl Registry {
    fn busy(&self) -> bool {
        self.active.is_some() || self.preparing.is_some() || self.restoring.is_some()
    }
}

#[derive(Default)]
pub(crate) struct CaptureManager {
    registry: Mutex<Registry>,
    previews: AtomicUsize,
    capabilities: Mutex<Option<serde_json::Value>>,
}

fn no_session() -> CommandError {
    CommandError::cancelled("截图会话已结束或不可用。")
}

fn display_changed() -> CommandError {
    CommandError::new("DISPLAY_CHANGED", "显示器布局已变化，请重新截图。", true)
}

fn registry(manager: &CaptureManager) -> Result<MutexGuard<'_, Registry>, CommandError> {
    manager
        .registry
        .lock()
        .map_err(|_| CommandError::unavailable("截图会话暂不可用。"))
}

pub(crate) fn require_idle_for_update(app: &AppHandle) -> Result<(), CommandError> {
    let manager = app.state::<CaptureManager>();
    let registered = registry(&manager)?;
    if registered.closing || registered.busy() {
        return Err(CommandError::busy(
            "请先结束截图、长截图或录屏，再安装更新。",
        ));
    }
    Ok(())
}

pub(crate) fn with_main<R: Send + 'static>(
    app: &AppHandle,
    operation: impl FnOnce(&AppHandle) -> Result<R, CommandError> + Send + 'static,
) -> impl Future<Output = Result<R, CommandError>> {
    let app = app.clone();
    async move {
        let (finished, mut result) = async_runtime::channel(1);
        let handle = app.clone();
        app.run_on_main_thread(move || {
            let _ = finished.try_send(operation(&handle));
        })
        .map_err(|_| CommandError::unavailable("无法访问工具箱的窗口线程。"))?;
        result
            .recv()
            .await
            .ok_or_else(|| CommandError::unavailable("窗口操作已退出。"))?
    }
}

fn publish(app: &AppHandle, snapshot: &CaptureSnapshot, overlays: &[String]) {
    let _ = app.emit_to("main", CAPTURE_CHANGED, snapshot);
    for overlay in overlays {
        let _ = app.emit_to(overlay.as_str(), CAPTURE_CHANGED, snapshot);
    }
}

fn edit_active<'a>(
    registered: &'a mut Registry,
    session_id: &str,
) -> Result<&'a mut CaptureSession, CommandError> {
    registered
        .active
        .as_mut()
        .filter(|active| active.snapshot.session_id == session_id)
        .ok_or_else(no_session)
}

fn check_serial(
    registered: &mut Registry,
    serial: u64,
) -> Result<&mut CaptureSession, CommandError> {
    registered
        .active
        .as_mut()
        .filter(|active| active.serial == serial)
        .ok_or_else(no_session)
}

fn hide_own_windows(app: &AppHandle, serial: u64) -> Result<(), CommandError> {
    let manager = app.state::<CaptureManager>();
    let mut registered = registry(&manager)?;
    let active = check_serial(&mut registered, serial)?;
    let main = app
        .get_webview_window("main")
        .ok_or_else(|| CommandError::unavailable("设置主窗口已关闭。"))?;
    compact::suspend_for_capture(&main, serial).map_err(CommandError::io)?;
    for (label, window) in app.webview_windows() {
        if label == "main" || label.starts_with("capture-") {
            continue;
        }
        let handle = window
            .hwnd()
            .map_err(|_| CommandError::io("无法排除工具箱窗口。"))?
            .0;
        if desktop::needs_hide(handle) {
            active.hidden.push(HiddenWindow {
                label,
                handle: handle as isize,
            });
            desktop::set_visibility(handle, false)?;
        }
    }
    Ok(())
}

fn cleanup_windows(app: &AppHandle, ended: CaptureSession, focus_collage: bool) {
    for label in &ended.overlay_labels {
        if let Some(window) = app.get_webview_window(label)
            && let Err(error) = desktop::hide_overlay(&window)
        {
            eprintln!("截图后未能隐藏选区窗口 {label}：{}", error.message);
            if let Err(error) = window.destroy() {
                eprintln!("截图后未能销毁选区窗口 {label}：{error}");
            }
        }
        release_image_owner(app, label);
    }
    for hidden in ended.hidden {
        if let Some(window) = app.get_webview_window(&hidden.label)
            && let Ok(handle) = window.hwnd()
            && handle.0 as isize == hidden.handle
            && let Err(error) = desktop::set_visibility(handle.0, true)
        {
            eprintln!("截图后未能恢复工具箱窗口：{}", error.message);
        }
    }
    if let Err(error) = compact::resume_after_capture(app, ended.serial) {
        eprintln!("截图后未能恢复时区窗口：{error}");
    }
    if focus_collage && let Err(error) = collage::focus_if_open(app) {
        eprintln!("截图后未能恢复拼图工作台：{}", error.message);
    }
    let manager = app.state::<CaptureManager>();
    if let Ok(mut registered) = registry(&manager)
        && registered.restoring == Some(ended.serial)
    {
        registered.restoring = None;
    }
}

enum End {
    Finish(ImageRef),
    FinishInCollage,
    Cancel,
    Fail(CommandError),
}

fn end_session(
    app: &AppHandle,
    serial: u64,
    action: impl FnOnce(&CaptureSession) -> Result<End, CommandError>,
) -> Result<CaptureSnapshot, CommandError> {
    let manager = app.state::<CaptureManager>();
    let mut registered = registry(&manager)?;
    let end = action(check_serial(&mut registered, serial)?)?;
    let mut active = registered.active.take().ok_or_else(no_session)?;
    let focus_collage = !registered.closing
        && (active.snapshot.purpose == CapturePurpose::Collage
            || matches!(end, End::FinishInCollage));
    active.live = None;
    active.snapshot.revision += 1;
    match end {
        End::Finish(image) => {
            active.snapshot.state = Phase::Finished;
            active.snapshot.image = Some(image);
        }
        End::FinishInCollage => {
            active.snapshot.state = Phase::Finished;
            active.snapshot.image = None;
        }
        End::Cancel => {
            active.snapshot.state = Phase::Cancelled;
            active.snapshot.image = None;
        }
        End::Fail(error) => {
            active.snapshot.state = Phase::Failed;
            active.snapshot.image = None;
            active.snapshot.error = Some(error);
        }
    }
    let snapshot = active.snapshot.clone();
    registered.restoring = Some(serial);
    registered.last = Some(EndedCapture {
        snapshot: snapshot.clone(),
        overlays: active.overlay_labels.clone(),
    });
    drop(registered);
    for label in &active.overlay_labels {
        recording::window_closed(app, label);
    }
    publish(app, &snapshot, &active.overlay_labels);
    let handle = app.clone();
    app.run_on_main_thread(move || cleanup_windows(&handle, active, focus_collage))
        .map_err(|_| CommandError::unavailable("截图结束时窗口线程已退出。"))?;
    Ok(snapshot)
}

fn verify_display(expected: &[Display]) -> Result<(), CommandError> {
    if desktop::displays().is_ok_and(|observed| observed == expected) {
        Ok(())
    } else {
        Err(display_changed())
    }
}

fn raise_overlays_above_taskbar(app: &AppHandle, serial: u64) {
    let (labels, editor_label) = {
        let manager = app.state::<CaptureManager>();
        let Ok(mut registered) = registry(&manager) else {
            return;
        };
        let Ok(active) = check_serial(&mut registered, serial) else {
            return;
        };
        if active.live.is_some()
            || !matches!(active.snapshot.state, Phase::Selecting | Phase::Editing)
        {
            return;
        }
        let editor_label = active
            .editor_index()
            .and_then(|index| active.overlay_labels.get(index).cloned());
        (active.overlay_labels.clone(), editor_label)
    };
    for label in &labels {
        if let Some(window) = app.get_webview_window(label) {
            let _ = desktop::raise_overlay(&window);
        }
    }
    if let Some(label) = editor_label
        && let Some(editor) = app.get_webview_window(&label)
    {
        let _ = desktop::raise_overlay(&editor);
    }
}

fn start_watcher(app: &AppHandle, serial: u64, displays: Vec<Display>) -> Result<(), CommandError> {
    let app = app.clone();
    thread::Builder::new()
        .name("capture-displays".to_owned())
        .spawn(move || {
            loop {
                thread::sleep(MONITOR_INTERVAL);
                let state = {
                    let manager = app.state::<CaptureManager>();
                    registry(&manager).ok().and_then(|mut registered| {
                        check_serial(&mut registered, serial).ok().map(|active| {
                            let guard = active.live.is_none()
                                && matches!(
                                    active.snapshot.state,
                                    Phase::Selecting | Phase::Editing
                                );
                            let labels = if guard {
                                active.overlay_labels.clone()
                            } else {
                                Vec::new()
                            };
                            (active.deadline, labels)
                        })
                    })
                };
                let Some((deadline, guard_labels)) = state else {
                    return;
                };
                if Instant::now() >= deadline {
                    if end_session(&app, serial, |active| {
                        active
                            .timeout(Instant::now())
                            .map(End::Fail)
                            .ok_or_else(no_session)
                    })
                    .is_ok()
                    {
                        return;
                    }
                } else if let Err(error) = verify_display(&displays) {
                    let _ = end_session(&app, serial, |_| Ok(End::Fail(error)));
                    return;
                }
                if !guard_labels.is_empty() {
                    let windows: Vec<WebviewWindow> = guard_labels
                        .iter()
                        .filter_map(|label| app.get_webview_window(label))
                        .collect();
                    if desktop::any_overlay_below_taskbar(&windows) {
                        let handle = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            raise_overlays_above_taskbar(&handle, serial);
                        });
                    }
                }
            }
        })
        .map_err(|_| CommandError::io("无法监视截图期间的显示器变化。"))?;
    Ok(())
}

fn build_overlay(app: &AppHandle, label: &str) -> Result<WebviewWindow, CommandError> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("/capture.html".into()))
        .title("截图选区")
        .decorations(false)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .transparent(true)
        .visible(false)
        .focused(false)
        .disable_drag_drop_handler()
        .background_color(Color(0, 0, 0, 0))
        .build()
        .map_err(|_| CommandError::io("无法创建截图选区窗口。"))
}

async fn prepare(app: &AppHandle, serial: u64) -> Result<(), CommandError> {
    let displays = desktop::displays()?;
    start_watcher(app, serial, displays.clone())?;
    let mut dismissed = false;
    for _ in 0..10 {
        let hit = with_main(app, move |_| Ok(desktop::dismiss_shell_flyout())).await?;
        if !hit {
            break;
        }
        dismissed = true;
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    if dismissed {
        // Let the flyout finish its close animation so it is not frozen into the snapshot.
        tokio::time::sleep(Duration::from_millis(320)).await;
    }
    with_main(app, move |app| hide_own_windows(app, serial)).await?;
    let (frozen, snap_windows) = async_runtime::spawn_blocking(move || {
        let frames = desktop::freeze(&displays)?;
        let snap_windows = desktop::snap_windows(&displays);
        verify_display(&displays)?;
        Ok::<_, CommandError>((Arc::new(FrozenDesktop { displays, frames }), snap_windows))
    })
    .await
    .map_err(|_| CommandError::io("冻结桌面任务异常退出。"))??;
    let labels = {
        let manager = app.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = check_serial(&mut registered, serial)?;
        active.overlay_labels = (0..frozen.displays.len())
            .map(|index| format!("capture-{index}"))
            .collect();
        active.snapshot.monitors = frozen
            .displays
            .iter()
            .enumerate()
            .map(|(index, display)| MonitorSnapshot::new(index, display))
            .collect();
        active.snapshot.snap_windows = snap_windows;
        active.frozen = Some(frozen.clone());
        active.snapshot.revision += 1;
        active.overlay_labels.clone()
    };
    let displays = frozen.displays.clone();
    drop(frozen);
    let app_for_build = app.clone();
    async_runtime::spawn_blocking(move || {
        for label in &labels {
            let manager = app_for_build.state::<CaptureManager>();
            check_serial(&mut *registry(&manager)?, serial)?;
            if app_for_build.get_webview_window(label).is_some() {
                continue;
            }
            let window = build_overlay(&app_for_build, label)?;
            if check_serial(&mut *registry(&manager)?, serial).is_err() {
                let _ = window.destroy();
                return Err(no_session());
            }
        }
        Ok::<_, CommandError>(())
    })
    .await
    .map_err(|_| CommandError::io("创建选区窗口任务异常退出。"))??;
    verify_display(&displays)?;
    with_main(app, move |app| {
        let manager = app.state::<CaptureManager>();
        let labels = {
            let mut registered = registry(&manager)?;
            check_serial(&mut registered, serial)?
                .overlay_labels
                .clone()
        };
        for (label, display) in labels.iter().zip(&displays) {
            let window = app.get_webview_window(label).ok_or_else(no_session)?;
            desktop::position_selection(&window, display.bounds)?;
        }
        for (label, window) in app.webview_windows() {
            if label.starts_with("capture-")
                && !labels.iter().any(|active| active == &label)
                && let Ok(handle) = window.hwnd()
            {
                let _ = desktop::set_visibility(handle.0, false);
            }
        }
        let focus_index = desktop::focused_display(&displays);
        let snapshot = {
            let mut registered = registry(&manager)?;
            let active = check_serial(&mut registered, serial)?;
            active.focus_index = focus_index;
            active.start_selection(Instant::now())?
        };
        publish(app, &snapshot, &labels);
        Ok(())
    })
    .await
}

fn begin(app: &AppHandle, purpose: CapturePurpose) -> Result<CaptureSnapshot, CommandError> {
    let _work = app_update::begin_work(app)?;
    if app.get_webview_window("main").is_none() {
        return Err(CommandError::unavailable("设置主窗口已关闭。"));
    }
    let manager = app.state::<CaptureManager>();
    let mut registered = registry(&manager)?;
    if registered.closing {
        return Err(CommandError::unavailable("工具箱正在退出。"));
    }
    if registered.busy() {
        return Err(CommandError::busy("请先完成或取消当前截图。"));
    }
    registered.next_serial += 1;
    let serial = registered.next_serial;
    let session = CaptureSession::new(serial, Instant::now(), purpose);
    let snapshot = session.snapshot.clone();
    registered.preparing = Some(serial);
    registered.active = Some(session);
    drop(registered);
    publish(app, &snapshot, &[]);
    let app = app.clone();
    async_runtime::spawn(async move {
        if let Err(error) = prepare(&app, serial).await {
            let _ = end_session(&app, serial, |_| Ok(End::Fail(error)));
        }
        let manager = app.state::<CaptureManager>();
        if let Ok(mut registered) = registry(&manager)
            && registered.preparing == Some(serial)
        {
            registered.preparing = None;
        }
    });
    Ok(snapshot)
}

pub(crate) fn via_shortcut(app: &AppHandle) {
    let _ = begin(app, CapturePurpose::Screenshot);
}

pub(crate) fn window_closed(app: &AppHandle, label: &str) {
    let manager = app.state::<CaptureManager>();
    let serial = registry(&manager).ok().and_then(|registered| {
        registered
            .active
            .as_ref()
            .filter(|active| label == "main" || active.owns(label))
            .map(|active| active.serial)
    });
    if let Some(serial) = serial {
        let _ = end_session(app, serial, |_| Ok(End::Cancel));
    }
}

pub(crate) fn shutdown(app: &AppHandle) {
    let manager = app.state::<CaptureManager>();
    if let Ok(mut registered) = registry(&manager) {
        registered.closing = true;
    }
    window_closed(app, "main");
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BeginRequest {
    target: BeginTarget,
    delay_ms: u32,
    include_cursor: bool,
    #[serde(default)]
    purpose: CapturePurpose,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BeginTarget {
    kind: String,
}

#[tauri::command]
pub(crate) fn capture_begin(
    window: WebviewWindow,
    request: BeginRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let allowed = match request.purpose {
        CapturePurpose::Collage => window.label() == "collage",
        _ => window.label() == "main",
    };
    if !allowed {
        return Err(CommandError::denied("当前窗口不能开始此截图。"));
    }
    if request.target.kind != "region" || request.delay_ms != 0 || request.include_cursor {
        return Err(CommandError::unavailable(
            "当前只支持立即框选截图，不含鼠标光标。",
        ));
    }
    begin(window.app_handle(), request.purpose)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SessionRequest {
    session_id: String,
}

#[tauri::command]
pub(crate) fn capture_get(
    window: WebviewWindow,
    request: SessionRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let manager = window.state::<CaptureManager>();
    let registered = registry(&manager)?;
    if let Some(active) = registered
        .active
        .as_ref()
        .filter(|active| active.snapshot.session_id == request.session_id)
    {
        active.authorize(window.label(), true)?;
        return Ok(active.snapshot.clone());
    }
    let ended = registered
        .last
        .as_ref()
        .filter(|last| last.snapshot.session_id == request.session_id)
        .ok_or_else(no_session)?;
    if window.label() == "main" || ended.overlays.iter().any(|label| label == window.label()) {
        Ok(ended.snapshot.clone())
    } else {
        Err(CommandError::denied("此窗口不属于该截图会话。"))
    }
}

#[tauri::command]
pub(crate) fn capture_overlay_get(
    window: WebviewWindow,
) -> Result<Option<CaptureSnapshot>, CommandError> {
    if !window.label().starts_with("capture-") {
        return Err(CommandError::denied("此窗口不是截图选区窗口。"));
    }
    let manager = window.state::<CaptureManager>();
    let registered = registry(&manager)?;
    Ok(registered
        .active
        .as_ref()
        .filter(|active| active.owns(window.label()))
        .map(|active| active.snapshot.clone()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SelectionReadyRequest {
    session_id: String,
    expected_revision: u64,
}

#[tauri::command]
pub(crate) async fn capture_selection_ready(
    window: WebviewWindow,
    request: SelectionReadyRequest,
) -> Result<(), CommandError> {
    let label = window.label().to_owned();
    with_main(window.app_handle(), move |app| {
        let manager = app.state::<CaptureManager>();
        let (focus, newly_revealed, editor) = {
            let mut registered = registry(&manager)?;
            let active = edit_active(&mut registered, &request.session_id)?;
            let (index, newly_revealed) =
                active.reveal_overlay(&label, request.expected_revision)?;
            (
                active.snapshot.state == Phase::Selecting && index == active.focus_index,
                newly_revealed,
                active.editor_above(&label).map(str::to_owned),
            )
        };
        let window = app.get_webview_window(&label).ok_or_else(no_session)?;
        if newly_revealed {
            desktop::present_overlay(&window, focus)?;
            if let Some(editor) = editor.and_then(|label| app.get_webview_window(&label)) {
                desktop::raise_overlay(&editor)?;
            }
        }
        desktop::repaint_selection(&window);
        Ok(())
    })
    .await
}

pub(crate) fn overlay_focused(app: &AppHandle, label: &str) {
    let manager = app.state::<CaptureManager>();
    let editor = {
        // Window operations can report focus changes while holding the session lock.
        let Ok(registered) = manager.registry.try_lock() else {
            return;
        };
        registered
            .active
            .as_ref()
            .and_then(|active| active.editor_above(label))
            .map(str::to_owned)
    };
    if let Some(editor) = editor.and_then(|label| app.get_webview_window(&label)) {
        let _ = desktop::raise_overlay(&editor);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ReadRequest {
    session_id: String,
    monitor_id: String,
    max_edge_px: u32,
}

struct PreviewPermit<'a>(&'a AtomicUsize);

impl Drop for PreviewPermit<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

#[tauri::command]
pub(crate) async fn capture_read(
    window: WebviewWindow,
    request: ReadRequest,
) -> Result<Response, CommandError> {
    if request.max_edge_px == 0 {
        return Err(CommandError::invalid("预览尺寸必须大于零。"));
    }
    let (frozen, bound_index) = {
        let manager = window.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = edit_active(&mut registered, &request.session_id)?;
        let bound_index = active
            .overlay_labels
            .iter()
            .position(|label| label == window.label())
            .filter(|index| {
                active
                    .snapshot
                    .monitors
                    .get(*index)
                    .is_some_and(|monitor| monitor.monitor_id == request.monitor_id)
            })
            .ok_or_else(|| CommandError::denied("截图窗口只能读取自身显示器的冻结预览。"))?;
        (active.frozen.clone().ok_or_else(no_session)?, bound_index)
    };
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    let session_id = request.session_id;
    let bmp = async_runtime::spawn_blocking(move || {
        let manager = app.state::<CaptureManager>();
        manager
            .previews
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_CONCURRENT_PREVIEWS).then_some(count + 1)
            })
            .map_err(|_| CommandError::busy("正在读取截图预览，请稍候。"))?;
        let _permit = PreviewPermit(&manager.previews);
        let source = frozen.frames.get(bound_index).ok_or_else(no_session)?;
        let bmp = source.bmp_bytes();
        edit_active(&mut *registry(&manager)?, &session_id)?.authorize(&label, false)?;
        Ok::<_, CommandError>(bmp)
    })
    .await
    .map_err(|_| CommandError::io("截图预览任务异常退出。"))??;
    Ok(Response::new(bmp))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UpdateRequest {
    session_id: String,
    expected_revision: u64,
    topology_epoch: u64,
    selection: Rect,
}

#[tauri::command]
pub(crate) fn capture_update(
    window: WebviewWindow,
    request: UpdateRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let manager = window.state::<CaptureManager>();
    let mut registered = registry(&manager)?;
    let active = edit_active(&mut registered, &request.session_id)?;
    active.authorize(window.label(), false)?;
    if active.snapshot.topology_epoch != request.topology_epoch {
        return Err(display_changed());
    }
    active.expect(Phase::Selecting, request.expected_revision)?;
    desktop::selection_valid(
        request.selection,
        &active.frozen.as_ref().ok_or_else(no_session)?.displays,
    )?;
    if active.snapshot.selection == Some(request.selection) {
        return Ok(active.snapshot.clone());
    }
    active.snapshot.selection = Some(request.selection);
    active.snapshot.revision += 1;
    let snapshot = active.snapshot.clone();
    let labels = active.overlay_labels.clone();
    drop(registered);
    publish(window.app_handle(), &snapshot, &labels);
    Ok(snapshot)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CommitRequest {
    session_id: String,
    expected_revision: u64,
    topology_epoch: u64,
    selection: Rect,
}

#[tauri::command]
pub(crate) async fn capture_commit(
    window: WebviewWindow,
    request: CommitRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let (serial, frozen, selection, editor_monitor_id, monitor_bounds, editor_bounds) = {
        let manager = window.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = edit_active(&mut registered, &request.session_id)?;
        let monitor = active.overlay_monitor(window.label())?;
        let editor_monitor_id = monitor.monitor_id.clone();
        let monitor_bounds = monitor.bounds_px;
        if active.snapshot.topology_epoch != request.topology_epoch {
            return Err(display_changed());
        }
        active.expect(Phase::Selecting, request.expected_revision)?;
        if active.snapshot.purpose == CapturePurpose::Recording {
            return Err(CommandError::invalid("请使用当前选区准备录屏。"));
        }
        let frozen = active.frozen.clone().ok_or_else(no_session)?;
        desktop::selection_valid(request.selection, &frozen.displays)?;
        let editor_bounds = monitor_bounds.enclosing(request.selection)?;
        active.snapshot.selection = Some(request.selection);
        let selection = request.selection;
        active.committing = true;
        (
            active.serial,
            frozen,
            selection,
            editor_monitor_id,
            monitor_bounds,
            editor_bounds,
        )
    };
    let image = async_runtime::spawn_blocking(move || {
        verify_display(&frozen.displays)?;
        Ok::<_, CommandError>(desktop::crop(selection, &frozen.displays, &frozen.frames))
    })
    .await
    .map_err(|_| CommandError::io("生成选区任务异常退出。"))
    .and_then(|result| result);
    let app = window.app_handle();
    let image = match image {
        Ok(image) => image,
        Err(error) => {
            let _ = end_session(app, serial, |_| Ok(End::Fail(error.clone())));
            return Err(error);
        }
    };
    let label = window.label().to_owned();
    let result = with_main(app, move |app| {
        let manager = app.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = check_serial(&mut registered, serial)?;
        let image = store_image(app, image, &active.overlay_labels).inspect_err(|_| {
            active.committing = false;
        })?;
        if editor_bounds != monitor_bounds {
            let displays = &active.frozen.as_ref().ok_or_else(no_session)?.displays;
            verify_display(displays)?;
            let editor = app.get_webview_window(&label).ok_or_else(no_session)?;
            desktop::position_selection(&editor, editor_bounds)?;
            desktop::present_overlay(&editor, true)?;
        }
        active.committing = false;
        active.snapshot.state = Phase::Editing;
        active.snapshot.editor_monitor_id = Some(editor_monitor_id);
        active.snapshot.editor_bounds_px = Some(editor_bounds);
        active.snapshot.image = Some(image);
        active.snapshot.revision += 1;
        let snapshot = active.snapshot.clone();
        let labels = active.overlay_labels.clone();
        drop(registered);
        publish(app, &snapshot, &labels);
        Ok(snapshot)
    })
    .await;
    if let Err(error) = &result {
        let _ = end_session(app, serial, |active| {
            active
                .committing
                .then(|| End::Fail(error.clone()))
                .ok_or_else(no_session)
        });
    }
    result
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FinishRequest {
    session_id: String,
    expected_revision: u64,
    image: ImageRef,
    #[serde(default)]
    destination: FinishDestination,
}

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum FinishDestination {
    #[default]
    Workspace,
    Collage,
}

#[tauri::command]
pub(crate) async fn capture_finish(
    window: WebviewWindow,
    request: FinishRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let app = window.app_handle().clone();
    let serial = {
        let manager = window.state::<CaptureManager>();
        let mut registered = registry(&manager)?;
        let active = edit_active(&mut registered, &request.session_id)?;
        validate_finish(active, window.label(), &request)?;
        active.serial
    };
    if request.destination == FinishDestination::Collage {
        return async_runtime::spawn_blocking(move || {
            collage::prepare_window(&app)?;
            end_session(&app, serial, |active| {
                validate_finish(active, window.label(), &request)?;
                collage::save_from_owner(
                    &app,
                    window.label(),
                    &request.image,
                    collage::CollageSource::Capture,
                    "区域截图".into(),
                )?;
                Ok(End::FinishInCollage)
            })
        })
        .await
        .map_err(|_| CommandError::unavailable("截图加入拼图的任务已退出。"))?;
    }
    end_session(&app, serial, |active| {
        validate_finish(active, window.label(), &request)?;
        grant_current_image(&app, &request.image, window.label(), "main")?;
        Ok(End::Finish(request.image))
    })
}

fn validate_finish(
    active: &CaptureSession,
    owner: &str,
    request: &FinishRequest,
) -> Result<(), CommandError> {
    active.authorize(owner, false)?;
    active.expect(Phase::Editing, request.expected_revision)?;
    if active
        .snapshot
        .image
        .as_ref()
        .is_none_or(|image| image.asset_id != request.image.asset_id)
    {
        return Err(CommandError::denied("这张图不属于当前截图会话。"));
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn capture_cancel(
    window: WebviewWindow,
    request: SessionRequest,
) -> Result<CaptureSnapshot, CommandError> {
    let current = capture_get(
        window.clone(),
        SessionRequest {
            session_id: request.session_id.clone(),
        },
    )?;
    if matches!(
        current.state,
        Phase::Finished | Phase::Cancelled | Phase::Failed
    ) {
        return Ok(current);
    }
    let result = end_session(window.app_handle(), current.topology_epoch, |active| {
        active.authorize(window.label(), true)?;
        Ok(End::Cancel)
    });
    match result {
        Err(error) if error.code == "CANCELLED" => capture_get(window, request),
        other => other,
    }
}

#[tauri::command]
pub(crate) async fn capabilities(window: WebviewWindow) -> Result<serde_json::Value, CommandError> {
    if window.label() != "main" && !window.label().starts_with("capture-") {
        return Err(CommandError::denied("此窗口不能读取工具箱能力。"));
    }
    let app = window.app_handle().clone();
    async_runtime::spawn_blocking(move || {
        let manager = app.state::<CaptureManager>();
        let mut cached = manager
            .capabilities
            .lock()
            .map_err(|_| CommandError::unavailable("无法读取工具箱能力。"))?;
        if let Some(value) = cached.as_ref() {
            return Ok(value.clone());
        }
        let value = detect_capabilities(&app);
        *cached = Some(value.clone());
        Ok(value)
    })
    .await
    .map_err(|_| CommandError::unavailable("无法读取工具箱能力。"))?
}

fn detect_capabilities(app: &AppHandle) -> serde_json::Value {
    let desktop = desktop::displays();
    let languages = ocr_languages(app);
    let mut disabled = serde_json::Map::new();
    if let Err(error) = &desktop {
        disabled.insert(
            "capture".into(),
            serde_json::Value::String(error.message.clone()),
        );
    }
    if languages.is_empty() {
        disabled.insert("ocr".into(), "没有可用的本地识字引擎和语言资源。".into());
    }
    let recording_formats = if desktop.is_ok() {
        recording::recording_formats()
    } else {
        &[]
    };
    if recording_formats.is_empty() {
        disabled.insert(
            "recording".into(),
            "当前桌面或 Windows 媒体组件不支持录屏。".into(),
        );
    }
    serde_json::json!({
        "captureModes": if desktop.is_ok() { vec!["region"] } else { vec![] },
        "imageFormats": ["png"],
        "recordingFormats": recording_formats,
        "ocrLanguages": languages,
        "disabledReasons": disabled,
        "limits": {
            "maxImagePixels": MAX_IMAGE_PIXELS,
            "maxImageSidePx": MAX_IMAGE_SIDE,
            "maxCaptureDesktopPixels": MAX_DESKTOP_PIXELS,
            "maxCapturePreviewEdgePx": MAX_PREVIEW_EDGE,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_overlays_cannot_extend_a_timed_out_preparation() {
        let now = Instant::now();
        let mut session = CaptureSession::new(1, now, CapturePurpose::Screenshot);
        let error = session.start_selection(now + PREPARE_TIMEOUT).unwrap_err();
        assert_eq!(error.code, "IO_FAILED");
        assert!(error.retryable);
        assert_eq!(session.snapshot.state, Phase::Preparing);
        assert_eq!(session.snapshot.revision, 1);
    }

    #[test]
    fn a_ready_selection_gets_its_own_deadline() {
        let now = Instant::now();
        let mut session = CaptureSession::new(1, now, CapturePurpose::Screenshot);
        let ready_at = now + Duration::from_secs(5);
        let ready = session.start_selection(ready_at).unwrap();
        assert_eq!(ready.state, Phase::Selecting);
        assert_eq!(ready.revision, 2);
        assert!(session.timeout(now + PREPARE_TIMEOUT).is_none());
        assert_eq!(
            session
                .timeout(ready_at + INTERACTION_TIMEOUT)
                .unwrap()
                .code,
            "CANCELLED"
        );
    }

    #[test]
    fn only_the_bound_overlay_can_be_revealed_during_an_active_session() {
        let now = Instant::now();
        let mut session = CaptureSession::new(1, now, CapturePurpose::Screenshot);
        let label = "capture-0";
        session.overlay_labels.push(label.to_owned());
        session.overlay_labels.push("capture-1".to_owned());
        assert!(session.reveal_overlay(label, 1).is_err());

        let ready = session.start_selection(now).unwrap();
        assert_eq!(session.reveal_overlay(label, ready.revision), Ok((0, true)));
        assert_eq!(
            session.reveal_overlay(label, ready.revision),
            Ok((0, false))
        );
        assert!(session.reveal_overlay("main", ready.revision).is_err());
        assert!(session.reveal_overlay("capture-2", ready.revision).is_err());
        assert!(session.reveal_overlay(label, ready.revision + 1).is_err());

        session.snapshot.revision += 1;
        assert_eq!(
            session.reveal_overlay("capture-1", ready.revision),
            Ok((1, true))
        );

        session.snapshot.state = Phase::Editing;
        assert!(
            session
                .reveal_overlay("capture-0", session.snapshot.revision)
                .is_ok()
        );
        session.snapshot.state = Phase::Finished;
        assert!(
            session
                .reveal_overlay("capture-0", session.snapshot.revision)
                .is_err()
        );
    }

    #[test]
    fn capture_purpose_defaults_to_screenshot_and_survives_selection() {
        let mut request = serde_json::json!({
            "target": { "kind": "region" },
            "delayMs": 0,
            "includeCursor": false,
        });
        let default: BeginRequest = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(default.purpose, CapturePurpose::Screenshot);

        request["purpose"] = "recording".into();
        let recording: BeginRequest = serde_json::from_value(request).unwrap();
        let now = Instant::now();
        let mut session = CaptureSession::new(1, now, recording.purpose);
        let snapshot = serde_json::to_value(session.start_selection(now).unwrap()).unwrap();
        assert_eq!(snapshot["purpose"], "recording");
        assert_eq!(snapshot["state"], "selecting");
        assert!(snapshot["image"].is_null());
    }
}
