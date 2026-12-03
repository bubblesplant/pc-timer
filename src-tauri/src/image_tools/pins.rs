use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tauri::{
    Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetWindowRect, HMENU,
        MF_SEPARATOR, MF_STRING, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        TrackPopupMenu,
    },
};

use super::{
    CommandError, ImageRef, ImageTools, grant_image, release_image_owner, require_workspace,
};

const MAX_PINS: usize = 12;
const PIN_SHADOW_INSET: f64 = 18.0;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinSnapshot {
    pin_id: String,
    revision: u64,
    image: ImageRef,
    locked: bool,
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
            locked: false,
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

fn pin_window_size(
    image: PhysicalSize<u32>,
    work_area: Option<PhysicalSize<u32>>,
    scale_factor: f64,
) -> PhysicalSize<u32> {
    let area = work_area.unwrap_or(PhysicalSize::new(u32::MAX, u32::MAX));
    let width_limit = area.width.max(1);
    let height_limit = area.height.max(1);
    let fit = (f64::from(width_limit) / f64::from(image.width))
        .min(f64::from(height_limit) / f64::from(image.height))
        .min(1.0);
    let shadow = 2 * (PIN_SHADOW_INSET * scale_factor).round() as u32;
    let padded_edge = |edge, limit| {
        ((f64::from(edge) * fit).round().max(1.0) as u32)
            .saturating_add(shadow)
            .min(limit)
    };
    PhysicalSize::new(
        padded_edge(image.width, width_limit),
        padded_edge(image.height, height_limit),
    )
}

fn show_pin(
    owner: &WebviewWindow,
    label: &str,
    snapshot: &PinSnapshot,
) -> Result<(), CommandError> {
    let app = owner.app_handle();
    let monitor = owner
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| owner.primary_monitor().ok().flatten());
    let area = monitor.as_ref().map(|monitor| monitor.work_area());
    let scale_factor = monitor.as_ref().map_or_else(
        || owner.scale_factor().unwrap_or(1.0),
        |monitor| monitor.scale_factor(),
    );
    let size = pin_window_size(
        PhysicalSize::new(snapshot.image.width_px, snapshot.image.height_px),
        area.map(|area| area.size),
        scale_factor,
    );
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
        .inner_size(
            f64::from(size.width) / scale_factor,
            f64::from(size.height) / scale_factor,
        )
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
    let shown = (|| {
        if let Some(area) = area {
            window.set_position(PhysicalPosition::new(
                area.position.x + area.size.width.saturating_sub(size.width) as i32 / 2,
                area.position.y + area.size.height.saturating_sub(size.height) as i32 / 2,
            ))?;
        }
        window.set_size(size)?;
        window.show()
    })();
    if shown.is_err() {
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
    let _work = crate::app_update::begin_work(app)?;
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

pub(super) fn authorize_output(
    window: &WebviewWindow,
    image: &ImageRef,
) -> Result<(), CommandError> {
    let tools = ImageTools::get(window.app_handle())?;
    if tools
        .pins()?
        .entries
        .get(window.label())
        .is_some_and(|pin| pin.snapshot.image == *image)
    {
        Ok(())
    } else {
        Err(CommandError::denied("当前窗口只能输出自身贴图。"))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PinMenuRequest {
    near_cursor: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PinMenuAction {
    CopyImage,
    SaveImage,
    CopyAndClose,
    Close,
}

enum PinMenuSelection {
    Action(PinMenuAction),
    ToggleLock,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PinMenuResult {
    action: Option<PinMenuAction>,
    revision: u64,
    locked: bool,
}

struct PopupMenu(HMENU);

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.0) };
    }
}

fn show_menu(
    window: &WebviewWindow,
    near_cursor: bool,
    locked: bool,
) -> Result<Option<PinMenuSelection>, CommandError> {
    let handle = window
        .hwnd()
        .map_err(|_| CommandError::io("无法访问贴图窗口。"))?
        .0;
    let mut position = POINT::default();
    if !near_cursor || unsafe { GetCursorPos(&mut position) } == 0 {
        let mut bounds = RECT::default();
        if unsafe { GetWindowRect(handle, &mut bounds) } == 0 {
            return Err(CommandError::io("无法定位贴图菜单。"));
        }
        position.x = bounds.left + (bounds.right - bounds.left) / 2;
        position.y = bounds.top + (bounds.bottom - bounds.top) / 2;
    }
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return Err(CommandError::io("无法创建贴图菜单。"));
    }
    let menu = PopupMenu(menu);
    let append = |id, text: &str| {
        let label: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { AppendMenuW(menu.0, MF_STRING, id, label.as_ptr()) != 0 }
    };
    let separator = || unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, std::ptr::null()) != 0 };
    if !append(1, "复制图片")
        || !append(2, "保存 PNG…")
        || !append(3, "复制并关闭")
        || !separator()
        || !append(
            4,
            if locked {
                "解除锁定"
            } else {
                "锁定贴图"
            },
        )
        || !append(
            5,
            if locked {
                "关闭贴图"
            } else {
                "关闭贴图\tEsc"
            },
        )
    {
        return Err(CommandError::io("无法创建贴图菜单项目。"));
    }
    let selected = unsafe {
        SetForegroundWindow(handle);
        TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            position.x,
            position.y,
            0,
            handle,
            std::ptr::null(),
        )
    };
    Ok(match selected {
        1 => Some(PinMenuSelection::Action(PinMenuAction::CopyImage)),
        2 => Some(PinMenuSelection::Action(PinMenuAction::SaveImage)),
        3 => Some(PinMenuSelection::Action(PinMenuAction::CopyAndClose)),
        4 => Some(PinMenuSelection::ToggleLock),
        5 => Some(PinMenuSelection::Action(PinMenuAction::Close)),
        _ => None,
    })
}

