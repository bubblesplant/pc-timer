mod schedule;
mod windows;

use std::sync::Mutex as SyncMutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{
    AppHandle, Manager, Url, WebviewWindow, async_runtime,
    ipc::{Channel, JavaScriptChannelId},
};
use tauri_plugin_updater::{Error, Update, UpdaterExt};
use tokio::sync::{Mutex, RwLock, RwLockReadGuard};

use crate::{auto_clicker, capture, image_tools, toolbox_error::CommandError};

const DOWNLOAD_PAGE: &str = "https://github.com/bubblesplant/pc-timer/releases/latest";
const RELEASE_DOWNLOADS: &str = "https://github.com/bubblesplant/pc-timer/releases/download";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(240);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct AppUpdate {
    checked: Mutex<CheckedUpdate>,
    scheduled: SyncMutex<Option<async_runtime::JoinHandle<()>>>,
    work: RwLock<()>,
}

#[derive(Default)]
struct CheckedUpdate {
    candidate: Option<Update>,
    revision: u64,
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
            "仅安装版支持应用内安装更新。请前往官方下载新版。",
        ))
    }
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
    let mut checked = state
        .checked
        .try_lock()
        .map_err(|_| CommandError::busy("正在处理更新，请稍候。"))?;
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
    let available = update.as_ref().map(|update| AvailableUpdate {
        version: update.version.clone(),
        notes: update
            .body
            .as_ref()
            .map(|body| body.chars().take(5000).collect()),
    });
    checked.candidate = update;
    checked.revision += 1;
    Ok(UpdateCheckResult {
        revision: checked.revision,
        available,
    })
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
pub(crate) async fn update_install(
    window: WebviewWindow,
    progress: Channel<InstallProgress>,
) -> Result<(), CommandError> {
    let app = require_main(&window)?;
    require_installed(app)?;
    require_idle(app)?;
    let state = app.state::<AppUpdate>();
    let checked = state
        .checked
        .try_lock()
        .map_err(|_| CommandError::busy("正在处理更新，请稍候。"))?;
    let mut update = checked
        .candidate
        .clone()
        .ok_or_else(|| CommandError::stale("请先检查更新。"))?;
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

    let _install = state
        .work
        .try_write()
        .map_err(|_| CommandError::busy("有工具正在处理任务，请结束后再安装更新。"))?;
    require_installed(app)?;
    require_idle(app)?;
    if image_tools::has_unsaved_images(app)? {
        let main = window.clone();
        if !capture::with_main(app, move |_| windows::confirm_unsaved_images(&main)).await? {
            return Err(CommandError::cancelled("已取消安装，截图仍保留。"));
        }
    }
    let _ = progress.send(InstallProgress::Installing);
    async_runtime::spawn_blocking(move || update.install(bytes).map_err(package_error))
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
