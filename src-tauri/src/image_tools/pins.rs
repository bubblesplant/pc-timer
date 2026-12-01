use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tauri::{
    Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

use super::{
    CommandError, ImageRef, ImageTools, grant_image, release_image_owner, require_workspace,
};

const MAX_PINS: usize = 12;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinSnapshot {
    pin_id: String,
    revision: u64,
    image: ImageRef,
}

struct Pin {
    creator: String,
    snapshot: PinSnapshot,
}

#[derive(Default)]
pub(super) struct Pins {
    next_id: u64,
    entries: HashMap<String, Pin>,
}

impl ImageTools {
    fn pins(&self) -> Result<std::sync::MutexGuard<'_, Pins>, CommandError> {
        self.pins
            .lock()
            .map_err(|_| CommandError::unavailable("贴图暂不可用。"))
    }
}

impl Pins {
    fn reserve(&mut self, creator: &str, image: ImageRef) -> Result<PinSnapshot, CommandError> {
        if self.entries.len() >= MAX_PINS {
            return Err(CommandError::limit(
                "桌面贴图数量达到上限，请先关闭已有贴图。",
            ));
        }
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| CommandError::limit("贴图编号用尽。"))?;
        let snapshot = PinSnapshot {
            pin_id: self.next_id.to_string(),
            revision: 1,
            image,
        };
        self.entries.insert(
            pin_label(&snapshot.pin_id),
            Pin {
                creator: creator.to_string(),
                snapshot: snapshot.clone(),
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

fn pin_label(id: &str) -> String {
    format!("pin-{id}")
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

fn show_pin(
    owner: &WebviewWindow,
    label: &str,
    snapshot: &PinSnapshot,
) -> Result<(), CommandError> {
    let app = owner.app_handle();
    let monitor = owner.current_monitor().ok().flatten();
    let (max_width, max_height) = monitor.as_ref().map_or((720.0, 540.0), |monitor| {
        let work = monitor.work_area();
        (
            720.0_f64.min(f64::from(work.size.width) / monitor.scale_factor() * 0.7),
            540.0_f64.min(f64::from(work.size.height) / monitor.scale_factor() * 0.7),
        )
    });
    let image_width = f64::from(snapshot.image.width_px);
    let image_height = f64::from(snapshot.image.height_px);
    let image_scale = (max_width / image_width)
        .min(max_height / image_height)
        .min(1.0);
    let width = (image_width * image_scale).max(112.0);
    let height = (image_height * image_scale + 30.0).max(72.0);
    let url = format!("/?window=pin&pinId={}", snapshot.pin_id);
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()))
        .title("桌面贴图")
        .decorations(false)
        .shadow(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .inner_size(width, height)
        .center()
        .build()
        .map_err(|_| CommandError::io("无法创建桌面贴图窗口。"))?;
    let release_app = app.clone();
    let release_label = label.to_string();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            release_image_owner(&release_app, &release_label);
        }
    });
    if let Some(monitor) = &monitor {
        let area = monitor.work_area();
        let size = PhysicalSize::new(
            (width * monitor.scale_factor()).round() as u32,
            (height * monitor.scale_factor()).round() as u32,
        );
        let position = PhysicalPosition::new(
            area.position.x + area.size.width.saturating_sub(size.width) as i32 / 2,
            area.position.y + area.size.height.saturating_sub(size.height) as i32 / 2,
        );
        let _ = window.set_position(position);
        let _ = window.set_size(size);
    }
    if window.show().is_err() {
        let _ = window.destroy();
        return Err(CommandError::io("无法显示桌面贴图窗口。"));
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn pin_create(
    window: WebviewWindow,
    request: PinCreateRequest,
) -> Result<PinCreated, CommandError> {
    let owner = window.label();
    require_workspace(owner)?;
    let app = window.app_handle();
    let PinSource::Image { image } = request.source;
    let tools = ImageTools::get(app)?;
    let pin = tools.pins()?.reserve(owner, image)?;
    let label = pin_label(&pin.pin_id);
    let result =
        grant_image(app, &pin.image, owner, &label).and_then(|()| show_pin(&window, &label, &pin));
    if let Err(error) = result {
        release_image_owner(app, &label);
        return Err(error);
    }
    Ok(PinCreated {
        pin_id: pin.pin_id,
        revision: pin.revision,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinRequest {
    pin_id: String,
}

#[tauri::command]
pub(crate) fn pin_get(
    window: WebviewWindow,
    request: PinRequest,
) -> Result<PinSnapshot, CommandError> {
    let label = pin_label(&request.pin_id);
    if window.label() != label {
        return Err(CommandError::denied("当前窗口未绑定此贴图。"));
    }
    let tools = ImageTools::get(window.app_handle())?;
    let pins = tools.pins()?;
    pins.entries
        .get(&label)
        .map(|pin| pin.snapshot.clone())
        .ok_or_else(|| CommandError::denied("此贴图已关闭。"))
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
    let authorized = {
        let pins = tools.pins()?;
        window.label() == label
            || window.label() == "main"
            || pins
                .entries
                .get(&label)
                .is_some_and(|pin| pin.creator == window.label())
    };
    if !authorized {
        return Err(CommandError::denied("当前窗口不能关闭此贴图。"));
    }
    let Some(pin_window) = app.get_webview_window(&label) else {
        return Ok(PinClosed { closed: false });
    };
    pin_window
        .destroy()
        .map_err(|_| CommandError::io("Windows 未能关闭贴图窗口。"))?;
    release_image_owner(app, &label);
    Ok(PinClosed { closed: true })
}
