use std::{
    io,
    ptr::null_mut,
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
    time::Duration,
};

use tauri::{
    AppHandle, Emitter, LogicalUnit, Manager, PhysicalPosition, WebviewWindow,
    WindowSizeConstraints, async_runtime,
};
use tokio::sync::oneshot;
use windows_sys::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HWND},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::WindowsAndMessaging::{
            GetWindowPlacement, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible, SW_SHOWNA,
            SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
            SetWindowPlacement, SetWindowPos, ShowWindow, WINDOWPLACEMENT,
        },
    },
    core::{PCWSTR, w},
};

use crate::{
    taskbar_clock::{self, ClockMode, TaskbarClock},
    tray, window_drag,
};

const TRACK_INTERVAL: Duration = Duration::from_millis(350);
const APPEARANCE_EVENT: &str = "taskbar-appearance-changed";
const PERSONALIZE_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const ACCENT_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent");

#[derive(Default)]
pub(crate) struct CompactMode(Mutex<CompactState>);

#[derive(Default)]
struct CompactState {
    saved: Option<WindowSnapshot>,
    suspension: Option<CaptureSuspension>,
    tray_hidden: bool,
    floating_position: Option<PhysicalPosition<i32>>,
}

struct CaptureSuspension {
    session: u64,
    restore_visibility: bool,
}

struct WindowSnapshot {
    normal: NormalWindow,
    mode: ClockMode,
    clock: Option<TaskbarClock>,
    cover_issue: Option<String>,
    appearance: TaskbarAppearance,
    tracking: Arc<()>,
}