#[tauri::command]
pub(crate) async fn pin_menu(
    window: WebviewWindow,
    request: PinMenuRequest,
) -> Result<PinMenuResult, CommandError> {
    let app = window.app_handle();
    let label = window.label().to_string();
    crate::capture::with_main(app, move |app| {
        let tools = ImageTools::get(app)?;
        let unavailable = || CommandError::denied("当前窗口未绑定有效贴图。");
        let locked = tools
            .pins()?
            .entries
            .get(&label)
            .ok_or_else(unavailable)?
            .snapshot
            .locked;
        let window = app
            .get_webview_window(&label)
            .ok_or_else(|| CommandError::denied("此贴图已关闭。"))?;
        let selected = show_menu(&window, request.near_cursor, locked)?;
        let mut pins = tools.pins()?;
        let snapshot = &mut pins
            .entries
            .get_mut(&label)
            .ok_or_else(unavailable)?
            .snapshot;
        let action = match selected {
            Some(PinMenuSelection::ToggleLock) => {
                if snapshot.locked == locked {
                    snapshot.locked = !locked;
                    snapshot.revision += 1;
                }
                None
            }
            Some(PinMenuSelection::Action(action)) => Some(action),
            None => None,
        };
        Ok(PinMenuResult {
            action,
            revision: snapshot.revision,
            locked: snapshot.locked,
        })
    })
    .await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_shadow_without_resizing_a_pin_at_fractional_dpi() {
        let area = Some(PhysicalSize::new(1920, 1040));
        assert_eq!(
            pin_window_size(PhysicalSize::new(1200, 800), area, 1.25),
            PhysicalSize::new(1246, 846),
        );
        assert_eq!(
            pin_window_size(PhysicalSize::new(32, 24), area, 1.25),
            PhysicalSize::new(78, 70),
        );
    }

    #[test]
    fn uses_remaining_space_for_shadow_when_the_pin_almost_fills_the_screen() {
        assert_eq!(
            pin_window_size(
                PhysicalSize::new(1900, 1020),
                Some(PhysicalSize::new(1920, 1040)),
                1.0,
            ),
            PhysicalSize::new(1920, 1040),
        );
    }

    #[test]
    fn fits_oversized_pins_to_the_work_area() {
        assert_eq!(
            pin_window_size(
                PhysicalSize::new(3840, 1600),
                Some(PhysicalSize::new(1920, 1040)),
                1.0,
            ),
            PhysicalSize::new(1920, 836),
        );
    }
}
