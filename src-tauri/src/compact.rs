use std::{
    io,
    ptr::null_mut,
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
    time::{Duration, Instant},
};

use tauri::{Emitter, LogicalUnit, Manager, WebviewWindow, WindowSizeConstraints, async_runtime};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::WindowsAndMessaging::{
            GetWindowPlacement, HWND_NOTOPMOST, HWND_TOPMOST, IsWindowVisible, SWP_HIDEWINDOW,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
            SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT,
        },
    },
    core::{PCWSTR, w},
};

use crate::taskbar_clock::{self, ClockMode, TaskbarClock};

const TRACK_INTERVAL: Duration = Duration::from_millis(350);
const RESTORE_AFTER: Duration = Duration::from_secs(2);
const UNAVAILABLE_EVENT: &str = "taskbar-clock-unavailable";
const APPEARANCE_EVENT: &str = "taskbar-appearance-changed";
const PERSONALIZE_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const ACCENT_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent");

#[derive(Default)]
pub(crate) struct CompactMode(Mutex<Option<WindowSnapshot>>);

struct WindowSnapshot {
    normal: NormalWindow,
    mode: ClockMode,
    clock: TaskbarClock,
    unavailable_since: Option<Instant>,
    appearance: TaskbarAppearance,
    tracking: Arc<()>,
}

#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct TaskbarAppearance {
    dark: bool,
    accent: Option<String>,
}

struct NormalWindow {
    placement: WINDOWPLACEMENT,
    constraints: WindowSizeConstraints,
    decorated: bool,
    resizable: bool,
    maximizable: bool,
    shadow: bool,
    skip_taskbar: bool,
}

fn registry_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

fn accent_rgb(color: u32) -> String {
    let [red, green, blue, _alpha] = color.to_le_bytes();
    format!("#{red:02x}{green:02x}{blue:02x}")
}

fn taskbar_appearance() -> TaskbarAppearance {
    let dark = registry_dword(PERSONALIZE_KEY, w!("SystemUsesLightTheme")).unwrap_or(0) == 0;
    let color_enabled = registry_dword(PERSONALIZE_KEY, w!("ColorPrevalence")).unwrap_or(0) != 0;
    let accent = if color_enabled {
        registry_dword(ACCENT_KEY, w!("StartColorMenu")).map(accent_rgb)
    } else {
        None
    };
    TaskbarAppearance { dark, accent }
}

fn window_result<T>(result: tauri::Result<T>, step: &str) -> Result<T, String> {
    result.map_err(|error| format!("{step}：{error}"))
}

fn native_result(result: i32, step: &str) -> Result<(), String> {
    if result == 0 {
        return Err(format!("{step}：{}", io::Error::last_os_error()));
    }
    Ok(())
}

fn snapshot(window: &WebviewWindow, handle: HWND) -> Result<NormalWindow, String> {
    let config = window
        .app_handle()
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == window.label())
        .ok_or_else(|| "找不到设置窗口配置。".to_owned())?;
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    native_result(
        unsafe { GetWindowPlacement(handle, &mut placement) },
        "无法记录设置窗口的位置和大小",
    )?;
    let to_logical = |value| LogicalUnit(value).into();
    Ok(NormalWindow {
        placement,
        constraints: WindowSizeConstraints {
            min_width: config.min_width.map(to_logical),
            min_height: config.min_height.map(to_logical),
            max_width: config.max_width.map(to_logical),
            max_height: config.max_height.map(to_logical),
        },
        decorated: window_result(window.is_decorated(), "无法读取窗口边框状态")?,
        resizable: window_result(window.is_resizable(), "无法读取窗口大小限制")?,
        maximizable: window_result(window.is_maximizable(), "无法读取窗口最大化状态")?,
        shadow: config.shadow,
        skip_taskbar: config.skip_taskbar,
    })
}

fn hide_clock(handle: HWND) -> Result<(), String> {
    if unsafe { IsWindowVisible(handle) } == 0 {
        return Ok(());
    }
    native_result(
        unsafe {
            SetWindowPos(
                handle,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW,
            )
        },
        "无法收起任务栏小钟",
    )
}

