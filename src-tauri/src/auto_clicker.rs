use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{App, AppHandle, Emitter, Manager, State, WebviewWindow, async_runtime};
use tauri_plugin_global_shortcut::{Shortcut, ShortcutState};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, SendInput,
};

use crate::{
    mouse_macro,
    shortcuts::{self, ActionId, Chord},
    toolbox_error::CommandError,
};

mod engine;

use engine::Engine;

const STATE_CHANGED: &str = "auto-clicker-state-changed";
const SETTINGS_FILE: &str = "auto-clicker.json";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum MouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AutoClickerSettings {
    button: MouseButton,
    interval_ms: u64,
    shortcut: String,
}

impl Default for AutoClickerSettings {
    fn default() -> Self {
        Self {
            button: MouseButton::Left,
            interval_ms: 500,
            shortcut: "Ctrl+Alt+F8".to_owned(),
        }
    }
}

impl AutoClickerSettings {
    fn validate(&self) -> Result<Chord, CommandError> {
        if !(50..=60_000).contains(&self.interval_ms) {
            return Err(CommandError::invalid(
                "点击间隔必须是 50 到 60000 毫秒之间的整数。",
            ));
        }
        Chord::parse(&self.shortcut)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AutoClickerState {
    revision: u64,
    settings: AutoClickerSettings,
    running: bool,
    shortcut_registered: bool,
    error: Option<String>,
}

struct AutoClicker {
    settings_file: Result<PathBuf, String>,
    engine: Arc<Engine>,
}

fn load_settings(path: &Path) -> Result<AutoClickerSettings, String> {
    let error = || "无法读取已保存的连点器设置，已使用默认值。请重新保存。".to_owned();
    let content = match fs::read(path) {
        Ok(content) => content,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Default::default()),
        Err(_) => return Err(error()),
    };
    let mut settings: AutoClickerSettings =
        serde_json::from_slice(&content).map_err(|_| error())?;
    settings.shortcut = settings.validate().map_err(|_| error())?.text;
    Ok(settings)
}

pub(crate) fn emit_state(app: &AppHandle, state: &AutoClickerState) {
    let _ = app.emit_to("main", STATE_CHANGED, state);
}

pub(crate) fn hotkey(
    app: &AppHandle,
    shortcut: Shortcut,
    state: ShortcutState,
) -> Option<AutoClickerState> {
    let _work = crate::app_update::begin_work(app).ok()?;
    if mouse_macro::is_active(app) {
        return None;
    }
    app.try_state::<AutoClicker>()?
        .engine
        .hotkey(shortcut, state)
}

pub(crate) fn is_running(app: &AppHandle) -> bool {
    app.try_state::<AutoClicker>()
        .is_some_and(|clicker| clicker.engine.snapshot().running)
}

fn mouse_input(flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn click_with(button: MouseButton, send: impl Fn(&[INPUT]) -> u32) -> Result<(), String> {
    let (down, up) = match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
    };
    let events = [mouse_input(down), mouse_input(up)];
    match send(&events) {
        2 => Ok(()),
        sent => {
            if sent == 1 && send(&events[1..]) != 1 {
                return Err(
                    "Windows 未能释放模拟按下的鼠标键，连点器已停止。请手动按下再松开该鼠标键。"
                        .to_owned(),
                );
            }
            Err("Windows 未能完整发送鼠标点击，连点器已停止。目标可能以管理员身份运行，或当前处于安全桌面。".to_owned())
        }
    }
}

fn click(button: MouseButton) -> Result<(), String> {
    click_with(button, |events| unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    })
}

