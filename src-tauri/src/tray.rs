use tauri::{App, AppHandle, Emitter, async_runtime, menu::MenuBuilder, tray::TrayIconBuilder};

use crate::{auto_clicker, image_tools::collage};

const TRAY_ID: &str = "pc-timer-tray";
const TRAY_TITLE: &str = "泡泡桌面工具";
const OPEN_MAIN_WINDOW: &str = "open-main-window";
const OPEN_COLLAGE: &str = "open-collage";
const STOP_AUTO_CLICKER: &str = "stop-auto-clicker";
const QUIT: &str = "quit-clock";

pub(crate) fn setup(app: &App) -> tauri::Result<()> {
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::InvalidIcon(std::io::Error::other("找不到应用图标")))?;
    let menu = MenuBuilder::new(app)
        .text(OPEN_MAIN_WINDOW, "打开界面")
        .text(OPEN_COLLAGE, "打开拼图工作台")
        .text(STOP_AUTO_CLICKER, "停止鼠标连点")
        .separator()
        .text(QUIT, format!("退出{TRAY_TITLE}"))
        .build()?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(TRAY_TITLE)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            OPEN_MAIN_WINDOW => {
                let _ = app.emit_to("main", "taskbar-settings-requested", ());
            }
            OPEN_COLLAGE => {
                let app = app.clone();
                async_runtime::spawn_blocking(move || {
                    if let Err(error) = collage::open(&app) {
                        let _ = app.emit_to("main", "toolbox-collage-error", error.message);
                    }
                });
            }
            STOP_AUTO_CLICKER => {
                let _ = auto_clicker::stop(app);
            }
            QUIT => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

pub(crate) fn is_registered(app: &AppHandle) -> bool {
    app.tray_by_id(TRAY_ID)
        .is_some_and(|tray| tray.set_tooltip(Some(TRAY_TITLE)).is_ok())
}