fn position_clock(
    window: &WebviewWindow,
    handle: HWND,
    clock: &TaskbarClock,
    verify_cover: bool,
) -> Result<(), String> {
    if !clock.is_current() {
        return Err("任务栏位置刚有变化，请重试。".to_owned());
    }
    if clock.fullscreen_is_active(handle) {
        return hide_clock(handle);
    }

    let bounds = clock.bounds;
    let fits = || {
        window.inner_size().ok() == Some(bounds.size)
            && window.outer_size().ok() == Some(bounds.size)
            && window.outer_position().ok() == Some(bounds.position)
    };
    if !fits() {
        hide_clock(handle)?;
        for _attempt in 0..2 {
            native_result(
                unsafe {
                    SetWindowPos(
                        handle,
                        HWND_TOPMOST,
                        bounds.position.x,
                        bounds.position.y,
                        bounds.size.width as i32,
                        bounds.size.height as i32,
                        SWP_NOACTIVATE,
                    )
                },
                "无法移动任务栏小钟",
            )?;
            if fits() {
                break;
            }
        }
        if !fits() {
            return Err("Windows 未能把小钟限制在指定范围内。".to_owned());
        }
    }
    if unsafe { IsWindowVisible(handle) } != 0 && !clock.taskbar_covers_target() {
        return Ok(());
    }
    native_result(
        unsafe {
            SetWindowPos(
                handle,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            )
        },
        "无法显示任务栏小钟",
    )?;
    if verify_cover && clock.taskbar_covers_target() {
        return Err("找到了原时钟，但任务栏仍挡住小钟的位置。〔C9〕".to_owned());
    }
    Ok(())
}

fn show_clock(window: &WebviewWindow, handle: HWND, clock: &TaskbarClock) -> Result<(), String> {
    if window_result(window.is_maximized(), "无法读取当前窗口状态")? {
        window_result(window.unmaximize(), "无法退出最大化")?;
    }
    window_result(window.set_resizable(false), "无法固定小钟窗口大小")?;
    window_result(window.set_maximizable(false), "无法禁用窗口最大化")?;
    window_result(window.set_decorations(false), "无法隐藏窗口标题栏")?;
    window_result(window.set_shadow(false), "无法隐藏小钟外框")?;
    window_result(
        window.set_size_constraints(WindowSizeConstraints::default()),
        "无法清除设置窗口的尺寸限制",
    )?;
    window_result(window.set_skip_taskbar(true), "无法隐藏应用的任务栏按钮")?;
    position_clock(window, handle, clock, false)
}

