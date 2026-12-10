mod geometry;

use std::collections::HashMap;
use std::path::PathBuf;

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent, async_runtime,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
};

use crate::capture::with_main;

use super::collage::{CollageSource, add_from_owner};
use super::jobs::{ImageAction, JobSnapshot, start_image_output};
use super::{
    CommandError, ImageRef, ImageTools, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE, grant_image,
    ocr_languages, picture_import, release_image_owner, require_workspace, store_image, windows_io,
};
use geometry::{Bounds, cursor_position, fit_scale, initial_bounds, monitor_for, resize_pin};

const MAX_PINS: usize = 12;
const PIN_CHANGED: &str = "toolbox-pin-changed";
const PINS_CHANGED: &str = "toolbox-pins-changed";
const PIN_ERROR: &str = "toolbox-pin-error";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinSnapshot {
    pin_id: String,
    revision: u64,
    image: ImageRef,
    name: String,
    locked: bool,
    always_on_top: bool,
    hidden: bool,
    click_through: bool,
    opacity: u8,
    scale: f64,
    original_size: bool,
}

impl PinSnapshot {
    fn image_size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(self.image.width_px, self.image.height_px)
    }

    fn display_scale(&self) -> f64 {
        if self.original_size { 1.0 } else { self.scale }
    }

    fn display_opacity(&self) -> u8 {
        if self.original_size {
            100
        } else {
            self.opacity
        }
    }

    fn set_opacity(&mut self, opacity: i16) {
        self.scale = self.display_scale();
        self.opacity = opacity.clamp(10, 100) as u8;
        self.original_size = false;
    }

    fn set_scale(&mut self, scale: f64) -> Result<(), CommandError> {
        if self.locked {
            return Err(CommandError::busy("请先解除锁定，再调整贴图大小。"));
        }
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CommandError::invalid("贴图缩放比例无效。"));
        }
        let longest = self.image.width_px.max(self.image.height_px);
        let pixel_count = f64::from(self.image.width_px) * f64::from(self.image.height_px);
        let max_scale = (f64::from(MAX_IMAGE_SIDE) / f64::from(longest))
            .min((MAX_IMAGE_PIXELS as f64 / pixel_count).sqrt())
            .min(8.0);
        self.scale = scale.clamp(0.01, max_scale);
        self.original_size = false;
        Ok(())
    }
}

struct Pin {
    creator: String,
    snapshot: PinSnapshot,
    ready: bool,
    controls_opening: bool,
}

#[derive(Default)]
pub(super) struct Pins {
    next_id: u64,
    entries: HashMap<String, Pin>,
}

impl ImageTools {
    pub(super) fn pins(&self) -> Result<std::sync::MutexGuard<'_, Pins>, CommandError> {
        self.pins
            .lock()
            .map_err(|_| CommandError::unavailable("贴图暂不可用。"))
    }
}

impl Pins {
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn check_capacity(&self) -> Result<(), CommandError> {
        if self.entries.len() >= MAX_PINS {
            return Err(CommandError::limit(
                "桌面贴图数量已达 12 张，请先关闭已有贴图。",
            ));
        }
        Ok(())
    }

    fn get(&self, label: &str) -> Result<&Pin, CommandError> {
        self.entries.get(label).ok_or_else(closed_pin)
    }

    fn get_mut(&mut self, label: &str) -> Result<&mut Pin, CommandError> {
        self.entries.get_mut(label).ok_or_else(closed_pin)
    }

    fn reserve(
        &mut self,
        creator: &str,
        image: ImageRef,
        name: String,
        scale: f64,
    ) -> Result<PinSnapshot, CommandError> {
        self.check_capacity()?;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| CommandError::limit("贴图编号用尽。"))?;
        let snapshot = PinSnapshot {
            pin_id: self.next_id.to_string(),
            revision: 1,
            image,
            name,
            locked: false,
            always_on_top: true,
            hidden: false,
            click_through: false,
            opacity: 100,
            scale,
            original_size: false,
        };
        self.entries.insert(
            pin_label(&snapshot.pin_id),
            Pin {
                creator: creator.to_string(),
                snapshot: snapshot.clone(),
                ready: false,
                controls_opening: false,
            },
        );
        Ok(snapshot)
    }
}

