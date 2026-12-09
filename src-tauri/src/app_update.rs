mod cache;
mod schedule;
mod windows;

use std::sync::{Arc, Mutex as SyncMutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{
    AppHandle, Manager, Url, WebviewWindow, async_runtime,
    ipc::{Channel, JavaScriptChannelId},
};
use tauri_plugin_updater::{Error, Update, UpdaterExt};
use tokio::sync::{Mutex, RwLock, RwLockReadGuard};

use crate::{auto_clicker, capture, image_tools, mouse_macro, toolbox_error::CommandError};

const DOWNLOAD_PAGE: &str = "https://github.com/bubblesplant/pc-timer/releases/latest";
const RELEASE_DOWNLOADS: &str = "https://github.com/bubblesplant/pc-timer/releases/download";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(240);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct AppUpdate {
    checked: Mutex<CheckedUpdate>,
    checking: Mutex<()>,
    package_operation: Mutex<()>,
    scheduled: SyncMutex<Option<async_runtime::JoinHandle<()>>>,
    work: RwLock<()>,
}

#[derive(Default)]
struct CheckedUpdate {
    candidate: Option<UpdateCandidate>,
    revision: u64,
}

struct UpdateCandidate {
    update: Update,
    package: Option<Arc<Vec<u8>>>,
}

impl UpdateCandidate {
    fn matches(&self, update: &Update) -> bool {
        self.update.version == update.version
            && self.update.download_url == update.download_url
            && self.update.signature == update.signature
    }
}

impl CheckedUpdate {
    fn select(&self, version: &str) -> Result<&UpdateCandidate, CommandError> {
        self.candidate
            .as_ref()
            .filter(|candidate| candidate.update.version == version)
            .ok_or_else(stale_release)
    }

    fn replace(&mut self, update: Option<Update>, restored: Option<Vec<u8>>) -> UpdateCheckResult {
        let previous = self.candidate.take();
        self.candidate = update.map(|update| UpdateCandidate {
            package: previous
                .filter(|candidate| candidate.matches(&update))
                .and_then(|candidate| candidate.package)
                .or_else(|| restored.map(Arc::new)),
            update,
        });
        self.revision += 1;
        self.result()
    }

    fn result(&self) -> UpdateCheckResult {
        UpdateCheckResult {
            revision: self.revision,
            available: self.candidate.as_ref().map(|candidate| AvailableUpdate {
                version: candidate.update.version.clone(),
                notes: candidate
                    .update
                    .body
                    .as_ref()
                    .map(|body| body.chars().take(5000).collect()),
                ready: candidate.package.is_some(),
            }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    Installed,
    Portable,
    Unavailable,
}

#[derive(Serialize)]
pub(crate) struct UpdateInfo {
    version: String,
    mode: Mode,
}

#[derive(Serialize)]
pub(crate) struct AvailableUpdate {
    version: String,
    notes: Option<String>,
    ready: bool,
}

#[derive(Serialize)]
pub(crate) struct UpdateCheckResult {
    revision: u64,
    available: Option<AvailableUpdate>,
}

#[derive(Serialize)]
#[serde(
    tag = "phase",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum InstallProgress {
    Downloading {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Verifying,
    Installing,
}

#[derive(Default)]
struct DownloadProgress {
    downloaded_bytes: u64,
    last_report: Option<Instant>,
}

impl DownloadProgress {
    fn receive(
        &mut self,
        chunk_bytes: usize,
        total_bytes: Option<u64>,
        now: Instant,
    ) -> Option<InstallProgress> {
        self.downloaded_bytes += chunk_bytes as u64;
        let total_bytes = total_bytes.filter(|&total| total > 0 && total >= self.downloaded_bytes);
        if total_bytes != Some(self.downloaded_bytes)
            && self
                .last_report
                .is_some_and(|previous| now.duration_since(previous) < PROGRESS_INTERVAL)
        {
            return None;
        }

        self.last_report = Some(now);
        Some(InstallProgress::Downloading {
            downloaded_bytes: self.downloaded_bytes,
            total_bytes,
        })
    }
}

fn require_main(window: &WebviewWindow) -> Result<&AppHandle, CommandError> {
    if window.label() == "main" {
        Ok(window.app_handle())
    } else {
        Err(CommandError::denied("只能在设置主窗口管理应用更新。"))
    }
}

fn mode(app: &AppHandle) -> Mode {
    if !cfg!(target_arch = "x86_64") {
        Mode::Unavailable
    } else if windows::is_installed(app) {
        Mode::Installed
    } else {
        Mode::Portable
    }
}

fn require_installed(app: &AppHandle) -> Result<(), CommandError> {
    if mode(app) == Mode::Installed {
        Ok(())
    } else {
        Err(CommandError::denied(
            "仅安装版支持在应用内下载和安装更新。请前往官方下载新版。",
        ))
    }
}

fn stale_release() -> CommandError {
    CommandError::stale("更新版本已变更，请重新检查更新。")
}

fn is_official_installer(version: &str, url: &Url) -> bool {
    let mut parts = version.split('.');
    if !(0..3).all(|_| {
        parts
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    }) || parts.next().is_some()
    {
        return false;
    }
    let expected =
        format!("{RELEASE_DOWNLOADS}/v{version}/pc-timer-{version}-windows-x64-setup.exe");
    Url::parse(&expected).is_ok_and(|expected| *url == expected)
}

fn check_error(error: Error) -> CommandError {
    match error {
        Error::ReleaseNotFound => CommandError::new(
            "UPDATE_MANIFEST_UNAVAILABLE",
            "暂未找到支持应用内更新的发布版本。可以打开官方下载页，或稍后重试。",
            true,
        ),
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) | Error::Serialization(_) => {
            CommandError::io("更新清单不可用。请稍后重试，或前往官方下载。")
        }
        _ => CommandError::io("无法检查更新。请确认能访问 GitHub 后重试。"),
    }
}

fn package_error(error: Error) -> CommandError {
    match error {
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion
        | Error::InvalidUpdaterFormat => {
            CommandError::denied("更新包的签名、版本或格式校验失败，未安装。")
        }
        Error::Network(_) | Error::Reqwest(_) => {
            CommandError::io("无法下载更新。请确认能访问 GitHub 后重试。")
        }
        _ => CommandError::io("无法启动更新安装程序。请重试，或前往官方下载。"),
    }
}

pub(crate) fn begin_work(app: &AppHandle) -> Result<RwLockReadGuard<'_, ()>, CommandError> {
    app.state::<AppUpdate>()
        .inner()
        .work
        .try_read()
        .map_err(|_| CommandError::busy("正在准备安装更新，请稍后再试。"))
}

fn require_idle(app: &AppHandle) -> Result<(), CommandError> {
    capture::require_idle_for_update(app)?;
    image_tools::require_idle_for_update(app)?;
    if auto_clicker::is_running(app) {
        return Err(CommandError::busy("请先停止自动连点，再安装更新。"));
    }
    if mouse_macro::is_active(app) {
        return Err(CommandError::busy("请先停止鼠标录制或播放，再安装更新。"));
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn update_info(window: WebviewWindow) -> Result<UpdateInfo, CommandError> {
    let app = require_main(&window)?;
    Ok(UpdateInfo {
        version: app.package_info().version.to_string(),
        mode: mode(app),
    })
}

async fn check_release(app: &AppHandle) -> Result<UpdateCheckResult, CommandError> {
    let state = app.state::<AppUpdate>();
    let _checking = state
        .checking
        .try_lock()
        .map_err(|_| CommandError::busy("正在检查更新，请稍候。"))?;
    let updater = app
        .updater_builder()
        .target("windows-x86_64")
        .timeout(CHECK_TIMEOUT)
        .configure_client(|client| client.https_only(true).connect_timeout(CONNECT_TIMEOUT))
        .version_comparator(|current, release| current.cmp_precedence(&release.version).is_lt())
        .on_before_exit(|| {})
        .build()
        .map_err(check_error)?;
    let update = updater.check().await.map_err(check_error)?;
    if let Some(candidate) = &update
        && (candidate.signature.trim().is_empty()
            || !is_official_installer(&candidate.version, &candidate.download_url))
    {
        return Err(CommandError::denied("更新清单没有有效的官方安装包。"));
    }
    let mut restored = None;
    if let Some(update) = &update {
        let is_new_candidate = !state
            .checked
            .lock()
            .await
            .candidate
            .as_ref()
            .is_some_and(|candidate| candidate.matches(update));
        if is_new_candidate
            && mode(app) == Mode::Installed
            && let Some(path) = cache::path(app)
        {
            let update = update.clone();
            restored = async_runtime::spawn_blocking(move || {
                cache::restore(&path, |bytes| update.verify(bytes).is_ok())
            })
            .await
            .ok()
            .flatten();
        }
    }
    Ok(state.checked.lock().await.replace(update, restored))
}

#[tauri::command]
pub(crate) async fn update_check(window: WebviewWindow) -> Result<UpdateCheckResult, CommandError> {
    let app = require_main(&window)?;
    if mode(app) == Mode::Unavailable {
        return Err(CommandError::unavailable("当前平台不支持在线检查更新。"));
    }
    check_release(app).await
}

fn set_check_schedule(
    app: &AppHandle,
    updates: Option<Channel<UpdateCheckResult>>,
) -> Result<(), CommandError> {
    if updates.is_some() && mode(app) == Mode::Unavailable {
        return Err(CommandError::unavailable("当前平台不支持自动检查更新。"));
    }
    let state = app.state::<AppUpdate>();
    let mut scheduled = state
        .scheduled
        .lock()
        .map_err(|_| CommandError::io("无法设置自动检查更新。"))?;
    if let Some(task) = scheduled.take() {
        task.abort();
    }
    if let Some(updates) = updates {
        let app = app.clone();
        *scheduled = Some(async_runtime::spawn(schedule::hourly(move || {
            let app = app.clone();
            let updates = updates.clone();
            async move {
                if let Ok(result) = check_release(&app).await {
                    let _ = updates.send(result);
                }
            }
        })));
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn update_schedule(
    window: WebviewWindow,
    updates: Option<JavaScriptChannelId>,
) -> Result<(), CommandError> {
    let app = require_main(&window)?;
    set_check_schedule(
        app,
        updates.map(|id| id.channel_on(window.as_ref().clone())),
    )
}

pub(crate) fn stop_scheduled_checks(app: &AppHandle) {
    let _ = set_check_schedule(app, None);
}

#[tauri::command]
pub(crate) async fn update_download(
    window: WebviewWindow,
    version: String,
    progress: Channel<InstallProgress>,
) -> Result<UpdateCheckResult, CommandError> {
    let app = require_main(&window)?;
    require_installed(app)?;
    let state = app.state::<AppUpdate>();
    let _operation = state
        .package_operation
        .try_lock()
        .map_err(|_| CommandError::busy("正在下载或安装更新，请稍候。"))?;
    let mut update = {
        let checked = state.checked.lock().await;
        let candidate = checked.select(&version)?;
        if candidate.package.is_some() {
            return Ok(checked.result());
        }
        candidate.update.clone()
    };
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let mut download = DownloadProgress::default();
    let bytes = update
        .download(
            |chunk_bytes, total_bytes| {
                if let Some(event) = download.receive(chunk_bytes, total_bytes, Instant::now()) {
                    let _ = progress.send(event);
                }
            },
            || {
                let _ = progress.send(InstallProgress::Verifying);
            },
        )
        .await
        .map_err(package_error)?;

    let mut checked = state.checked.lock().await;
    let candidate = checked
        .candidate
        .as_mut()
        .filter(|candidate| candidate.matches(&update))
        .ok_or_else(stale_release)?;
    let bytes = Arc::new(bytes);
    if let Some(path) = cache::path(app) {
        let bytes = Arc::clone(&bytes);
        let _ = async_runtime::spawn_blocking(move || cache::persist(&path, &bytes)).await;
    }
    candidate.package = Some(bytes);
    checked.revision += 1;
    Ok(checked.result())
}

#[tauri::command]
pub(crate) async fn update_install(
    window: WebviewWindow,
    version: String,
    progress: Channel<InstallProgress>,
) -> Result<(), CommandError> {
    let app = require_main(&window)?;
    require_installed(app)?;
    let state = app.state::<AppUpdate>();
    let _operation = state
        .package_operation
        .try_lock()
        .map_err(|_| CommandError::busy("正在下载或安装更新，请稍候。"))?;
    let (update, bytes) = {
        let checked = state.checked.lock().await;
        let candidate = checked.select(&version)?;
        let bytes = candidate
            .package
            .clone()
            .ok_or_else(|| CommandError::stale("请先下载更新包，再安装更新。"))?;
        (candidate.update.clone(), bytes)
    };
    let _install = state
        .work
        .try_write()
        .map_err(|_| CommandError::busy("有工具正在处理任务，请结束后再安装更新。"))?;
    require_idle(app)?;
    if image_tools::has_unsaved_images(app)? {
        let main = window.clone();
        if !capture::with_main(app, move |_| windows::confirm_unsaved_images(&main)).await? {
            return Err(CommandError::cancelled("已取消安装，截图仍保留。"));
        }
    }
    let checked = state.checked.lock().await;
    if !checked.select(&version)?.matches(&update) {
        return Err(stale_release());
    }
    let _ = progress.send(InstallProgress::Installing);
    async_runtime::spawn_blocking(move || update.install(bytes.as_slice()).map_err(package_error))
        .await
        .map_err(|_| CommandError::io("更新安装任务未能完成。"))?
}

#[tauri::command]
pub(crate) fn update_download_page(window: WebviewWindow) -> Result<(), CommandError> {
    require_main(&window)?;
    windows::open_download_page(DOWNLOAD_PAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_official_nsis_asset_for_the_announced_version_is_allowed() {
        let version = "0.4.1";
        let official =
            format!("{RELEASE_DOWNLOADS}/v{version}/pc-timer-{version}-windows-x64-setup.exe");
        assert!(is_official_installer(
            version,
            &Url::parse(&official).unwrap()
        ));
        for invalid in [
            official.replacen("https:", "http:", 1),
            official.replace("github.com", "example.com"),
            official.replace("bubblesplant", "other-owner"),
            official.replace("v0.4.1/", "v0.4.0/"),
            official.replace("-setup.exe", "-portable.exe"),
            format!("{official}?redirect=1"),
        ] {
            assert!(!is_official_installer(
                version,
                &Url::parse(&invalid).unwrap()
            ));
        }
        assert!(!is_official_installer(
            "0.4.1-beta.1",
            &Url::parse(&official).unwrap()
        ));
    }

    #[test]
    fn an_unpublished_manifest_is_not_reported_as_up_to_date() {
        assert_eq!(
            check_error(Error::ReleaseNotFound).code,
            "UPDATE_MANIFEST_UNAVAILABLE"
        );
        assert_eq!(
            package_error(Error::MissingSignedVersion).code,
            "PERMISSION_DENIED"
        );
    }

    #[test]
    fn update_results_report_readiness_and_no_candidate_cannot_be_selected() {
        let mut checked = CheckedUpdate::default();
        assert_eq!(checked.select("0.5.7").err(), Some(stale_release()));
        assert_eq!(
            serde_json::to_value(checked.replace(None, Some(vec![0]))).unwrap(),
            serde_json::json!({ "revision": 1, "available": null })
        );
        assert_eq!(
            serde_json::to_value(AvailableUpdate {
                version: "0.5.7".into(),
                notes: None,
                ready: true,
            })
            .unwrap(),
            serde_json::json!({ "version": "0.5.7", "notes": null, "ready": true })
        );
    }

    #[test]
    fn download_reports_are_cumulative_and_never_hide_the_final_known_chunk() {
        let mut download = DownloadProgress::default();
        let start = Instant::now();
        assert_eq!(
            serde_json::to_value(download.receive(2, Some(8), start)).unwrap(),
            serde_json::json!({ "phase": "downloading", "downloadedBytes": 2, "totalBytes": 8 })
        );
        assert!(download.receive(3, Some(8), start).is_none());
        assert_eq!(
            serde_json::to_value(download.receive(3, Some(8), start)).unwrap(),
            serde_json::json!({ "phase": "downloading", "downloadedBytes": 8, "totalBytes": 8 })
        );
    }

    #[test]
    fn progress_reports_unknown_lengths_and_separate_installation_phases() {
        let mut download = DownloadProgress::default();
        let start = Instant::now();
        for (index, total_bytes) in [None, Some(0), Some(1)].into_iter().enumerate() {
            let now = start + PROGRESS_INTERVAL * index as u32;
            assert_eq!(
                serde_json::to_value(download.receive(2, total_bytes, now)).unwrap(),
                serde_json::json!({
                    "phase": "downloading",
                    "downloadedBytes": 2 * (index + 1),
                    "totalBytes": null
                })
            );
        }
        assert_eq!(
            serde_json::to_value(InstallProgress::Verifying).unwrap(),
            serde_json::json!({ "phase": "verifying" })
        );
        assert_eq!(
            serde_json::to_value(InstallProgress::Installing).unwrap(),
            serde_json::json!({ "phase": "installing" })
        );
    }
}
