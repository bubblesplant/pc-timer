mod render;
mod storage;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    async_runtime,
};

use crate::{app_update, capture::with_main};

use super::assets::ImageVersion;
use super::windows_io::{self, WindowId};
use super::{
    CommandError, ImageRef, ImageTools, encode_png, picture_import, release_image_owner,
    release_image_owners, store_image, verify_png,
};
use render::Canvas;
use storage::{AssetInfo, Session};

const LABEL: &str = "collage";
const CHANGED_EVENT: &str = "toolbox-collage-changed";
const EDIT_EVENT: &str = "toolbox-collage-edit";
const ERROR_EVENT: &str = "toolbox-collage-error";
const MAX_COLLAGE_ASSETS: usize = 64;
const EDIT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct CollageState {
    session: Mutex<Option<Session>>,
    creating_window: Mutex<()>,
    window_generation: AtomicU64,
    output: Mutex<()>,
    edit: Mutex<Option<PendingEdit>>,
    edit_changed: Condvar,
}

struct PendingEdit {
    image: ImageRef,
    acknowledged: bool,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CollageSource {
    File,
    Clipboard,
    Capture,
    Pin,
}

#[derive(Clone, Serialize)]
struct CollageAsset {
    #[serde(flatten)]
    info: AssetInfo,
    image: ImageRef,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CollageDraft {
    asset_ids: Vec<String>,
    state: Value,
}

fn in_session<R>(
    app: &AppHandle,
    operation: impl FnOnce(&mut Session) -> Result<R, CommandError>,
) -> Result<R, CommandError> {
    let state = app.state::<CollageState>();
    let mut session = state
        .session
        .lock()
        .map_err(|_| CommandError::unavailable("拼图工作台暂不可用。"))?;
    if session.is_none() {
        *session = Some(Session::load(app)?);
    }
    operation(session.as_mut().expect("拼图草稿已加载"))
}

fn publish(app: &AppHandle) {
    let _ = app.emit_to(LABEL, CHANGED_EVENT, ());
}

pub(crate) fn prepare_window(app: &AppHandle) -> Result<(), CommandError> {
    // WebView2 creation must happen on a worker. Serialize concurrent requests for the one label.
    let state = app.state::<CollageState>();
    let _creation = state
        .creating_window
        .lock()
        .map_err(|_| CommandError::unavailable("无法访问拼图窗口状态。"))?;
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    let generation = state.window_generation.fetch_add(1, Ordering::AcqRel) + 1;
    let available = app.get_webview_window("main").and_then(|window| {
        window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten())
    });
    let (width, height) = available.map_or((1140.0, 720.0), |monitor| {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        (
            (f64::from(area.size.width) / scale - 32.0).clamp(720.0, 1140.0),
            (f64::from(area.size.height) / scale - 64.0).clamp(460.0, 720.0),
        )
    });
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("/?window=collage".into()))
        .title("拼图工作台")
        .inner_size(width, height)
        .min_inner_size(720.0, 460.0)
        .center()
        .focused(false)
        .visible(false)
        .build()
        .map_err(|_| CommandError::io("无法创建拼图工作台窗口。"))?;
    let app = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            let app = app.clone();
            drop(async_runtime::spawn_blocking(move || {
                let state = app.state::<CollageState>();
                if let Ok(mut session) = state.session.lock()
                    && state.window_generation.load(Ordering::Acquire) == generation
                    && let Some(session) = session.take()
                {
                    session.remove_obsolete();
                    release_image_owner(&app, LABEL);
                }
            }));
        }
    });
    Ok(())
}

pub(crate) fn focus_if_open(app: &AppHandle) -> Result<(), CommandError> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    window
        .show()
        .and_then(|()| {
            if window.is_minimized()? {
                window.unminimize()
            } else {
                Ok(())
            }
        })
        .and_then(|()| window.set_focus())
        .map_err(|_| CommandError::io("无法显示拼图工作台窗口。"))
}

pub(crate) fn open(app: &AppHandle) -> Result<(), CommandError> {
    let _work = app_update::begin_work(app)?;
    prepare_window(app)?;
    focus_if_open(app)
}

fn authorize(window: &WebviewWindow) -> Result<WindowId, CommandError> {
    if window.label() != LABEL {
        return Err(CommandError::denied("只能在拼图工作台执行此操作。"));
    }
    windows_io::owner_window(window)
}