pub(super) fn release_window(tools: &ImageTools, label: &str) {
    if let Ok(mut pins) = tools.pins() {
        pins.entries.remove(label);
    }
}

fn closed_pin() -> CommandError {
    CommandError::denied("此贴图已关闭。")
}

fn pin_label(id: &str) -> String {
    format!("pin-{id}")
}

fn controls_label(id: &str) -> String {
    format!("pin-control-{id}")
}

fn require_main(window: &WebviewWindow) -> Result<(), CommandError> {
    if window.label() != "main" {
        return Err(CommandError::denied("只有工具箱主窗口可以管理桌面贴图。"));
    }
    Ok(())
}

fn emit_list_changed(app: &AppHandle) {
    let _ = app.emit_to("main", PINS_CHANGED, ());
}

fn publish_pin(app: &AppHandle, snapshot: &PinSnapshot) {
    let _ = app.emit_to(pin_label(&snapshot.pin_id), PIN_CHANGED, snapshot);
    let _ = app.emit_to(controls_label(&snapshot.pin_id), PIN_CHANGED, snapshot);
    emit_list_changed(app);
}

fn schedule_window_layout(app: &AppHandle, layout: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    // Windows can send one of the layout messages during a window operation. Run after it unwinds.
    async_runtime::spawn(async move {
        let pending = app.clone();
        let _ = app.run_on_main_thread(move || layout(&pending));
    });
}

fn build_pin(app: &AppHandle, snapshot: &PinSnapshot) -> Result<WebviewWindow, CommandError> {
    let url = format!("/?window=pin&pinId={}", snapshot.pin_id);
    WebviewWindowBuilder::new(
        app,
        pin_label(&snapshot.pin_id),
        WebviewUrl::App(url.into()),
    )
    .title(&snapshot.name)
    .decorations(false)
    .shadow(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .minimizable(false)
    .maximizable(false)
    .focused(false)
    .visible(false)
    .min_inner_size(1.0, 1.0)
    .build()
    .map_err(|_| CommandError::io("无法创建桌面贴图窗口。"))
}

fn show_pin(window: &WebviewWindow, id: &str, bounds: Bounds) -> Result<(), CommandError> {
    let app = window.app_handle().clone();
    let label = window.label().to_string();
    let release_app = app.clone();
    let release_label = label.clone();
    let controls = controls_label(id);
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            release_image_owner(&release_app, &release_label);
            emit_list_changed(&release_app);
            let controls = controls.clone();
            schedule_window_layout(&release_app, move |app| {
                if let Some(window) = app.get_webview_window(&controls) {
                    let _ = window.destroy();
                }
            });
        }
    });
    geometry::listen_to_layout(window, move || {
        let label = label.clone();
        schedule_window_layout(&app, move |app| {
            if let Some(window) = app.get_webview_window(&label)
                && let Ok(snapshot) = pin_snapshot(&window)
                && !snapshot.hidden
            {
                let _ = resize_pin(
                    &window,
                    snapshot.image_size(),
                    snapshot.display_scale(),
                    false,
                );
            }
        });
    })?;
    geometry::set_bounds(window, bounds)?;
    window
        .show()
        .map_err(|_| CommandError::io("无法显示桌面贴图窗口。"))
}

async fn create_pin(
    source: &WebviewWindow,
    owner: &str,
    image: ImageRef,
    name: String,
    preferred: Option<PhysicalPosition<i32>>,
) -> Result<PinCreated, CommandError> {
    let app = source.app_handle();
    let (pin, window, bounds) = {
        let _work = crate::app_update::begin_work(app)?;
        let monitor = monitor_for(source, preferred);
        let size = PhysicalSize::new(image.width_px, image.height_px);
        // Read through the caller's asset permission before calculating dimensions or creating a window.
        let tools = ImageTools::get(app)?;
        tools.get_image(&image, owner)?;
        let scale = fit_scale(size, monitor.as_ref()).min(1.0);
        let existing_pins = tools.pins()?.entries.len();
        let bounds = initial_bounds(source, monitor.as_ref(), size, scale, existing_pins)?;
        let pin = tools.pins()?.reserve(source.label(), image, name, scale)?;
        let label = pin_label(&pin.pin_id);
        let result =
            grant_image(app, &pin.image, owner, &label).and_then(|()| build_pin(app, &pin));
        match result {
            Ok(window) => (pin, window, bounds),
            Err(error) => {
                release_image_owner(app, &label);
                return Err(error);
            }
        }
    };
    let label = pin_label(&pin.pin_id);
    let new_window = window.clone();
    let new_id = pin.pin_id.clone();
    let result = with_main(app, move |app| {
        show_pin(&new_window, &new_id, bounds)?;
        ImageTools::get(app)?
            .pins()?
            .get_mut(new_window.label())?
            .ready = true;
        emit_list_changed(app);
        Ok(())
    })
    .await;
    if let Err(error) = result {
        let _ = window.destroy();
        release_image_owner(app, &label);
        return Err(error);
    }
    Ok(PinCreated {
        pin_id: pin.pin_id,
        revision: pin.revision,
    })
}

