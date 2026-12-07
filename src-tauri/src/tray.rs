use tauri::{App, AppHandle, Emitter, menu::MenuBuilder, tray::TrayIconBuilder};

use crate::auto_clicker;

const TRAY_ID: &str = "pc-timer-tray";
const TRAY_TITLE: &str = "泡泡桌面工具";
const OPEN_SETTINGS: &str = "open-clock-settings";
const STOP_AUTO_CLICKER: &str = "stop-auto-clicker";
const QUIT: &str = "quit-clock";

pub(crate) fn setup(app: &App) -> tauri::Result<()> {
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::InvalidIcon(std::io::Error::other("找不到应用图标")))?;
    let menu = MenuBuilder::new(app)
        .text(OPEN_SETTINGS, "打开设置")
        .text(STOP_AUTO_CLICKER, "停止鼠标连点")
        .separator()
        .text(QUIT, format!("退出{TRAY_TITLE}"))
        .build()?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(TRAY_TITLE)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            OPEN_SETTINGS => {
                let _ = app.emit_to("main", "taskbar-settings-requested", ());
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