async fn on_worker<R: Send + 'static>(
    window: &WebviewWindow,
    operation: impl FnOnce(&AppHandle, WindowId) -> Result<R, CommandError> + Send + 'static,
) -> Result<R, CommandError> {
    let window_id = authorize(window)?;
    let app = window.app_handle().clone();
    let generation = app
        .state::<CollageState>()
        .window_generation
        .load(Ordering::Acquire);
    async_runtime::spawn_blocking(move || {
        let _work = app_update::begin_work(&app)?;
        window_id.handle()?;
        if app
            .state::<CollageState>()
            .window_generation
            .load(Ordering::Acquire)
            != generation
        {
            return Err(CommandError::cancelled("原拼图工作台已关闭。"));
        }
        operation(&app, window_id)
    })
    .await
    .map_err(|_| CommandError::io("拼图操作未完成。"))?
}

async fn destroy_window(app: &AppHandle, window_id: WindowId) -> Result<(), CommandError> {
    with_main(app, move |app| {
        let Some(window) = app.get_webview_window(LABEL) else {
            return Ok(());
        };
        if windows_io::owner_window(&window)? == window_id {
            window
                .destroy()
                .map_err(|_| CommandError::io("无法关闭拼图工作台。"))?;
        }
        Ok(())
    })
    .await
}

fn save_version(
    app: &AppHandle,
    version: ImageVersion,
    source: CollageSource,
    name: String,
) -> Result<(), CommandError> {
    let tools = ImageTools::get(app)?;
    let _permit = tools.render_permit()?;
    let pixels = Arc::unwrap_or_clone(version.load()?);
    in_session(app, |session| session.add(app, pixels, source, name, None))
}

pub(crate) fn save_from_owner(
    app: &AppHandle,
    owner: &str,
    image: &ImageRef,
    source: CollageSource,
    name: String,
) -> Result<(), CommandError> {
    let _work = app_update::begin_work(app)?;
    let version = ImageTools::get(app)?.get_image(image, owner)?;
    save_version(app, version, source, name)?;
    publish(app);
    Ok(())
}

pub(crate) async fn add_from_owner(
    app: &AppHandle,
    owner: &str,
    image: ImageRef,
    source: CollageSource,
    name: String,
) -> Result<(), CommandError> {
    let version = ImageTools::get(app)?.get_image(&image, owner)?;
    let focus = !owner.starts_with("capture-");
    let worker_app = app.clone();
    async_runtime::spawn_blocking(move || {
        let _work = app_update::begin_work(&worker_app)?;
        prepare_window(&worker_app)?;
        save_version(&worker_app, version, source, name)?;
        publish(&worker_app);
        if focus && focus_if_open(&worker_app).is_err() {
            let _ = worker_app.emit_to(
                "main",
                ERROR_EVENT,
                "图片已加入草稿。请打开拼图工作台查看。",
            );
        }
        Ok(())
    })
    .await
    .map_err(|_| CommandError::io("未能加入拼图素材。"))?
}