#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct TaskbarAppearance {
    dark: bool,
    accent: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompactModeChange {
    appearance: Option<TaskbarAppearance>,
    cover_issue: Option<String>,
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

pub(crate) fn hide_to_tray(window: &WebviewWindow) -> Result<(), String> {
    let handle = window_result(window.hwnd(), "无法找到主窗口")?.0;
    let state = window.state::<CompactMode>();
    let mut state = state
        .0
        .lock()
        .map_err(|_| "无法读取窗口状态。".to_owned())?;
    window_drag::cancel(handle);
    window_result(window.hide(), "无法收起设置窗口")?;
    hide_clock(handle)?;
    if unsafe { IsWindowVisible(handle) } != 0 {
        return Err("无法收起设置窗口。".to_owned());
    }
    state.tray_hidden = true;
    Ok(())
}

pub(crate) fn suspend_for_capture(window: &WebviewWindow, session: u64) -> Result<(), String> {
    let handle = window_result(window.hwnd(), "无法找到主窗口")?.0;
    let state = window.state::<CompactMode>();
    let mut state = state
        .0
        .lock()
        .map_err(|_| "无法读取窗口状态。".to_owned())?;
    if state.suspension.is_some() {
        return Err("窗口正在用于另一项截图。".to_owned());
    }
    window_drag::cancel(handle);
    let restore_visibility = unsafe { IsWindowVisible(handle) != 0 && IsIconic(handle) == 0 };
    if restore_visibility {
        hide_clock(handle)?;
        if unsafe { IsWindowVisible(handle) } != 0 {
            return Err("截图前未能隐藏时区窗口。".to_owned());
        }
    }
    state.suspension = Some(CaptureSuspension {
        session,
        restore_visibility,
    });
    Ok(())
}

pub(crate) fn resume_after_capture(app: &AppHandle, session: u64) -> Result<(), String> {
    let state = app.state::<CompactMode>();
    let mut state = state
        .0
        .lock()
        .map_err(|_| "无法读取窗口状态。".to_owned())?;
    if !state
        .suspension
        .as_ref()
        .is_some_and(|lease| lease.session == session)
    {
        return Ok(());
    }
    let Some(lease) = state.suspension.take() else {
        return Ok(());
    };
    if state.tray_hidden || !lease.restore_visibility {
        return Ok(());
    }
    let Some(window) = app.get_webview_window("main") else {
        return Ok(());
    };
    let handle = window_result(window.hwnd(), "无法找到主窗口")?.0;
    let floating_position = state.floating_position;
    if let Some(saved) = state.saved.as_mut() {
        if let Some(clock) = saved.clock.filter(TaskbarClock::is_current)
            && position_clock(&window, handle, &clock, saved.mode, floating_position).is_ok()
        {
            return Ok(());
        }
        saved.clock = None;
        return hide_clock(handle);
    }
    unsafe {
        SetWindowPos(
            handle,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        if IsWindowVisible(handle) == 0 {
            ShowWindow(handle, SW_SHOWNA);
        }
        if IsWindowVisible(handle) == 0 {
            return Err("截图后无法恢复主窗口。".to_owned());
        }
    }
    Ok(())
}

fn position_clock(
    window: &WebviewWindow,
    handle: HWND,
    clock: &TaskbarClock,
    mode: ClockMode,
    floating_position: Option<PhysicalPosition<i32>>,
) -> Result<(), String> {
    if !clock.is_current() {
        return Err("任务栏位置刚有变化，请重试。".to_owned());
    }
    let floating = floating_position
        .filter(|_| mode == ClockMode::Transparent)
        .and_then(|position| {
            let display = window
                .monitor_from_point(f64::from(position.x), f64::from(position.y))
                .ok()??;
            let bounds = taskbar_clock::dragged_bounds(position, &display)?;
            Some((bounds, display))
        });
    if clock.fullscreen_is_active(handle, floating.as_ref().map(|(_, display)| display)) {
        return hide_clock(handle);
    }

    let verify_cover = mode == ClockMode::Cover;
    let bounds = floating
        .as_ref()
        .map_or(clock.bounds, |(bounds, _)| *bounds);
    let fits = || {
        window.inner_size().ok() == Some(bounds.size)
            && window.outer_size().ok() == Some(bounds.size)
            && window.outer_position().ok() == Some(bounds.position)
    };
    if !fits() {
        if floating.is_none() {
            hide_clock(handle)?;
        }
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
    if unsafe { IsWindowVisible(handle) } != 0 && (!verify_cover || clock.is_below_overlay(handle))
    {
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
    if verify_cover && !clock.is_below_overlay(handle) {
        return Err("找到了原时钟，但任务栏仍挡住小钟的位置。〔C9〕".to_owned());
    }
    Ok(())
}

fn show_clock(
    window: &WebviewWindow,
    handle: HWND,
    clock: &TaskbarClock,
    mode: ClockMode,
    floating_position: Option<PhysicalPosition<i32>>,
) -> Result<(), String> {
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
    position_clock(window, handle, clock, mode, floating_position)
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

fn place_or_hide<Position, Failure>(
    position: Result<Position, Failure>,
    place: impl FnOnce(&Position) -> Result<(), Failure>,
    hide: impl FnOnce(),
) -> Result<Position, Failure> {
    let position = position.and_then(|position| place(&position).map(|()| position));
    if position.is_err() {
        hide();
    }
    position
}

fn refresh_taskbar_clock(
    window: &WebviewWindow,
    handle: HWND,
    tracking: &Weak<()>,
    clock: Result<TaskbarClock, &'static str>,
) {
    let state = window.state::<CompactMode>();
    let Ok(mut state) = state.0.try_lock() else {
        return;
    };
    if state.tray_hidden || state.suspension.is_some() || window_drag::is_dragging(handle) {
        return;
    }
    let floating_position = state.floating_position;
    let Some(previous) = state
        .saved
        .as_mut()
        .filter(|snapshot| tracking.ptr_eq(&Arc::downgrade(&snapshot.tracking)))
    else {
        return;
    };

    let cover = previous.mode == ClockMode::Cover;
    let position = place_or_hide(
        clock.map_err(str::to_owned),
        |clock| position_clock(window, handle, clock, previous.mode, floating_position),
        || {
            let _ = hide_clock(handle);
        },
    );
    previous.cover_issue = if cover {
        position.as_ref().err().cloned()
    } else {
        None
    };
    previous.clock = position.ok();
    if previous.clock.is_some() {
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
                let clock = taskbar_clock::locate(handle, mode);
                if owner.strong_count() == 0 {
                    break;
                }
                let window_to_update = window.clone();
                let tracking = owner.clone();
                let (finished, update) = mpsc::channel();
                let scheduled = window.run_on_main_thread(move || {
                    refresh_taskbar_clock(&window_to_update, handle as HWND, &tracking, clock);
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
) -> Result<CompactModeChange, String> {
    let handle = window_result(window.hwnd(), "无法找到主窗口")?.0;
    let state = window.state::<CompactMode>();
    let mut state = state
        .0
        .lock()
        .map_err(|_| "无法读取窗口状态。".to_owned())?;
    if state.suspension.is_some() {
        return Err("请先完成或取消当前截图。".to_owned());
    }
    if state.tray_hidden && placement.is_some() {
        return Err("窗口已收进通知区，请先打开设置。".to_owned());
    }
    let tray_hidden = state.tray_hidden;
    let floating_position = state.floating_position;
    let saved = &mut state.saved;
    if let Some((mode, clock)) = placement {
        if let Some(previous) = saved.as_mut() {
            if previous.mode != mode {
                window_drag::cancel(handle);
                let tracking = track_taskbar(window.clone(), handle as isize, mode)?;
                if let Err(error) = position_clock(window, handle, &clock, mode, floating_position)
                {
                    previous.clock = previous.clock.filter(|clock| {
                        position_clock(window, handle, clock, previous.mode, floating_position)
                            .is_ok()
                    });
                    if previous.clock.is_none() {
                        let _ = hide_clock(handle);
                    }
                    return Err(error);
                }
                previous.mode = mode;
                previous.clock = Some(clock);
                previous.cover_issue = None;
                previous.tracking = tracking;
            }
            return Ok(CompactModeChange {
                appearance: Some(previous.appearance.clone()),
                cover_issue: None,
            });
        }
        if !tray::is_registered(window.app_handle()) {
            return Err("Windows 通知区入口不可用，已保留设置窗口。请稍后再试。".to_owned());
        }
        let appearance = taskbar_appearance();
        let normal = snapshot(window, handle)?;
        let tracking = track_taskbar(window.clone(), handle as isize, mode)?;
        if let Err(error) = show_clock(window, handle, &clock, mode, floating_position) {
            show_normal(window, handle, &normal)
                .map_err(|restore_error| format!("{error}；{restore_error}"))?;
            return Err(error);
        }
        *saved = Some(WindowSnapshot {
            normal,
            mode,
            clock: Some(clock),
            cover_issue: None,
            appearance: appearance.clone(),
            tracking,
        });
        return Ok(CompactModeChange {
            appearance: Some(appearance),
            cover_issue: None,
        });
    }
    let mut cover_issue = None;
    if let Some(previous) = saved.as_mut() {
        window_drag::cancel(handle);
        if let Err(error) = show_normal(window, handle, &previous.normal) {
            if tray_hidden {
                let _ = hide_clock(handle);
            } else if let Some(clock) = previous.clock.filter(TaskbarClock::is_current) {
                show_clock(window, handle, &clock, previous.mode, floating_position)
                    .map_err(|restore_error| format!("{error}；{restore_error}"))?;
            } else {
                let _ = hide_clock(handle);
            }
            return Err(error);
        }
        cover_issue = previous.cover_issue.take();
        *saved = None;
    }
    if tray_hidden {
        window_result(window.show(), "无法显示设置窗口")?;
        if unsafe { IsWindowVisible(handle) } == 0 {
            unsafe { ShowWindow(handle, SW_SHOWNA) };
            if unsafe { IsWindowVisible(handle) } == 0 {
                return Err("无法显示设置窗口。".to_owned());
            }
        }
        state.tray_hidden = false;
    }
    drop(state);
    if window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
    }
    if !window.is_visible().unwrap_or(true) {
        let _ = window.show();
    }
    let _ = window.set_focus();
    Ok(CompactModeChange {
        appearance: None,
        cover_issue,
    })
}

fn begin_clock_drag(
    window: WebviewWindow,
    anchor: window_drag::PointerAnchor,
) -> Result<Option<oneshot::Receiver<Result<(), String>>>, String> {
    let handle = window_result(window.hwnd(), "无法找到主窗口")?.0;
    let tracking = {
        let state = window.state::<CompactMode>();
        let state = state
            .0
            .lock()
            .map_err(|_| "无法读取窗口状态。".to_owned())?;
        if state.tray_hidden
            || state.suspension.is_some()
            || unsafe { IsWindowVisible(handle) } == 0
        {
            return Ok(None);
        }
        let Some(clock) = state
            .saved
            .as_ref()
            .filter(|clock| clock.mode == ClockMode::Transparent)
        else {
            return Ok(None);
        };
        Arc::downgrade(&clock.tracking)
    };

    let (finished, result) = oneshot::channel();
    let drag_error = |error| format!("无法移动透明小钟。{error}");
    let started = window_drag::start(handle, Some(anchor), move |outcome| {
        let outcome = outcome.map_err(drag_error).and_then(|position| {
            let Some(position) = position else {
                return Ok(());
            };
            let Some(display) = window_result(window.current_monitor(), "无法读取小钟所在的屏幕")?
            else {
                return Ok(());
            };
            let Some(bounds) = taskbar_clock::dragged_bounds(position, &display) else {
                return Ok(());
            };
            let state = window.state::<CompactMode>();
            if let Ok(mut state) = state.0.try_lock()
                && state
                    .saved
                    .as_ref()
                    .is_some_and(|clock| tracking.ptr_eq(&Arc::downgrade(&clock.tracking)))
            {
                if position != bounds.position || window.outer_size().ok() != Some(bounds.size) {
                    window_drag::set_window_position(handle, bounds.position, Some(bounds.size))
                        .map_err(drag_error)?;
                }
                state.floating_position = Some(bounds.position);
            }
            Ok(())
        });
        let _ = finished.send(outcome);
    })
    .map_err(drag_error)?;
    Ok(started.then_some(result))
}

#[tauri::command]
pub(crate) async fn start_clock_drag(
    window: WebviewWindow,
    offset: PhysicalPosition<i32>,
    movement: PhysicalPosition<i32>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("只有主窗口可以移动透明小钟。".to_owned());
    }
    let (started, result) = oneshot::channel();
    let clock = window.clone();
    window_result(
        window.run_on_main_thread(move || {
            let _ = started.send(begin_clock_drag(
                clock,
                window_drag::PointerAnchor { offset, movement },
            ));
        }),
        "无法开始拖动透明小钟",
    )?;
    if let Some(finished) = result
        .await
        .map_err(|_| "无法开始拖动透明小钟。".to_owned())??
    {
        finished
            .await
            .map_err(|_| "透明小钟已关闭。".to_owned())??;
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_compact_mode(
    window: WebviewWindow,
    mode: Option<ClockMode>,
) -> Result<CompactModeChange, String> {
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
    use std::cell::Cell;

    use super::{accent_rgb, place_or_hide};

    #[test]
    fn converts_the_taskbar_accent_to_opaque_rgb() {
        assert_eq!(accent_rgb(0xff9e_5a00), "#005a9e");
    }

    #[test]
    fn hides_until_a_fresh_position_can_be_used() {
        let visible_at = Cell::new(None);
        let refresh = |position| {
            place_or_hide(
                position,
                |position| {
                    visible_at.set(Some(*position));
                    Ok(())
                },
                || visible_at.set(None),
            )
        };

        assert_eq!(refresh(Ok(100)), Ok(100));
        for _tick in 0..10 {
            assert_eq!(refresh(Err("〔C4〕")), Err("〔C4〕"));
            assert_eq!(visible_at.get(), None);
        }
        assert_eq!(refresh(Ok(200)), Ok(200));
        assert_eq!(visible_at.get(), Some(200));
    }

    #[test]
    fn hides_when_windows_rejects_the_position() {
        let hidden = Cell::new(false);
        assert_eq!(
            place_or_hide(Ok(100), |_| Err("〔C9〕"), || hidden.set(true)),
            Err("〔C9〕")
        );
        assert!(hidden.get());
    }
}