fn show_normal(window: &WebviewWindow, handle: HWND, normal: &NormalWindow) -> Result<(), String> {
    native_result(
        unsafe {
            SetWindowPos(
                handle,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
        },
        "无法取消小钟置顶",
    )?;
    window_result(
        window.set_decorations(normal.decorated),
        "无法恢复窗口标题栏",
    )?;
    window_result(window.set_shadow(normal.shadow), "无法恢复窗口外框")?;
    window_result(
        window.set_maximizable(normal.maximizable),
        "无法恢复窗口最大化",
    )?;
    window_result(
        window.set_resizable(normal.resizable),
        "无法恢复窗口调整能力",
    )?;
    window_result(
        window.set_size_constraints(normal.constraints),
        "无法恢复窗口尺寸限制",
    )?;
    window_result(
        window.set_skip_taskbar(normal.skip_taskbar),
        "无法恢复应用的任务栏按钮",
    )?;
    native_result(
        unsafe { SetWindowPlacement(handle, &normal.placement) },
        "无法恢复设置窗口的位置和大小",
    )
}

fn refresh_taskbar_clock(
    window: &WebviewWindow,
    handle: HWND,
    tracking: &Weak<()>,
    result: Result<TaskbarClock, &'static str>,
) {
    let state = window.state::<CompactMode>();
    let Ok(mut saved) = state.0.try_lock() else {
        return;
    };
    let Some(previous) = saved
        .as_mut()
        .filter(|snapshot| tracking.ptr_eq(&Arc::downgrade(&snapshot.tracking)))
    else {
        return;
    };

    let result = result.map_err(str::to_owned).and_then(|clock| {
        position_clock(window, handle, &clock, previous.mode == ClockMode::Cover)?;
        previous.clock = clock;
        Ok(())
    });
    if let Err(error) = result {
        let _ = hide_clock(handle);
        let since = previous.unavailable_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= RESTORE_AFTER && show_normal(window, handle, &previous.normal).is_ok()
        {
            *saved = None;
            let _ = window.emit(UNAVAILABLE_EVENT, error);
        }
    } else {
        previous.unavailable_since = None;
        let appearance = taskbar_appearance();
        if appearance != previous.appearance && window.emit(APPEARANCE_EVENT, &appearance).is_ok() {
            previous.appearance = appearance;
        }
    }
}

fn track_taskbar(window: WebviewWindow, handle: isize, mode: ClockMode) -> Result<Arc<()>, String> {
    let tracking = Arc::new(());
    let owner = Arc::downgrade(&tracking);
    thread::Builder::new()
        .name("taskbar-clock".to_owned())
        .spawn(move || {
            while owner.strong_count() != 0 {
                thread::sleep(TRACK_INTERVAL);
                if owner.strong_count() == 0 {
                    break;
                }
                let result = taskbar_clock::locate(handle, mode);
                if owner.strong_count() == 0 {
                    break;
                }
                let window_to_update = window.clone();
                let tracking = owner.clone();
                let (finished, update) = mpsc::channel();
                let scheduled = window.run_on_main_thread(move || {
                    refresh_taskbar_clock(&window_to_update, handle as HWND, &tracking, result);
                    let _ = finished.send(());
                });
                if scheduled.is_err() || update.recv().is_err() {
                    break;
                }
            }
        })
        .map_err(|_| "无法跟随任务栏的位置。".to_owned())?;
    Ok(tracking)
}

fn apply_compact_mode(
    window: &WebviewWindow,
    placement: Option<(ClockMode, TaskbarClock)>,
) -> Result<Option<TaskbarAppearance>, String> {
    let handle = window_result(window.hwnd(), "无法找到主窗口")?.0;
    let state = window.state::<CompactMode>();
    let mut saved = state
        .0
        .lock()
        .map_err(|_| "无法读取窗口状态。".to_owned())?;
    if let Some((mode, clock)) = placement {
        if let Some(previous) = saved.as_mut() {
            if previous.mode != mode {
                let tracking = track_taskbar(window.clone(), handle as isize, mode)?;
                if let Err(error) = position_clock(window, handle, &clock, false) {
                    let _ = hide_clock(handle);
                    return Err(error);
                }
                previous.mode = mode;
                previous.clock = clock;
                previous.tracking = tracking;
                previous.unavailable_since = None;
            }
            return Ok(Some(previous.appearance.clone()));
        }
        let appearance = taskbar_appearance();
        let normal = snapshot(window, handle)?;
        let tracking = track_taskbar(window.clone(), handle as isize, mode)?;
        if let Err(error) = show_clock(window, handle, &clock) {
            show_normal(window, handle, &normal)
                .map_err(|restore_error| format!("{error}；{restore_error}"))?;
            return Err(error);
        }
        *saved = Some(WindowSnapshot {
            normal,
            mode,
            clock,
            unavailable_since: None,
            appearance: appearance.clone(),
            tracking,
        });
        return Ok(Some(appearance));
    } else if let Some(previous) = saved.as_ref() {
        if let Err(error) = show_normal(window, handle, &previous.normal) {
            if previous.unavailable_since.is_none() && previous.clock.is_current() {
                show_clock(window, handle, &previous.clock)
                    .map_err(|restore_error| format!("{error}；{restore_error}"))?;
            } else {
                let _ = hide_clock(handle);
            }
            return Err(error);
        }
        *saved = None;
    }
    Ok(None)
}

#[tauri::command]
pub(crate) async fn set_compact_mode(
    window: WebviewWindow,
    mode: Option<ClockMode>,
) -> Result<Option<TaskbarAppearance>, String> {
    if window.label() != "main" {
        return Err("只有主窗口可以切换小钟模式。".to_owned());
    }
    let placement = if let Some(mode) = mode {
        let handle = window_result(window.hwnd(), "无法找到主窗口")?.0 as isize;
        let clock = async_runtime::spawn_blocking(move || taskbar_clock::locate(handle, mode))
            .await
            .map_err(|_| "无法读取 Windows 任务栏的位置。".to_owned())??;
        Some((mode, clock))
    } else {
        None
    };
    let (finished, mut result) = async_runtime::channel(1);
    let window_to_update = window.clone();
    window_result(
        window.run_on_main_thread(move || {
            let _ = finished.try_send(apply_compact_mode(&window_to_update, placement));
        }),
        "无法切换小钟模式",
    )?;
    result
        .recv()
        .await
        .ok_or_else(|| "无法切换小钟模式。".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::accent_rgb;

    #[test]
    fn converts_the_taskbar_accent_to_opaque_rgb() {
        assert_eq!(accent_rgb(0xff9e_5a00), "#005a9e");
    }
}