#[tauri::command]
pub(crate) async fn collage_open(window: WebviewWindow) -> Result<(), CommandError> {
    if window.label() != "main" {
        return Err(CommandError::denied("只能从工具箱打开拼图工作台。"));
    }
    let app = window.app_handle().clone();
    async_runtime::spawn_blocking(move || open(&app))
        .await
        .map_err(|_| CommandError::io("未能打开拼图工作台。"))?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CloseRequest {
    discard_draft: bool,
}

#[tauri::command]
pub(crate) async fn collage_close(
    window: WebviewWindow,
    request: Option<CloseRequest>,
) -> Result<(), CommandError> {
    let window_id = authorize(&window)?;
    if request.is_some_and(|request| request.discard_draft) {
        on_worker(&window, |app, window| {
            in_session(app, |session| session.discard(app, true, window))
        })
        .await?;
    }
    destroy_window(window.app_handle(), window_id).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddImageRequest {
    image: ImageRef,
}

#[tauri::command]
pub(crate) async fn collage_add_image(
    window: WebviewWindow,
    request: AddImageRequest,
) -> Result<(), CommandError> {
    let owner = window.label();
    let (source, name) = if owner.starts_with("pin-") {
        super::pins::authorize_image(&window, &request.image)?;
        (CollageSource::Pin, "桌面贴图")
    } else {
        super::require_workspace(owner)?;
        (CollageSource::Capture, "截图")
    };
    add_from_owner(
        window.app_handle(),
        owner,
        request.image,
        source,
        name.to_string(),
    )
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CollageSnapshot {
    assets: Vec<CollageAsset>,
    pending_ids: Vec<String>,
    draft: Option<CollageDraft>,
    recovery_warning: Option<String>,
}

#[tauri::command]
pub(crate) async fn collage_get(window: WebviewWindow) -> Result<CollageSnapshot, CommandError> {
    on_worker(&window, |app, _| {
        in_session(app, |session| {
            Ok(CollageSnapshot {
                assets: session.assets.clone(),
                pending_ids: session.pending_ids.clone(),
                draft: session.draft.clone(),
                recovery_warning: session.recovery_warning.clone(),
            })
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum ImportRequest {
    Files { paths: Option<Vec<PathBuf>> },
    Clipboard,
}

#[derive(Serialize)]
pub(crate) struct ImportResult {
    added: usize,
    failed: Vec<ImportFailure>,
}

#[derive(Serialize)]
struct ImportFailure {
    name: String,
    message: String,
}

#[tauri::command]
pub(crate) async fn collage_import(
    window: WebviewWindow,
    request: ImportRequest,
) -> Result<ImportResult, CommandError> {
    on_worker(&window, move |app, window| {
        let mut result = ImportResult {
            added: 0,
            failed: Vec::new(),
        };
        let tools = ImageTools::get(app)?;
        let mut add = |name: String, pixels: Result<RgbaImage, CommandError>, source| {
            let outcome = pixels.and_then(|pixels| {
                in_session(app, |session| {
                    session.add(app, pixels, source, name.clone(), Some(window))
                })
            });
            match outcome {
                Ok(()) => result.added += 1,
                Err(error) => result.failed.push(ImportFailure {
                    name,
                    message: error.message,
                }),
            }
        };
        match request {
            ImportRequest::Files { paths } => {
                let paths = match paths {
                    Some(paths) => paths,
                    None => picture_import::choose_picture_paths(window)?,
                };
                if paths.is_empty() {
                    return Ok(result);
                }
                let _permit = tools.render_permit()?;
                for path in paths {
                    window.handle()?;
                    add(
                        picture_import::display_name(&path),
                        picture_import::decode_picture(&path),
                        CollageSource::File,
                    );
                }
            }
            ImportRequest::Clipboard => {
                let _permit = tools.render_permit()?;
                add(
                    "剪贴板图片".into(),
                    picture_import::clipboard_image(window),
                    CollageSource::Clipboard,
                );
            }
        }
        if result.added > 0 {
            publish(app);
        }
        Ok(result)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SaveDraftRequest {
    draft: CollageDraft,
    accepted_ids: Vec<String>,
}

#[tauri::command]
pub(crate) async fn collage_save_draft(
    window: WebviewWindow,
    request: SaveDraftRequest,
) -> Result<(), CommandError> {
    on_worker(&window, move |app, window| {
        in_session(app, |session| {
            session.save_draft(request.draft, request.accepted_ids, window)
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DiscardDraftRequest {
    keep_pending: bool,
}

#[tauri::command]
pub(crate) async fn collage_discard_draft(
    window: WebviewWindow,
    request: DiscardDraftRequest,
) -> Result<(), CommandError> {
    on_worker(&window, move |app, window| {
        in_session(app, |session| {
            session.discard(app, request.keep_pending, window)
        })
    })
    .await
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum OutputAction {
    CopyImage,
    SaveImage,
    Annotate,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum OutputFormat {
    Png,
    Jpeg,
}

#[derive(Deserialize)]
pub(crate) struct OutputRequest {
    action: OutputAction,
    format: OutputFormat,
    #[serde(flatten)]
    canvas: Canvas,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum OutputStatus {
    Done,
    Cancelled,
}

#[derive(Serialize)]
pub(crate) struct OutputResult {
    status: OutputStatus,
}

fn annotate(
    app: &AppHandle,
    window: WindowId,
    revision: u64,
    composite: RgbaImage,
) -> Result<(), CommandError> {
    let owner = ["main".to_string()];
    let image = in_session(app, |session| {
        window.handle()?;
        if session.revision != revision {
            return Err(CommandError::stale("拼图布局已更改，请重新输出。"));
        }
        if app.get_webview_window("main").is_none() {
            return Err(CommandError::unavailable("工具箱主窗口已关闭。"));
        }
        store_image(app, composite, &owner)
    })?;
    let state = app.state::<CollageState>();
    let unavailable = || CommandError::unavailable("标注工具暂不可用。");
    let accepted = (|| {
        *state.edit.lock().map_err(|_| unavailable())? = Some(PendingEdit {
            image: image.clone(),
            acknowledged: false,
        });
        app.emit_to("main", EDIT_EVENT, &image)
            .map_err(|_| CommandError::io("无法把拼图交给标注工具。"))?;
        let pending = state.edit.lock().map_err(|_| unavailable())?;
        let (mut pending, _) = state
            .edit_changed
            .wait_timeout_while(pending, EDIT_TIMEOUT, |pending| {
                pending.as_ref().is_some_and(|edit| !edit.acknowledged)
            })
            .map_err(|_| unavailable())?;
        if pending.take().is_some_and(|edit| edit.acknowledged) {
            Ok(())
        } else {
            Err(CommandError::io("主窗口未接收成图，请重试继续标注。"))
        }
    })();
    if let Err(error) = accepted {
        if let Ok(mut pending) = state.edit.lock() {
            *pending = None;
        }
        release_image_owners(app, &image, &owner);
        return Err(error);
    }
    in_session(app, |session| {
        if session.revision != revision {
            return Err(CommandError::stale("图片已送入标注，拼图草稿有更新内容。"));
        }
        session.discard(app, true, window).map_err(|error| {
            CommandError::io(format!("图片已送入标注，拼图草稿未清理。{}", error.message))
        })
    })
}

#[tauri::command]
pub(crate) fn collage_edit_ack(
    window: WebviewWindow,
    request: AddImageRequest,
) -> Result<(), CommandError> {
    if window.label() != "main" {
        return Err(CommandError::denied("只有工具箱主窗口可以接收拼图成图。"));
    }
    let state = window.state::<CollageState>();
    let mut pending = state
        .edit
        .lock()
        .map_err(|_| CommandError::unavailable("标注工具暂不可用。"))?;
    let edit = pending
        .as_mut()
        .filter(|edit| edit.image == request.image && !edit.acknowledged)
        .ok_or_else(|| CommandError::stale("这张拼图已取消或已送入标注。"))?;
    edit.acknowledged = true;
    state.edit_changed.notify_one();
    Ok(())
}

#[tauri::command]
pub(crate) async fn collage_output(
    window: WebviewWindow,
    request: OutputRequest,
) -> Result<OutputResult, CommandError> {
    let action = request.action;
    let status = on_worker(&window, move |app, window| {
        let state = app.state::<CollageState>();
        let _output = state
            .output
            .try_lock()
            .map_err(|_| CommandError::busy("拼图正在输出，请稍后重试。"))?;
        let background = request.canvas.validate()?;
        let jpeg = action == OutputAction::SaveImage && request.format == OutputFormat::Jpeg;
        if jpeg && background[3] == 0 {
            return Err(CommandError::invalid("透明拼图请保存为 PNG。"));
        }
        let tools = ImageTools::get(app)?;
        let (revision, mut images) = in_session(app, |session| {
            let images = request
                .canvas
                .layers
                .iter()
                .map(|layer| {
                    let version = tools.get_image(session.image(&layer.id)?, LABEL)?;
                    Ok((layer.id.as_str(), version))
                })
                .collect::<Result<HashMap<_, _>, CommandError>>()?;
            Ok((session.revision, images))
        })?;
        let path = if action == OutputAction::SaveImage {
            match windows_io::choose_picture_path(window, "拼图", jpeg) {
                Ok(path) => Some(path),
                Err(error) if error.code == "CANCELLED" => return Ok(OutputStatus::Cancelled),
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        let _permit = tools.render_permit()?;
        window.handle()?;
        let composite = request.canvas.compose(background, |id| {
            images
                .remove(id)
                .ok_or_else(|| CommandError::stale("拼图素材已失效。"))?
                .load()
        })?;
        if action == OutputAction::Annotate {
            annotate(app, window, revision, composite)?;
        } else {
            let bytes = if jpeg {
                render::encode_jpeg(&composite)?
            } else {
                let png = encode_png(&composite)?;
                verify_png(&png, composite.dimensions())?;
                png
            };
            let check_window = || window.handle().map(|_| ());
            if let Some(path) = path {
                windows_io::save_verified_file(&path, &bytes, check_window)?;
            } else {
                windows_io::copy_image(window, &composite, &bytes, check_window)?;
            }
        }
        Ok(OutputStatus::Done)
    })
    .await?;
    if status == OutputStatus::Done && action == OutputAction::Annotate {
        destroy_window(window.app_handle(), authorize(&window)?).await?;
    }
    Ok(OutputResult { status })
}
