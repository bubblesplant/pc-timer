use tauri::{PhysicalPosition, PhysicalRect, PhysicalSize, window::Monitor};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
            MONITORINFO, MonitorFromWindow,
        },
        UI::{
            HiDpi::GetDpiForWindow,
            Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage},
            WindowsAndMessaging::{
                EnumChildWindows, EnumWindows, GA_ROOT, GW_HWNDPREV, GetAncestor, GetClassNameW,
                GetForegroundWindow, GetShellWindow, GetWindow, GetWindowRect,
                GetWindowThreadProcessId, IsWindowVisible,
            },
        },
    },
    core::BOOL,
};

mod candidate;
mod uia;

const NO_TASKBAR: &str = "找不到可用的任务栏位置，已保留设置窗口。";

fn cover_search_error(error: uia::LocateError) -> &'static str {
    use candidate::SelectionError;
    use uia::LocateError;

    match error {
        LocateError::Unavailable => "无法连接 Windows 的时钟读取服务。〔C1〕",
        LocateError::TimedOut => "读取任务栏时钟超时，请重试。〔C2〕",
        LocateError::ReadFailed => "Windows 未能提供完整的任务栏布局。〔C3〕",
        LocateError::Selection(SelectionError::Missing) => {
            "没有识别到时钟位置。请确认 Windows 任务栏正在显示时间。〔C4〕"
        }
        LocateError::Selection(SelectionError::Ambiguous) => {
            "Windows 返回了多个可能的时钟位置，未覆盖。〔C5〕"
        }
        LocateError::Selection(SelectionError::Unsafe) => {
            "无法将原时钟与周围按钮安全分开，未覆盖。〔C6〕"
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ClockMode {
    Transparent,
    Cover,
}

#[derive(Clone, Copy)]
pub(crate) struct TaskbarClock {
    pub(crate) bounds: PhysicalRect<i32, u32>,
    taskbar: Taskbar,
    native: Option<NativeClock>,
}

impl TaskbarClock {
    pub(crate) fn is_current(&self) -> bool {
        if taskbar_auto_hides() || shell_process() != self.taskbar.process {
            return false;
        }
        let Some(current) = Taskbar::read(self.taskbar.handle as HWND, self.taskbar.process) else {
            return false;
        };
        self.taskbar.same_geometry(&current)
            && self.native.is_none_or(|clock| {
                let window = clock.handle as HWND;
                (unsafe { GetAncestor(window, GA_ROOT) == self.taskbar.handle as HWND })
                    && read_native_clock(window, current.process)
                        .is_some_and(|rect| same_rect(&clock.rect, &rect))
            })
    }

    pub(crate) fn is_below_overlay(&self, overlay: HWND) -> bool {
        let mut window = self.taskbar.handle as HWND;
        for _ in 0..1024 {
            window = unsafe { GetWindow(window, GW_HWNDPREV) };
            if window.is_null() {
                return false;
            }
            if window == overlay {
                return true;
            }
        }
        false
    }

    pub(crate) fn fullscreen_is_active(&self, overlay: HWND, display: Option<&Monitor>) -> bool {
        let foreground = unsafe { GetForegroundWindow() };
        if foreground == overlay
            || foreground == self.taskbar.handle as HWND
            || foreground == unsafe { GetShellWindow() }
            || has_class(foreground, "Progman")
            || has_class(foreground, "WorkerW")
        {
            return false;
        }
        let display_bounds = display.map_or(self.taskbar.monitor.rcMonitor, |display| {
            let origin = display.position();
            let size = display.size();
            RECT {
                left: origin.x,
                top: origin.y,
                right: origin.x + size.width as i32,
                bottom: origin.y + size.height as i32,
            }
        });
        window_rect(foreground).is_some_and(|bounds| contains(&bounds, &display_bounds))
    }
}

fn window_rect(window: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(window, &mut rect) } != 0).then_some(rect)
}

fn has_class(window: HWND, name: &str) -> bool {
    let mut class = [0; 32];
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    class[..length as usize]
        .iter()
        .copied()
        .eq(name.encode_utf16())
}

fn process_id(window: HWND) -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    process
}