#[derive(Deserialize)]
pub(crate) struct PinCreateRequest {
    source: PinSource,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum PinSource {
    Image { image: ImageRef },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinCreated {
    pin_id: String,
    revision: u64,
}

#[tauri::command]
pub(crate) async fn pin_create(
    window: WebviewWindow,
    request: PinCreateRequest,
) -> Result<PinCreated, CommandError> {
    require_workspace(window.label())?;
    let PinSource::Image { image } = request.source;
    create_pin(&window, window.label(), image, "截图贴图".into(), None).await
}

async fn import_pixels(
    window: &WebviewWindow,
    pixels: RgbaImage,
    name: String,
    preferred: Option<PhysicalPosition<i32>>,
) -> Result<PinCreated, CommandError> {
    // An import only holds this temporary owner until its pin has acquired the asset.
    let app = window.app_handle();
    let owner = format!("{}-pin-import", window.label());
    let image = store_image(app, pixels, std::slice::from_ref(&owner))?;
    let result = create_pin(window, &owner, image.clone(), name, preferred).await;
    super::release_image_owners(app, &image, &[owner]);
    result
}

async fn import_clipboard(
    window: &WebviewWindow,
    preferred: Option<PhysicalPosition<i32>>,
) -> Result<(), CommandError> {
    ImageTools::get(window.app_handle())?
        .pins()?
        .check_capacity()?;
    let window_id = windows_io::owner_window(window)?;
    let pixels = async_runtime::spawn_blocking(move || picture_import::clipboard_image(window_id))
        .await
        .map_err(|_| CommandError::io("未能读取剪贴板图片。"))??;
    import_pixels(window, pixels, "剪贴板贴图".into(), preferred).await?;
    Ok(())
}

pub(crate) fn via_shortcut(app: &AppHandle) {
    let app = app.clone();
    let preferred = cursor_position();
    async_runtime::spawn(async move {
        if let Some(window) = app.get_webview_window("main")
            && let Err(error) = import_clipboard(&window, preferred).await
        {
            let _ = app.emit_to("main", PIN_ERROR, error);
        }
    });
}

#[derive(Deserialize)]
pub(crate) struct PinImportRequest {
    source: ImportSource,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ImportSource {
    Clipboard,
    Files,
    Paths { paths: Vec<PathBuf> },
}

#[derive(Serialize)]
struct PinImportFailure {
    name: String,
    message: String,
}

#[derive(Default, Serialize)]
pub(crate) struct PinImportResult {
    added: usize,
    failed: Vec<PinImportFailure>,
}

#[tauri::command]
pub(crate) async fn pin_import(
    window: WebviewWindow,
    request: PinImportRequest,
) -> Result<PinImportResult, CommandError> {
    require_main(&window)?;
    let mut result = PinImportResult::default();
    let paths = match request.source {
        ImportSource::Clipboard => {
            import_clipboard(&window, None).await?;
            result.added = 1;
            return Ok(result);
        }
        ImportSource::Files => {
            let window_id = windows_io::owner_window(&window)?;
            async_runtime::spawn_blocking(move || picture_import::choose_picture_paths(window_id))
                .await
                .map_err(|_| CommandError::io("未能打开图片选择窗口。"))??
        }
        ImportSource::Paths { paths } => paths,
    };
    for path in paths {
        let name = picture_import::display_name(&path);
        let imported = async {
            ImageTools::get(window.app_handle())?
                .pins()?
                .check_capacity()?;
            let pixels =
                async_runtime::spawn_blocking(move || picture_import::decode_picture(&path))
                    .await
                    .map_err(|_| CommandError::io("未能读取图片文件。"))??;
            import_pixels(&window, pixels, name.clone(), None).await
        }
        .await;
        match imported {
            Ok(_) => result.added += 1,
            Err(error) => result.failed.push(PinImportFailure {
                name,
                message: error.message,
            }),
        }
    }
    Ok(result)
}

#[tauri::command]
pub(crate) fn pin_list(window: WebviewWindow) -> Result<Vec<PinSnapshot>, CommandError> {
    require_main(&window)?;
    let tools = ImageTools::get(window.app_handle())?;
    let pins = tools.pins()?;
    let mut snapshots: Vec<_> = pins
        .entries
        .values()
        .filter(|pin| pin.ready)
        .map(|pin| pin.snapshot.clone())
        .collect();
    snapshots
        .sort_by_key(|snapshot| std::cmp::Reverse(snapshot.pin_id.parse::<u64>().unwrap_or(0)));
    Ok(snapshots)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinRequest {
    pin_id: String,
}

pub(super) fn pin_snapshot(window: &WebviewWindow) -> Result<PinSnapshot, CommandError> {
    let tools = ImageTools::get(window.app_handle())?;
    Ok(tools.pins()?.get(window.label())?.snapshot.clone())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinDetails {
    #[serde(flatten)]
    snapshot: PinSnapshot,
    ocr_languages: Vec<&'static str>,
    ocr_unavailable: Option<&'static str>,
}

#[tauri::command]
pub(crate) async fn pin_get(
    window: WebviewWindow,
    request: PinRequest,
) -> Result<PinDetails, CommandError> {
    let label = pin_label(&request.pin_id);
    let controls = window.label() == controls_label(&request.pin_id);
    if window.label() != label && !controls {
        return Err(CommandError::denied("当前窗口未绑定此贴图。"));
    }
    let app = window.app_handle().clone();
    let snapshot = ImageTools::get(&app)?.pins()?.get(&label)?.snapshot.clone();
    async_runtime::spawn_blocking(move || {
        let ocr_languages = if controls {
            Vec::new()
        } else {
            ocr_languages(&app)
        };
        let ocr_unavailable = (!controls && ocr_languages.is_empty())
            .then_some("缺少离线识字资源，请使用安装版或完整免安装包。");
        PinDetails {
            snapshot,
            ocr_languages,
            ocr_unavailable,
        }
    })
    .await
    .map_err(|_| CommandError::unavailable("无法读取贴图详情。"))
}

pub(super) fn authorize_image(
    window: &WebviewWindow,
    image: &ImageRef,
) -> Result<(), CommandError> {
    if pin_snapshot(window)?.image != *image {
        return Err(CommandError::denied("当前窗口只能处理自身贴图。"));
    }
    Ok(())
}

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum PinUpdateAction {
    SetLocked { value: bool },
    SetHidden { value: bool },
    SetAlwaysOnTop { value: bool },
    SetClickThrough { value: bool },
    SetOpacity { value: u8 },
    ChangeOpacity { amount: i16 },
    SetScale { value: f64 },
    ScaleBy { factor: f64 },
    FitToScreen,
    ToggleOriginal,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinUpdateRequest {
    pin_id: String,
    action: PinUpdateAction,
}

fn build_controls(app: &AppHandle, id: &str) -> Result<WebviewWindow, CommandError> {
    let url = format!("/?window=pin&pinId={id}&controls=1");
    let window = WebviewWindowBuilder::new(app, controls_label(id), WebviewUrl::App(url.into()))
        .title("贴图穿透控制")
        .decorations(false)
        .shadow(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .focused(false)
        .visible(false)
        .min_inner_size(1.0, 1.0)
        .build()
        .map_err(|_| CommandError::io("无法创建贴图穿透控制条。"))?;
    let app = app.clone();
    let id = id.to_string();
    window.on_window_event(move |event| {
        let destroyed = matches!(event, WindowEvent::Destroyed);
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
        } else if !destroyed {
            return;
        }
        let id = id.clone();
        schedule_window_layout(&app, move |app| {
            if !destroyed || app.get_webview_window(&controls_label(&id)).is_none() {
                let _ = apply_pin_update(
                    app,
                    &id,
                    PinUpdateAction::SetClickThrough { value: false },
                    false,
                );
            }
        });
    });
    Ok(window)
}

fn attach_controls_layout(controls: &WebviewWindow) -> Result<(), CommandError> {
    let app = controls.app_handle().clone();
    let label = controls.label().to_string();
    geometry::listen_to_layout(controls, move || {
        let label = label.clone();
        schedule_window_layout(&app, move |app| {
            if let Some(controls) = app.get_webview_window(&label) {
                let _ = geometry::keep_controls_visible(&controls);
            }
        });
    })
}

fn apply_pin_update(
    app: &AppHandle,
    id: &str,
    action: PinUpdateAction,
    cursor_anchor: bool,
) -> Result<PinSnapshot, CommandError> {
    let tools = ImageTools::get(app)?;
    let label = pin_label(id);
    let mut snapshot = tools.pins()?.get(&label)?.snapshot.clone();
    let previous = snapshot.clone();
    let window = app.get_webview_window(&label).ok_or_else(closed_pin)?;
    let controls = app.get_webview_window(&controls_label(id));
    match action {
        PinUpdateAction::SetLocked { value } => snapshot.locked = value,
        PinUpdateAction::SetHidden { value } if value != snapshot.hidden => {
            let error = |_| CommandError::io("无法切换贴图的显示状态。");
            let controls = controls.as_ref().filter(|_| snapshot.click_through);
            if value {
                if let Some(controls) = controls {
                    controls.hide().map_err(error)?;
                }
                if let Err(failure) = window.hide() {
                    if let Some(controls) = controls {
                        let _ = controls.show();
                    }
                    return Err(error(failure));
                }
            } else {
                resize_pin(
                    &window,
                    snapshot.image_size(),
                    snapshot.display_scale(),
                    false,
                )?;
                if let Some(controls) = controls {
                    geometry::keep_controls_visible(controls)?;
                    controls.show().map_err(error)?;
                }
                if let Err(failure) = window.show() {
                    if let Some(controls) = controls {
                        let _ = controls.hide();
                    }
                    return Err(error(failure));
                }
            }
            snapshot.hidden = value;
        }
        PinUpdateAction::SetAlwaysOnTop { value } => {
            window
                .set_always_on_top(value)
                .map_err(|_| CommandError::io("无法调整贴图置顶状态。"))?;
            snapshot.always_on_top = value;
        }
        PinUpdateAction::SetClickThrough { value } if value != snapshot.click_through => {
            if value {
                let controls = controls
                    .as_ref()
                    .ok_or_else(|| CommandError::io("找不到贴图穿透控制条。"))?;
                attach_controls_layout(controls)?;
                geometry::place_controls(&window, controls)?;
                if !snapshot.hidden {
                    controls
                        .show()
                        .map_err(|_| CommandError::io("无法显示贴图穿透控制条。"))?;
                }
            }
            window
                .set_ignore_cursor_events(value)
                .map_err(|_| CommandError::io("无法切换鼠标穿透。"))?;
            snapshot.click_through = value;
        }
        PinUpdateAction::SetOpacity { value } => snapshot.set_opacity(i16::from(value)),
        PinUpdateAction::ChangeOpacity { amount } => {
            snapshot.set_opacity(i16::from(snapshot.display_opacity()).saturating_add(amount));
        }
        PinUpdateAction::SetScale { value } => snapshot.set_scale(value)?,
        PinUpdateAction::ScaleBy { factor } => {
            snapshot.set_scale(snapshot.display_scale() * factor)?
        }
        PinUpdateAction::FitToScreen => {
            let monitor = monitor_for(&window, None);
            snapshot.set_scale(fit_scale(snapshot.image_size(), monitor.as_ref()).min(1.0))?;
        }
        PinUpdateAction::ToggleOriginal if !snapshot.locked => {
            snapshot.original_size = !snapshot.original_size
        }
        _ => {}
    }
    if snapshot == previous {
        return Ok(snapshot);
    }
    if snapshot.display_scale() != previous.display_scale() {
        resize_pin(
            &window,
            snapshot.image_size(),
            snapshot.display_scale(),
            cursor_anchor,
        )?;
    }
    snapshot.revision += 1;
    tools.pins()?.get_mut(&label)?.snapshot = snapshot.clone();
    publish_pin(app, &snapshot);
    if previous.click_through
        && !snapshot.click_through
        && let Some(controls) = controls
    {
        let _ = controls.destroy();
    }
    Ok(snapshot)
}

async fn change_pin(
    app: &AppHandle,
    id: &str,
    action: PinUpdateAction,
    cursor_anchor: bool,
) -> Result<PinSnapshot, CommandError> {
    let label = pin_label(id);
    let opening = if let PinUpdateAction::SetClickThrough { value } = action {
        let tools = ImageTools::get(app)?;
        let mut pins = tools.pins()?;
        let pin = pins.get_mut(&label)?;
        if pin.controls_opening {
            return Err(CommandError::busy("正在准备贴图穿透控制条。"));
        }
        pin.controls_opening = value && !pin.snapshot.click_through;
        pin.controls_opening
    } else {
        false
    };
    let controls = if opening {
        build_controls(app, id).map(Some)
    } else {
        Ok(None)
    };
    let result = match &controls {
        Ok(_) => {
            let id = id.to_string();
            with_main(app, move |app| {
                apply_pin_update(app, &id, action, cursor_anchor)
            })
            .await
        }
        Err(error) => Err(error.clone()),
    };
    if opening {
        if result.is_err()
            && let Ok(Some(controls)) = controls
        {
            let _ = controls.destroy();
        }
        if let Ok(tools) = ImageTools::get(app)
            && let Ok(mut pins) = tools.pins()
            && let Ok(pin) = pins.get_mut(&label)
        {
            pin.controls_opening = false;
        }
    }
    result
}

#[tauri::command]
pub(crate) async fn pin_update(
    window: WebviewWindow,
    request: PinUpdateRequest,
) -> Result<PinSnapshot, CommandError> {
    let caller = window.label();
    let from_pin = caller == pin_label(&request.pin_id);
    if caller != "main"
        && !from_pin
        && !(caller == controls_label(&request.pin_id)
            && matches!(
                request.action,
                PinUpdateAction::SetClickThrough { value: false }
            ))
    {
        return Err(CommandError::denied("当前窗口不能调整此贴图。"));
    }
    let cursor_anchor = from_pin && matches!(request.action, PinUpdateAction::ScaleBy { .. });
    change_pin(
        window.app_handle(),
        &request.pin_id,
        request.action,
        cursor_anchor,
    )
    .await
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum PinDragAction {
    Native,
    Cancel,
}

#[tauri::command]
pub(crate) async fn pin_drag(
    window: WebviewWindow,
    request: Option<PinDragAction>,
) -> Result<(), CommandError> {
    let owner = window.clone();
    let finished = with_main(window.app_handle(), move |app| {
        let tools = ImageTools::get(app)?;
        if matches!(request, Some(PinDragAction::Cancel)) {
            tools.pins()?.get(owner.label())?;
            geometry::cancel_dragging(&owner)?;
            return Ok(None);
        }
        let control_id = owner.label().strip_prefix("pin-control-");
        let allowed = {
            let pins = tools.pins()?;
            if let Some(id) = control_id {
                let snapshot = &pins.get(&pin_label(id))?.snapshot;
                snapshot.click_through && !snapshot.hidden
            } else {
                let snapshot = &pins.get(owner.label())?.snapshot;
                !snapshot.locked && !snapshot.click_through && !snapshot.hidden
            }
        };
        if !allowed {
            return Err(CommandError::denied("当前贴图状态不允许拖动此窗口。"));
        }
        if control_id.is_some() || matches!(request, Some(PinDragAction::Native)) {
            owner
                .start_dragging()
                .map_err(|_| CommandError::io("无法移动贴图窗口。"))?;
            return Ok(None);
        }
        geometry::start_dragging(&owner)
    })
    .await?;
    if let Some(finished) = finished {
        finished.await.map_err(|_| closed_pin())??;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum ManageAction {
    Copy,
    Save,
    CopyAndClose,
    AddToCollage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinManageRequest {
    pin_id: String,
    action: ManageAction,
}

#[tauri::command]
pub(crate) async fn pin_manage(
    window: WebviewWindow,
    request: PinManageRequest,
) -> Result<Option<JobSnapshot>, CommandError> {
    require_main(&window)?;
    let app = window.app_handle();
    let owner = pin_label(&request.pin_id);
    let snapshot = ImageTools::get(app)?.pins()?.get(&owner)?.snapshot.clone();
    match request.action {
        ManageAction::AddToCollage => {
            add_from_owner(
                app,
                &owner,
                snapshot.image,
                CollageSource::Pin,
                snapshot.name,
            )
            .await?;
            Ok(None)
        }
        action => {
            let output = match action {
                ManageAction::Save => ImageAction::SaveImage,
                _ => ImageAction::CopyImage,
            };
            start_image_output(&window, &owner, snapshot.image, output).map(Some)
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PinMenuRequest {
    near_cursor: bool,
    text_selectable: bool,
    has_text_selection: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PinMenuAction {
    CopyImage,
    SaveImage,
    CopyAndClose,
    ToggleText,
    CopySelectedText,
    CopyAllText,
    AddToCollage,
    Close,
}

enum PinMenuSelection {
    Action(PinMenuAction),
    Update(PinUpdateAction),
}

#[derive(Serialize)]
pub(crate) struct PinMenuResult {
    action: Option<PinMenuAction>,
    #[serde(flatten)]
    snapshot: PinSnapshot,
}

struct PopupMenu(HMENU);

impl PopupMenu {
    fn new() -> Result<Self, CommandError> {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return Err(CommandError::io("无法创建贴图菜单。"));
        }
        Ok(Self(menu))
    }

    fn append(&self, id: usize, flags: u32, text: &str) -> Result<(), CommandError> {
        let label: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        if unsafe { AppendMenuW(self.0, flags, id, label.as_ptr()) } == 0 {
            return Err(CommandError::io("无法创建贴图菜单项目。"));
        }
        Ok(())
    }

    fn item(&self, id: usize, text: &str) -> Result<(), CommandError> {
        self.append(id, MF_STRING, text)
    }

    fn separator(&self) -> Result<(), CommandError> {
        self.append(0, MF_SEPARATOR, "")
    }

    fn submenu(&self, menu: Self, name: &str, enabled: bool) -> Result<(), CommandError> {
        let flags = if enabled {
            MF_POPUP
        } else {
            MF_POPUP | MF_GRAYED
        };
        self.append(menu.0 as usize, flags, name)?;
        // A registered submenu is destroyed recursively by the root menu.
        std::mem::forget(menu);
        Ok(())
    }
}

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.0) };
    }
}

fn show_menu(
    window: &WebviewWindow,
    request: &PinMenuRequest,
    pin: &PinSnapshot,
) -> Result<Option<PinMenuSelection>, CommandError> {
    use PinMenuAction::*;
    use PinMenuSelection::*;
    use PinUpdateAction::*;

    let hwnd = window
        .hwnd()
        .map_err(|_| CommandError::io("无法访问贴图窗口。"))?
        .0;
    let position = match request.near_cursor.then(cursor_position).flatten() {
        Some(position) => position,
        None => Bounds::for_window(window)?.center(),
    };
    let menu = PopupMenu::new()?;
    menu.item(1, "复制图片")?;
    menu.item(2, "保存 PNG…")?;
    menu.item(3, "复制并关闭")?;
    menu.item(9, "加入拼图\tAlt+D")?;
    menu.separator()?;
    if request.has_text_selection {
        menu.item(8, "复制选中文字\tCtrl+C")?;
    }
    menu.item(5, "复制全文\tShift+C")?;
    menu.item(
        4,
        if request.text_selectable {
            "关闭文字选取\tE"
        } else {
            "启用文字选取\tE"
        },
    )?;
    menu.separator()?;
    menu.item(
        6,
        if pin.locked {
            "解除锁定"
        } else {
            "锁定贴图"
        },
    )?;
    menu.item(
        10,
        if pin.always_on_top {
            "取消置顶"
        } else {
            "置顶贴图"
        },
    )?;

    let scale = PopupMenu::new()?;
    scale.item(11, "适应屏幕")?;
    scale.item(12, "50%")?;
    scale.item(13, "100%")?;
    scale.item(14, "200%")?;
    menu.submenu(
        scale,
        &format!("缩放 · {:.0}%", pin.display_scale() * 100.0),
        !pin.locked,
    )?;

    let opacity = PopupMenu::new()?;
    opacity.item(15, "降低 5%")?;
    opacity.item(16, "提高 5%")?;
    opacity.item(17, "恢复 100%")?;
    menu.submenu(
        opacity,
        &format!("不透明度 · {}%", pin.display_opacity()),
        true,
    )?;

    menu.item(
        18,
        if pin.click_through {
            "退出鼠标穿透"
        } else {
            "开启鼠标穿透"
        },
    )?;
    menu.item(19, "隐藏贴图")?;
    menu.item(
        7,
        if pin.locked {
            "关闭贴图"
        } else {
            "关闭贴图\tEsc"
        },
    )?;

    let selected = unsafe {
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            position.x,
            position.y,
            0,
            hwnd,
            std::ptr::null(),
        )
    };
    Ok(match selected {
        1 => Some(Action(CopyImage)),
        2 => Some(Action(SaveImage)),
        3 => Some(Action(CopyAndClose)),
        4 => Some(Action(ToggleText)),
        5 => Some(Action(CopyAllText)),
        6 => Some(Update(SetLocked { value: !pin.locked })),
        7 => Some(Action(Close)),
        8 => Some(Action(CopySelectedText)),
        9 => Some(Action(AddToCollage)),
        10 => Some(Update(SetAlwaysOnTop {
            value: !pin.always_on_top,
        })),
        11 => Some(Update(FitToScreen)),
        12 => Some(Update(SetScale { value: 0.5 })),
        13 => Some(Update(SetScale { value: 1.0 })),
        14 => Some(Update(SetScale { value: 2.0 })),
        15 => Some(Update(ChangeOpacity { amount: -5 })),
        16 => Some(Update(ChangeOpacity { amount: 5 })),
        17 => Some(Update(SetOpacity { value: 100 })),
        18 => Some(Update(SetClickThrough {
            value: !pin.click_through,
        })),
        19 => Some(Update(SetHidden { value: true })),
        _ => None,
    })
}

#[tauri::command]
pub(crate) async fn pin_menu(
    window: WebviewWindow,
    request: PinMenuRequest,
) -> Result<PinMenuResult, CommandError> {
    let app = window.app_handle();
    let snapshot = pin_snapshot(&window)?;
    let pin = snapshot.clone();
    let owner = window.clone();
    let selected = with_main(app, move |_| show_menu(&owner, &request, &pin)).await?;
    match selected {
        Some(PinMenuSelection::Update(action)) => {
            let snapshot = change_pin(app, &snapshot.pin_id, action, false).await?;
            Ok(PinMenuResult {
                action: None,
                snapshot,
            })
        }
        action => Ok(PinMenuResult {
            action: match action {
                Some(PinMenuSelection::Action(action)) => Some(action),
                _ => None,
            },
            snapshot: pin_snapshot(&window)?,
        }),
    }
}

#[derive(Serialize)]
pub(crate) struct PinClosed {
    closed: bool,
}

#[tauri::command]
pub(crate) async fn pin_close(
    window: WebviewWindow,
    request: PinRequest,
) -> Result<PinClosed, CommandError> {
    let label = pin_label(&request.pin_id);
    let app = window.app_handle();
    let tools = ImageTools::get(app)?;
    let authorized = window.label() == label
        || window.label() == "main"
        || tools
            .pins()?
            .entries
            .get(&label)
            .is_some_and(|pin| pin.creator == window.label());
    if !authorized {
        return Err(CommandError::denied("当前窗口不能关闭此贴图。"));
    }
    with_main(app, move |app| {
        if !ImageTools::get(app)?.pins()?.entries.contains_key(&label) {
            return Ok(PinClosed { closed: false });
        }
        let Some(window) = app.get_webview_window(&label) else {
            return Ok(PinClosed { closed: false });
        };
        window
            .destroy()
            .map_err(|_| CommandError::io("Windows 未能关闭贴图窗口。"))?;
        release_image_owner(app, &label);
        emit_list_changed(app);
        Ok(PinClosed { closed: true })
    })
    .await
}