pub(crate) fn setup(app: &App) {
    let settings_file = app
        .path()
        .app_local_data_dir()
        .map(|directory| directory.join(SETTINGS_FILE))
        .map_err(|_| "找不到连点器设置保存目录。".to_owned());
    let loaded = settings_file
        .as_deref()
        .map_err(Clone::clone)
        .and_then(load_settings);
    let (settings, load_error) = match loaded {
        Ok(settings) => (settings, None),
        Err(error) => (AutoClickerSettings::default(), Some(error)),
    };
    let app = app.handle();
    let (shortcut, error) = shortcuts::initialize(
        app,
        ActionId::ToggleAutoClicker,
        settings.validate().ok(),
        load_error,
    );
    let engine = Arc::new(Engine::new(settings, shortcut, error));
    let worker = engine.clone();
    let emitter = app.clone();
    if thread::Builder::new()
        .name("auto-clicker".to_owned())
        .spawn(move || worker.run(click, |state| emit_state(&emitter, &state)))
        .is_err()
    {
        engine.worker_failed("无法启动连点器线程，请重启应用后再试。".to_owned());
    }
    app.manage(AutoClicker {
        settings_file,
        engine,
    });
}

fn main_window(window: &WebviewWindow) -> Result<&AppHandle, String> {
    if window.label() != "main" {
        return Err("只有设置主窗口可以修改连点器。".to_owned());
    }
    Ok(window.app_handle())
}

fn clicker_state(app: &AppHandle) -> Result<State<'_, AutoClicker>, String> {
    app.try_state::<AutoClicker>()
        .ok_or_else(|| "连点器尚未初始化，请稍后再试。".to_owned())
}

#[tauri::command]
pub(crate) fn get_auto_clicker_state(window: WebviewWindow) -> Result<AutoClickerState, String> {
    Ok(clicker_state(main_window(&window)?)?.engine.snapshot())
}

#[tauri::command]
pub(crate) async fn configure_auto_clicker(
    window: WebviewWindow,
    settings: Value,
) -> Result<AutoClickerState, String> {
    let app = main_window(&window)?.clone();
    let settings: AutoClickerSettings = serde_json::from_value(settings)
        .map_err(|_| "连点器设置格式不正确；请填写鼠标键、整数间隔和快捷键。".to_owned())?;
    let chord = settings.validate().map_err(|error| error.message)?;
    async_runtime::spawn_blocking(move || {
        shortcuts::with_commit(&app, || configure(&app, settings, chord))
            .map_err(|error| error.message)
    })
    .await
    .map_err(|_| "无法保存连点器设置，请重试。".to_owned())?
}

fn configure(
    app: &AppHandle,
    mut settings: AutoClickerSettings,
    chord: Chord,
) -> Result<AutoClickerState, CommandError> {
    let clicker = clicker_state(app).map_err(CommandError::unavailable)?;
    let path = clicker
        .settings_file
        .as_deref()
        .map_err(|message| CommandError::unavailable(message.clone()))?;
    settings.shortcut.clone_from(&chord.text);
    let (state, changed) = clicker
        .engine
        .configure(settings, chord.shortcut, |_, settings| {
            shortcuts::configure_binding(app, ActionId::ToggleAutoClicker, Some(chord), || {
                shortcuts::persist_json(path, settings, "无法保存连点器设置。")
            })
        })?;
    if changed {
        emit_state(app, &state);
    }
    Ok(state)
}

pub(crate) fn configure_shortcut(app: &AppHandle, chord: Chord) -> Result<(), CommandError> {
    let settings = clicker_state(app)
        .map_err(CommandError::unavailable)?
        .engine
        .snapshot()
        .settings;
    configure(app, settings, chord).map(|_| ())
}

fn set_running(app: &AppHandle, running: bool) -> Result<AutoClickerState, String> {
    let clicker = clicker_state(app)?;
    let (state, changed) = if running {
        let _work = crate::app_update::begin_work(app).map_err(|error| error.message)?;
        shortcuts::while_not_recording(app, || {
            if mouse_macro::is_active(app) {
                return Err(CommandError::busy("请先停止鼠标录制或播放，再开始连点。"));
            }
            clicker.engine.set_running(true).map_err(CommandError::busy)
        })
        .map_err(|error| error.message)?
    } else {
        clicker.engine.set_running(false)?
    };
    if changed {
        emit_state(app, &state);
    }
    Ok(state)
}