fn shell_process() -> u32 {
    process_id(unsafe { GetShellWindow() })
}

fn taskbar_auto_hides() -> bool {
    let mut appbar = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    (unsafe { SHAppBarMessage(ABM_GETSTATE, &mut appbar) }) & ABS_AUTOHIDE as usize != 0
}

fn contains(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.right >= inner.right
        && outer.bottom >= inner.bottom
}

fn same_rect(first: &RECT, second: &RECT) -> bool {
    contains(first, second) && contains(second, first)
}

fn intersects(first: &RECT, second: &RECT) -> bool {
    first.left < second.right
        && second.left < first.right
        && first.top < second.bottom
        && second.top < first.bottom
}

fn physical_bounds(rect: &RECT) -> Option<PhysicalRect<i32, u32>> {
    let width = u32::try_from(rect.right.checked_sub(rect.left)?).ok()?;
    let height = u32::try_from(rect.bottom.checked_sub(rect.top)?).ok()?;
    (width > 0 && height > 0).then_some(PhysicalRect {
        position: PhysicalPosition::new(rect.left, rect.top),
        size: PhysicalSize::new(width, height),
    })
}

fn scaled_pixels(logical: u32, dpi: u32) -> i64 {
    ((u64::from(logical) * u64::from(dpi)).div_ceil(96)) as i64
}

fn floating_size(dpi: u32) -> PhysicalSize<u32> {
    PhysicalSize::new(
        scaled_pixels(112, dpi) as u32,
        scaled_pixels(40, dpi) as u32,
    )
}

fn fit_floating_bounds(
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    work_area: &PhysicalRect<i32, u32>,
) -> Option<PhysicalRect<i32, u32>> {
    let clamp = |value: i32, start: i32, space: u32, extent: u32| {
        let end = i64::from(start) + i64::from(space.checked_sub(extent)?);
        Some(i64::from(value).clamp(i64::from(start), end) as i32)
    };
    Some(PhysicalRect {
        position: PhysicalPosition::new(
            clamp(
                position.x,
                work_area.position.x,
                work_area.size.width,
                size.width,
            )?,
            clamp(
                position.y,
                work_area.position.y,
                work_area.size.height,
                size.height,
            )?,
        ),
        size,
    })
}

pub(crate) fn dragged_bounds(
    position: PhysicalPosition<i32>,
    display: &Monitor,
) -> Option<PhysicalRect<i32, u32>> {
    let dpi = (display.scale_factor() * 96.0).round() as u32;
    fit_floating_bounds(position, floating_size(dpi), display.work_area())
}

fn floating_bounds(
    clock: Option<&RECT>,
    taskbar: &RECT,
    monitor: &MONITORINFO,
    dpi: u32,
) -> Option<PhysicalRect<i32, u32>> {
    let work = &monitor.rcWork;
    let size = floating_size(dpi);
    let (width, height) = (i64::from(size.width), i64::from(size.height));
    let gap = scaled_pixels(2, dpi);
    let (left, top, right, bottom) = (
        i64::from(work.left),
        i64::from(work.top),
        i64::from(work.right),
        i64::from(work.bottom),
    );
    if right - left < width || bottom - top < height || !contains(&monitor.rcMonitor, work) {
        return None;
    }

    let centered_x = clock
        .map_or(right - gap - width, |rect| {
            (i64::from(rect.left) + i64::from(rect.right) - width).div_euclid(2)
        })
        .clamp(left, right - width);
    let centered_y = clock
        .map_or(bottom - gap - height, |rect| {
            (i64::from(rect.top) + i64::from(rect.bottom) - height).div_euclid(2)
        })
        .clamp(top, bottom - height);
    let shares_columns = taskbar.left < work.right && work.left < taskbar.right;
    let shares_rows = taskbar.top < work.bottom && work.top < taskbar.bottom;
    let (x, y) = if shares_columns && taskbar.top >= work.bottom {
        (centered_x, bottom - gap - height)
    } else if shares_columns && taskbar.bottom <= work.top {
        (centered_x, top + gap)
    } else if shares_rows && taskbar.left >= work.right {
        (right - gap - width, centered_y)
    } else if shares_rows && taskbar.right <= work.left {
        (left + gap, centered_y)
    } else {
        return None;
    };
    let target = RECT {
        left: i32::try_from(x).ok()?,
        top: i32::try_from(y).ok()?,
        right: i32::try_from(x + width).ok()?,
        bottom: i32::try_from(y + height).ok()?,
    };
    if !contains(work, &target) || intersects(taskbar, &target) {
        return None;
    }
    physical_bounds(&target)
}

fn clock_within_taskbar(
    clock: &RECT,
    taskbar: &RECT,
    monitor: &MONITORINFO,
) -> Option<PhysicalRect<i32, u32>> {
    let native = physical_bounds(clock)?;
    (contains(taskbar, clock)
        && contains(&monitor.rcMonitor, clock)
        && !intersects(&monitor.rcWork, clock))
    .then_some(native)
}

fn clock_can_fit(bounds: &PhysicalRect<i32, u32>, dpi: u32, width: u32, height: u32) -> bool {
    let dpi = dpi.max(96);
    i64::from(bounds.size.width) >= scaled_pixels(width, dpi)
        && i64::from(bounds.size.height) >= scaled_pixels(height, dpi)
}

fn target_bounds(
    clock: &RECT,
    taskbar: &RECT,
    monitor: &MONITORINFO,
    dpi: u32,
    mode: ClockMode,
) -> Option<PhysicalRect<i32, u32>> {
    let native = clock_within_taskbar(clock, taskbar, monitor)?;
    match mode {
        ClockMode::Transparent => floating_bounds(
            Some(clock),
            taskbar,
            monitor,
            if dpi == 0 { 96 } else { dpi },
        ),
        ClockMode::Cover => clock_can_fit(&native, dpi, 44, 20).then_some(native),
    }
}

fn verified_cover_bounds(
    clock: &RECT,
    taskbar: &RECT,
    monitor: &MONITORINFO,
    dpi: u32,
) -> Result<PhysicalRect<i32, u32>, &'static str> {
    let bounds = clock_within_taskbar(clock, taskbar, monitor)
        .ok_or("时钟的位置超出了可覆盖的任务栏区域。〔C7〕")?;
    clock_can_fit(&bounds, dpi, 28, 14)
        .then_some(bounds)
        .ok_or("原时钟区域太小，无法清晰显示小钟。〔C8〕")
}

#[derive(Clone, Copy)]
struct NativeClock {
    handle: isize,
    rect: RECT,
}

fn read_native_clock(window: HWND, process: u32) -> Option<RECT> {
    if !has_class(window, "TrayClockWClass")
        || process_id(window) != process
        || unsafe { IsWindowVisible(window) } == 0
    {
        return None;
    }
    window_rect(window)
}

#[derive(Clone, Copy)]
struct Taskbar {
    handle: isize,
    process: u32,
    display: isize,
    rect: RECT,
    monitor: MONITORINFO,
    dpi: u32,
}