#[tauri::command]
pub(crate) fn set_auto_clicker_running(
    window: WebviewWindow,
    running: Value,
) -> Result<AutoClickerState, String> {
    let running = running
        .as_bool()
        .ok_or_else(|| "连点器的启停参数不正确。".to_owned())?;
    set_running(main_window(&window)?, running)
}

pub(crate) fn stop(app: &AppHandle) -> Result<AutoClickerState, String> {
    set_running(app, false)
}

pub(crate) fn shutdown(app: &AppHandle) {
    if let Some(clicker) = app.try_state::<AutoClicker>() {
        clicker.engine.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn validates_bounds_and_shared_shortcuts() {
        for (shortcut, interval_ms) in [
            ("Ctrl+Alt+F1", 50),
            ("Ctrl+Shift+F11", 60_000),
            ("Alt+Shift+Z", 500),
            ("Ctrl+Alt+Shift+0", 500),
            ("F8", 500),
            ("Ctrl+F8", 500),
            ("Alt+Ctrl+F8", 500),
            ("Ctrl+Alt+z", 500),
        ] {
            let settings = AutoClickerSettings {
                shortcut: shortcut.to_owned(),
                interval_ms,
                ..Default::default()
            };
            assert!(settings.validate().is_ok(), "{settings:?}");
        }
        for (shortcut, interval_ms) in [
            ("Ctrl+Alt+F8", 49),
            ("Ctrl+Alt+F8", 60_001),
            ("Ctrl+Alt+F12", 500),
            ("Ctrl+Alt+F01", 500),
            ("Z", 500),
            ("Ctrl+Ctrl+F8", 500),
        ] {
            let settings = AutoClickerSettings {
                shortcut: shortcut.to_owned(),
                interval_ms,
                ..Default::default()
            };
            assert!(settings.validate().is_err(), "{settings:?}");
        }
    }

    #[test]
    fn serializes_only_configuration_for_storage() {
        let settings = AutoClickerSettings::default();
        let persisted =
            serde_json::json!({ "button": "left", "intervalMs": 500, "shortcut": "Ctrl+Alt+F8" });
        assert_eq!(serde_json::to_value(&settings).unwrap(), persisted);
        assert_eq!(
            serde_json::from_value::<AutoClickerSettings>(persisted.clone()).unwrap(),
            settings
        );
        let snapshot = Engine::new(settings, None, None).snapshot();
        assert_eq!(
            serde_json::to_value(snapshot).unwrap(),
            serde_json::json!({
                "revision": 0, "settings": persisted, "running": false, "shortcutRegistered": false, "error": null
            })
        );
    }

    #[test]
    fn sends_a_button_pair_without_moving_the_mouse() {
        for (button, down, up) in [
            (MouseButton::Left, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            (
                MouseButton::Middle,
                MOUSEEVENTF_MIDDLEDOWN,
                MOUSEEVENTF_MIDDLEUP,
            ),
            (
                MouseButton::Right,
                MOUSEEVENTF_RIGHTDOWN,
                MOUSEEVENTF_RIGHTUP,
            ),
        ] {
            click_with(button, |events| {
                assert_eq!(events.len(), 2);
                for (event, expected) in events.iter().zip([down, up]) {
                    assert_eq!(event.r#type, INPUT_MOUSE);
                    let mouse = unsafe { event.Anonymous.mi };
                    assert_eq!(
                        (mouse.dwFlags, mouse.dx, mouse.dy, mouse.mouseData),
                        (expected, 0, 0, 0)
                    );
                }
                2
            })
            .unwrap();
        }
    }

    #[test]
    fn attempts_to_release_a_partially_sent_button_and_reports_failure() {
        let lengths = RefCell::new(Vec::new());
        let result = click_with(MouseButton::Left, |events| {
            lengths.borrow_mut().push(events.len());
            if events.len() == 1 {
                assert_eq!(
                    unsafe { events[0].Anonymous.mi.dwFlags },
                    MOUSEEVENTF_LEFTUP
                );
            }
            1
        });
        assert!(result.is_err());
        assert_eq!(lengths.into_inner(), [2, 1]);
    }
}