impl Taskbar {
    fn read(window: HWND, process: u32) -> Option<Self> {
        if process_id(window) != process
            || unsafe { IsWindowVisible(window) } == 0
            || (!has_class(window, "Shell_TrayWnd") && !has_class(window, "Shell_SecondaryTrayWnd"))
        {
            return None;
        }
        let display = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
        if display.is_null() {
            return None;
        }
        let rect = window_rect(window)?;
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT::default(),
            rcWork: RECT::default(),
            dwFlags: 0,
        };
        if unsafe { GetMonitorInfoW(display, &mut monitor) } == 0 {
            return None;
        }
        let dpi = unsafe { GetDpiForWindow(window) };
        Some(Self {
            handle: window as isize,
            process,
            display: display as isize,
            rect,
            monitor,
            dpi: if dpi == 0 { 96 } else { dpi },
        })
    }

    fn same_geometry(&self, other: &Self) -> bool {
        self.display == other.display
            && self.dpi == other.dpi
            && same_rect(&self.rect, &other.rect)
            && same_rect(&self.monitor.rcMonitor, &other.monitor.rcMonitor)
            && same_rect(&self.monitor.rcWork, &other.monitor.rcWork)
    }

    fn target(&self, rect: &RECT, mode: ClockMode) -> Option<PhysicalRect<i32, u32>> {
        target_bounds(rect, &self.rect, &self.monitor, self.dpi, mode)
    }

    fn locate(self, mode: ClockMode) -> Result<TaskbarClock, &'static str> {
        let mut search = ClockSearch {
            taskbar: self,
            mode,
            found: None,
        };
        unsafe {
            EnumChildWindows(
                self.handle as HWND,
                Some(scan_clock),
                (&mut search as *mut ClockSearch) as LPARAM,
            )
        };
        if let Some(found) = search.found {
            return Ok(found);
        }
        let bounds = match mode {
            ClockMode::Cover => {
                let clock = uia::find_clock(self.handle, self.process, self.rect)
                    .map_err(cover_search_error)?;
                verified_cover_bounds(&clock, &self.rect, &self.monitor, self.dpi)?
            }
            ClockMode::Transparent => {
                floating_bounds(None, &self.rect, &self.monitor, self.dpi).ok_or(NO_TASKBAR)?
            }
        };
        Ok(TaskbarClock {
            bounds,
            taskbar: self,
            native: None,
        })
    }
}

struct ClockSearch {
    taskbar: Taskbar,
    mode: ClockMode,
    found: Option<TaskbarClock>,
}

unsafe extern "system" fn scan_clock(window: HWND, data: LPARAM) -> BOOL {
    let search = unsafe { &mut *(data as *mut ClockSearch) };
    let Some(rect) = read_native_clock(window, search.taskbar.process) else {
        return 1;
    };
    let Some(bounds) = search.taskbar.target(&rect, search.mode) else {
        return 1;
    };
    search.found = Some(TaskbarClock {
        bounds,
        taskbar: search.taskbar,
        native: Some(NativeClock {
            handle: window as isize,
            rect,
        }),
    });
    0
}

struct TaskbarSearch {
    process: u32,
    preferred_monitor: HMONITOR,
    preferred: Option<Taskbar>,
    primary: Option<Taskbar>,
}

unsafe extern "system" fn scan_taskbar(window: HWND, data: LPARAM) -> BOOL {
    let search = unsafe { &mut *(data as *mut TaskbarSearch) };
    if let Some(taskbar) = Taskbar::read(window, search.process) {
        if taskbar.display == search.preferred_monitor as isize {
            search.preferred = Some(taskbar);
        } else if has_class(window, "Shell_TrayWnd") {
            search.primary = Some(taskbar);
        }
    }
    1
}

pub(crate) fn locate(window: isize, mode: ClockMode) -> Result<TaskbarClock, &'static str> {
    if taskbar_auto_hides() {
        return Err("任务栏开启了自动隐藏。关闭自动隐藏后再使用贴靠小钟。");
    }

    let process = shell_process();
    if process == 0 {
        return Err(NO_TASKBAR);
    }
    let mut search = TaskbarSearch {
        process,
        preferred_monitor: unsafe { MonitorFromWindow(window as HWND, MONITOR_DEFAULTTONEAREST) },
        preferred: None,
        primary: None,
    };
    unsafe {
        EnumWindows(
            Some(scan_taskbar),
            (&mut search as *mut TaskbarSearch) as LPARAM,
        )
    };
    let mut first_error = None;
    for taskbar in [search.preferred, search.primary].into_iter().flatten() {
        match taskbar.locate(mode) {
            Ok(clock) => return Ok(clock),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    Err(first_error.unwrap_or(NO_TASKBAR))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn monitor(display: RECT, work_area: RECT) -> MONITORINFO {
        MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            rcMonitor: display,
            rcWork: work_area,
            dwFlags: 0,
        }
    }

    #[test]
    fn uses_only_the_native_clock_slot() {
        let screen = monitor(rect(0, 0, 1920, 1080), rect(0, 0, 1920, 1040));
        let taskbar = rect(0, 1040, 1920, 1080);
        let clock = rect(1803, 1040, 1867, 1080);
        let bounds = target_bounds(&clock, &taskbar, &screen, 96, ClockMode::Cover).unwrap();
        assert_eq!(bounds.position, PhysicalPosition::new(1803, 1040));
        assert_eq!(bounds.size, PhysicalSize::new(64, 40));
    }

    #[test]
    fn accepts_a_scaled_monitor_left_of_the_primary() {
        let screen = monitor(rect(-2560, -60, 0, 1380), rect(-2560, 0, 0, 1380));
        let taskbar = rect(-2560, -60, 0, 0);
        let clock = rect(-150, -60, -54, 0);
        let bounds = target_bounds(&clock, &taskbar, &screen, 144, ClockMode::Cover).unwrap();
        assert_eq!(bounds.position, PhysicalPosition::new(-150, -60));
        assert_eq!(bounds.size, PhysicalSize::new(96, 60));
    }

    #[test]
    fn rejects_clipped_slots_and_any_workspace_overlap() {
        let screen = monitor(rect(0, 0, 1920, 1080), rect(0, 0, 1920, 1040));
        let taskbar = rect(0, 1040, 1920, 1084);
        let clipped = rect(1800, 1045, 1864, 1084);
        let in_workspace = rect(1800, 1010, 1864, 1050);
        let tall_taskbar = rect(0, 1000, 1920, 1080);
        assert!(target_bounds(&clipped, &taskbar, &screen, 96, ClockMode::Cover).is_none());
        assert!(
            target_bounds(&in_workspace, &tall_taskbar, &screen, 96, ClockMode::Cover).is_none()
        );
    }

    #[test]
    fn rejects_slots_too_small_to_display_the_time() {
        let screen = monitor(rect(0, 0, 1920, 1080), rect(0, 0, 1920, 1040));
        let taskbar = rect(0, 1040, 1920, 1080);
        let narrow = rect(1800, 1040, 1832, 1080);
        let reversed = rect(1820, 1040, 1800, 1080);
        assert!(target_bounds(&narrow, &taskbar, &screen, 96, ClockMode::Cover).is_none());
        assert!(target_bounds(&reversed, &taskbar, &screen, 96, ClockMode::Cover).is_none());
    }

    #[test]
    fn fits_verified_compact_clock_text_without_widening_the_overlay() {
        let taskbar = rect(-1920, 1040, 0, 1080);
        let screen = monitor(rect(-1920, 0, 0, 1080), rect(-1920, 0, 0, 1040));
        let clock = rect(-43, 1049, -8, 1067);
        let bounds = verified_cover_bounds(&clock, &taskbar, &screen, 120).unwrap();
        assert_eq!(bounds.position, PhysicalPosition::new(-43, 1049));
        assert_eq!(bounds.size, PhysicalSize::new(35, 18));
        assert!(verified_cover_bounds(&rect(-42, 1049, -8, 1067), &taskbar, &screen, 120).is_err());
        assert!(verified_cover_bounds(&rect(-43, 1049, -8, 1066), &taskbar, &screen, 120).is_err());
        assert!(verified_cover_bounds(&rect(-43, 1039, -8, 1057), &taskbar, &screen, 120).is_err());
    }

    #[test]
    fn floats_above_the_bottom_taskbar() {
        let screen = monitor(rect(0, 0, 1920, 1080), rect(0, 0, 1920, 1040));
        let taskbar = rect(0, 1040, 1920, 1080);
        let clock = rect(1803, 1040, 1867, 1080);
        let bounds = target_bounds(&clock, &taskbar, &screen, 96, ClockMode::Transparent).unwrap();
        assert_eq!(bounds.position, PhysicalPosition::new(1779, 998));
        assert_eq!(bounds.size, PhysicalSize::new(112, 40));
    }

    #[test]
    fn floats_at_the_trailing_edge_without_a_recognized_clock() {
        let screen = monitor(rect(-1920, 0, 0, 1080), rect(-1920, 0, 0, 1032));
        let taskbar = rect(-1920, 1032, 0, 1080);
        let bounds = floating_bounds(None, &taskbar, &screen, 144).unwrap();
        assert_eq!(bounds.position, PhysicalPosition::new(-171, 969));
        assert_eq!(bounds.size, PhysicalSize::new(168, 60));
    }

    #[test]
    fn keeps_the_floating_clock_at_its_drop_position_within_the_work_area() {
        let work_area = PhysicalRect {
            position: PhysicalPosition::new(-1920, 40),
            size: PhysicalSize::new(1920, 1040),
        };
        let size = floating_size(144);
        let inside = PhysicalPosition::new(-1300, 320);
        let edge = PhysicalPosition::new(-25, 18);
        assert_eq!(
            fit_floating_bounds(inside, size, &work_area)
                .unwrap()
                .position,
            inside
        );
        assert_eq!(
            fit_floating_bounds(edge, size, &work_area)
                .unwrap()
                .position,
            PhysicalPosition::new(-168, 40)
        );
    }

    #[test]
    fn floats_below_a_scaled_top_taskbar_on_a_secondary_monitor() {
        let screen = monitor(rect(-2560, -80, 0, 1360), rect(-2560, -30, 0, 1360));
        let taskbar = rect(-2560, -80, 0, -30);
        let clock = rect(-190, -80, -70, -30);
        let bounds = target_bounds(&clock, &taskbar, &screen, 120, ClockMode::Transparent).unwrap();
        assert_eq!(bounds.position, PhysicalPosition::new(-200, -27));
        assert_eq!(bounds.size, PhysicalSize::new(140, 50));
    }

    #[test]
    fn floats_beside_vertical_taskbars_even_with_narrow_native_clocks() {
        let display = rect(0, 0, 1920, 1080);
        let left_screen = monitor(display, rect(40, 0, 1920, 1080));
        let left_bar = rect(0, 0, 40, 1080);
        let left_clock = rect(0, 1040, 40, 1080);
        let left = target_bounds(
            &left_clock,
            &left_bar,
            &left_screen,
            96,
            ClockMode::Transparent,
        )
        .unwrap();
        assert_eq!(left.position, PhysicalPosition::new(42, 1040));

        let right_screen = monitor(display, rect(0, 0, 1880, 1080));
        let right_bar = rect(1880, 0, 1920, 1080);
        let right_clock = rect(1880, 1040, 1920, 1080);
        let right = target_bounds(
            &right_clock,
            &right_bar,
            &right_screen,
            96,
            ClockMode::Transparent,
        )
        .unwrap();
        assert_eq!(right.position, PhysicalPosition::new(1766, 1040));
        assert_eq!(left.size, PhysicalSize::new(112, 40));
        assert_eq!(right.size, left.size);
    }

    #[test]
    fn clamps_the_center_to_the_usable_edge() {
        let screen = monitor(rect(0, 0, 1920, 1080), rect(0, 0, 1850, 1040));
        let taskbar = rect(0, 1040, 1920, 1080);
        let clock = rect(1803, 1040, 1867, 1080);
        let bounds = target_bounds(&clock, &taskbar, &screen, 96, ClockMode::Transparent).unwrap();
        assert_eq!(bounds.position, PhysicalPosition::new(1738, 998));
        assert_eq!(bounds.size, PhysicalSize::new(112, 40));
    }

    #[test]
    fn refuses_to_float_if_the_taskbar_overlaps_the_work_area() {
        let screen = monitor(rect(0, 0, 1920, 1080), rect(0, 0, 1920, 1040));
        let taskbar = rect(0, 1037, 1920, 1080);
        let clock = rect(1803, 1040, 1867, 1080);
        assert!(target_bounds(&clock, &taskbar, &screen, 96, ClockMode::Transparent).is_none());
    }

    #[test]
    fn refuses_to_float_if_the_work_area_cannot_fit_the_window_and_gap() {
        let taskbar = rect(0, 1040, 1920, 1080);
        let clock = rect(1803, 1040, 1867, 1080);
        for work in [rect(1809, 0, 1920, 1040), rect(0, 999, 1920, 1040)] {
            let screen = monitor(rect(0, 0, 1920, 1080), work);
            assert!(target_bounds(&clock, &taskbar, &screen, 96, ClockMode::Transparent).is_none());
        }
    }
}
