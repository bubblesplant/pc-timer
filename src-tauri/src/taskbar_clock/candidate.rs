use windows_sys::Win32::Foundation::RECT;

use super::{contains, intersects};

const BUTTON_CONTROL_TYPE: i32 = 50_000;
const TEXT_CONTROL_TYPE: i32 = 50_020;
const CUSTOM_CONTROL_TYPE: i32 = 50_025;
const GROUP_CONTROL_TYPE: i32 = 50_026;
const PANE_CONTROL_TYPE: i32 = 50_033;
const TIME_ID: &str = "TimeInnerTextBlock";
const DATE_ID: &str = "DateInnerTextBlock";

pub(super) struct Element {
    pub(super) parent: Option<usize>,
    pub(super) bounds: RECT,
    pub(super) process: u32,
    pub(super) offscreen: bool,
    pub(super) is_control_element: bool,
    pub(super) framework: String,
    pub(super) class: String,
    pub(super) id: String,
    pub(super) control_type: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SelectionError {
    Missing,
    Ambiguous,
    Unsafe,
}

#[derive(Clone, Copy)]
struct ClockOwner {
    index: usize,
    content: Option<usize>,
}

fn has_area(bounds: &RECT) -> bool {
    bounds.left < bounds.right && bounds.top < bounds.bottom
}

fn is_empty_layout(element: &Element, process: u32) -> bool {
    let bounds = &element.bounds;
    let empty = (bounds.left == bounds.right && bounds.top <= bounds.bottom)
        || (bounds.top == bounds.bottom && bounds.left <= bounds.right);
    empty
        && element.process == process
        && element.framework == "XAML"
        && !element.is_control_element
        && matches!(
            element.control_type,
            CUSTOM_CONTROL_TYPE | GROUP_CONTROL_TYPE | PANE_CONTROL_TYPE
        )
        && matches!(
            element.class.as_str(),
            "Border" | "ContentPresenter" | "Grid" | "ItemsPresenter" | "StackPanel" | "WrapGrid"
        )
}

fn ancestors(elements: &[Element], index: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(elements[index].parent, |parent| elements[*parent].parent)
}

fn is_tray_button(element: &Element) -> bool {
    element.framework == "XAML"
        && element.control_type == BUTTON_CONTROL_TYPE
        && element.class.starts_with("SystemTray.")
        && matches!(
            element.id.as_str(),
            "SystemTrayIcon" | "NotificationCenterButton"
        )
}

fn clock_owner(elements: &[Element], index: usize, process: u32) -> Option<ClockOwner> {
    let mut owner = None;
    let mut content = None;
    for parent in ancestors(elements, index) {
        let element = &elements[parent];
        if element.offscreen || element.process != process {
            return None;
        }
        if owner.is_none() {
            if is_tray_button(element) {
                owner = Some(parent);
            } else if content.is_none()
                && element.framework == "XAML"
                && matches!(
                    element.class.as_str(),
                    "SystemTray.DateTimeIcon" | "SystemTray.DateTimeIconContent"
                )
            {
                content = Some(parent);
            }
        }
    }
    owner.or(content).map(|index| ClockOwner { index, content })
}

fn is_clock_text(element: &Element, process: u32, id: &str) -> bool {
    !element.offscreen
        && element.process == process
        && element.framework == "XAML"
        && element.control_type == TEXT_CONTROL_TYPE
        && element.class == "TextBlock"
        && element.id == id
}

fn clock_text_bounds(time: RECT, date: Option<RECT>, owner: &RECT) -> Option<RECT> {
    if !has_area(&time) || !contains(owner, &time) {
        return None;
    }
    let Some(date) = date else {
        return Some(time);
    };
    let shares_row = time.top < date.bottom && date.top < time.bottom;
    let shares_column = time.left < date.right && date.left < time.right;
    if !has_area(&date)
        || !contains(owner, &date)
        || intersects(&time, &date)
        || (!shares_row && !shares_column)
    {
        return None;
    }
    Some(RECT {
        left: time.left.min(date.left),
        top: time.top.min(date.top),
        right: time.right.max(date.right),
        bottom: time.bottom.max(date.bottom),
    })
}

fn is_shell_layout_container(element: &Element, process: u32) -> bool {
    element.process == process
        && element.control_type == PANE_CONTROL_TYPE
        && matches!(
            (
                element.framework.as_str(),
                element.class.as_str(),
                element.id.as_str()
            ),
            ("Win32", "TrayNotifyWnd", _)
                | ("XAML", "Taskbar.TaskbarFrameAutomationPeer", "TaskbarFrame")
        )
}

fn is_legacy_task_list_wrapper(
    elements: &[Element],
    index: usize,
    process: u32,
    taskbar: &RECT,
    clock_text: &RECT,
) -> bool {
    let wrapper = &elements[index];
    let root = &elements[0];
    if wrapper.parent != Some(0)
        || wrapper.process != process
        || wrapper.framework != "Win32"
        || wrapper.class != "ReBarWindow32"
        || wrapper.control_type != PANE_CONTROL_TYPE
        || root.framework != "Win32"
        || root.offscreen
        || root.process != process
        || !matches!(
            root.class.as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
    {
        return false;
    }

    // ReBarWindow32 can span the tray. Its visible descendants establish the task list's footprint.
    let mut has_task_list = false;
    for (child_index, child) in elements.iter().enumerate().skip(index + 1) {
        if child.offscreen
            || !ancestors(elements, child_index).any(|parent| parent == index)
            || is_empty_layout(child, process)
        {
            continue;
        }
        if child.process != process
            || !has_area(&child.bounds)
            || !contains(taskbar, &child.bounds)
            || intersects(clock_text, &child.bounds)
        {
            return false;
        }
        has_task_list |= child.framework == "Win32"
            && child.class == "MSTaskSwWClass"
            && child.control_type == PANE_CONTROL_TYPE;
    }
    has_task_list
}

pub(super) fn select_clock(
    process: u32,
    taskbar: &RECT,
    elements: &[Element],
) -> Result<RECT, SelectionError> {
    if process == 0
        || !has_area(taskbar)
        || elements
            .iter()
            .enumerate()
            .any(|(index, element)| element.parent.is_some_and(|parent| parent >= index))
    {
        return Err(SelectionError::Unsafe);
    }

    let mut times = elements
        .iter()
        .enumerate()
        .filter(|(_, element)| is_clock_text(element, process, TIME_ID))
        .filter_map(|(index, _)| clock_owner(elements, index, process).map(|owner| (index, owner)));
    let (time, owner) = times.next().ok_or(SelectionError::Missing)?;
    if times.next().is_some() {
        return Err(SelectionError::Ambiguous);
    }

    let button = &elements[owner.index];
    if !has_area(&button.bounds) || !contains(taskbar, &button.bounds) {
        return Err(SelectionError::Unsafe);
    }
    let mut dates = elements.iter().enumerate().filter_map(|(index, element)| {
        if !is_clock_text(element, process, DATE_ID) {
            return None;
        }
        let date_owner = clock_owner(elements, index, process)?;
        (date_owner.index == owner.index).then_some((index, date_owner))
    });
    let date = dates.next();
    if dates.next().is_some() {
        return Err(SelectionError::Ambiguous);
    }
    let separate_content = date.is_some_and(|(_, date_owner)| date_owner.content != owner.content);
    let date = date.map(|(index, _)| index);
    let text = clock_text_bounds(
        elements[time].bounds,
        date.map(|index| elements[index].bounds),
        &button.bounds,
    )
    .ok_or(SelectionError::Unsafe)?;

    let mut exclusive_slot = !separate_content
        && is_tray_button(button)
        && button.id == "SystemTrayIcon"
        && matches!(
            button.class.as_str(),
            "SystemTray.OmniButton" | "SystemTray.OmniButtonLeft"
        );
    let mut label_paths = vec![false; elements.len()];
    for index in std::iter::once(time).chain(date) {
        label_paths[index] = true;
        for parent in ancestors(elements, index) {
            label_paths[parent] = true;
        }
    }

    for (index, element) in elements.iter().enumerate() {
        if element.offscreen {
            continue;
        }
        let inside_owner = ancestors(elements, index).any(|parent| parent == owner.index);
        if !inside_owner && is_shell_layout_container(element, process) {
            continue;
        }
        if label_paths[index] {
            if inside_owner && index != time && date != Some(index) {
                exclusive_slot &= element.framework == "XAML"
                    && element.control_type != BUTTON_CONTROL_TYPE
                    && matches!(
                        element.class.as_str(),
                        "" | "Grid"
                            | "StackPanel"
                            | "ContentPresenter"
                            | "ItemsPresenter"
                            | "NamedContainerAutomationPeer"
                            | "SystemTray.DateTimeIconContent"
                            | "SystemTray.IconView"
                    );
            }
            continue;
        }
        if !has_area(&element.bounds) {
            if (inside_owner || is_tray_button(element)) && !is_empty_layout(element, process) {
                return Err(SelectionError::Unsafe);
            }
            exclusive_slot &= !inside_owner;
            continue;
        }
        if intersects(&text, &element.bounds) {
            if is_legacy_task_list_wrapper(elements, index, process, taskbar, &text) {
                exclusive_slot = false;
                continue;
            }
            return Err(SelectionError::Unsafe);
        }
        exclusive_slot &= !inside_owner && !intersects(&button.bounds, &element.bounds);
    }

    Ok(if exclusive_slot { button.bounds } else { text })
}

#[cfg(test)]
mod tests {
    use tauri::{PhysicalPosition, PhysicalSize};
    use windows_sys::Win32::Graphics::Gdi::MONITORINFO;

    use super::*;
    use crate::taskbar_clock::verified_cover_bounds;

    const SHELL_PROCESS: u32 = 42;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn xaml(parent: usize, control_type: i32, class: &str, id: &str, bounds: RECT) -> Element {
        Element {
            parent: Some(parent),
            bounds,
            process: SHELL_PROCESS,
            offscreen: false,
            is_control_element: true,
            framework: "XAML".to_owned(),
            class: class.to_owned(),
            id: id.to_owned(),
            control_type,
        }
    }

    fn root(bounds: RECT) -> Element {
        Element {
            parent: None,
            framework: "Win32".to_owned(),
            ..xaml(0, PANE_CONTROL_TYPE, "Shell_TrayWnd", "", bounds)
        }
    }

    fn button(parent: usize, class: &str, bounds: RECT) -> Element {
        xaml(parent, BUTTON_CONTROL_TYPE, class, "SystemTrayIcon", bounds)
    }

    fn text(parent: usize, id: &str, bounds: RECT) -> Element {
        xaml(parent, TEXT_CONTROL_TYPE, "TextBlock", id, bounds)
    }

    fn select(elements: &[Element]) -> Result<(i32, i32, i32, i32), SelectionError> {
        select_clock(SHELL_PROCESS, &elements[0].bounds, elements)
            .map(|bounds| (bounds.left, bounds.top, bounds.right, bounds.bottom))
    }

    #[test]
    fn selects_only_the_clock_slot_between_touching_tray_buttons() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut items = [
            root(taskbar),
            Element {
                framework: "Win32".to_owned(),
                ..xaml(
                    0,
                    PANE_CONTROL_TYPE,
                    "Windows.UI.Composition.DesktopWindowContentBridge",
                    "",
                    taskbar,
                )
            },
            xaml(
                1,
                PANE_CONTROL_TYPE,
                "Windows.UI.Input.InputSite.WindowClass",
                "",
                taskbar,
            ),
            xaml(
                2,
                PANE_CONTROL_TYPE,
                "Taskbar.TaskbarFrameAutomationPeer",
                "TaskbarFrame",
                taskbar,
            ),
            xaml(
                3,
                50_026,
                "",
                "TaskbarFrameRepeater",
                rect(10, 720, 764, 768),
            ),
            button(2, "SystemTray.OmniButtonRight", rect(882, 720, 910, 768)),
            button(2, "SystemTray.OmniButtonLeft", rect(910, 720, 984, 768)),
            text(6, TIME_ID, rect(918, 727, 981, 743)),
            text(6, DATE_ID, rect(918, 743, 981, 759)),
            button(2, "SystemTray.OmniButtonRight", rect(984, 720, 1012, 768)),
            button(
                2,
                "SystemTray.ShowDesktopButton",
                rect(1012, 720, 1024, 768),
            ),
            Element {
                framework: "Win32".to_owned(),
                ..xaml(
                    0,
                    PANE_CONTROL_TYPE,
                    "TrayNotifyWnd",
                    "",
                    rect(822, 720, 1024, 768),
                )
            },
        ];
        assert_eq!(select(&items), Ok((910, 720, 984, 768)));
        items[4].bounds.right = 940;
        assert_eq!(select(&items), Err(SelectionError::Unsafe));
        items[4].bounds.right = 764;
        items[3].id.clear();
        assert_eq!(select(&items), Err(SelectionError::Unsafe));
    }

    #[test]
    fn selects_a_clock_only_button_on_a_secondary_display() {
        let taskbar = rect(-1920, -48, 0, 0);
        let bounds = rect(-86, -48, 0, 0);
        let items = [
            root(taskbar),
            button(0, "SystemTray.OmniButton", bounds),
            text(1, TIME_ID, rect(-76, -42, -10, -26)),
            text(1, DATE_ID, rect(-76, -26, -10, -10)),
        ];
        assert_eq!(select(&items), Ok((-86, -48, 0, 0)));
    }

    #[test]
    fn uses_visible_task_list_bounds_even_when_the_legacy_wrapper_spans_the_tray() {
        let taskbar = rect(0, 1152, 1920, 1200);
        let tasks = rect(16, 1153, 1840, 1199);
        let mut elements = [
            root(taskbar),
            xaml(
                0,
                PANE_CONTROL_TYPE,
                "Windows.UI.Input.InputSite.WindowClass",
                "",
                taskbar,
            ),
            button(
                1,
                "SystemTray.OmniButtonRight",
                rect(1802, 1152, 1826, 1200),
            ),
            button(1, "SystemTray.OmniButton", rect(1834, 1152, 1904, 1200)),
            text(3, TIME_ID, rect(1850, 1160, 1898, 1176)),
            text(3, DATE_ID, rect(1840, 1176, 1898, 1192)),
            Element {
                framework: "Win32".to_owned(),
                ..xaml(
                    0,
                    PANE_CONTROL_TYPE,
                    "ReBarWindow32",
                    "",
                    rect(1, 1152, 1920, 1200),
                )
            },
            Element {
                framework: "Win32".to_owned(),
                ..xaml(6, PANE_CONTROL_TYPE, "MSTaskSwWClass", "", tasks)
            },
            Element {
                framework: "Win32".to_owned(),
                ..xaml(7, PANE_CONTROL_TYPE, "MSTaskListWClass", "", tasks)
            },
            button(
                1,
                "SystemTray.ShowDesktopButton",
                rect(1908, 1152, 1920, 1200),
            ),
            xaml(6, PANE_CONTROL_TYPE, "Grid", "", rect(1, 1152, 16, 1200)),
        ];
        assert_eq!(select(&elements), Ok((1840, 1160, 1898, 1192)));

        elements[8].bounds.right = 1841;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[8].bounds = RECT::default();
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[8].bounds = tasks;
        elements[10].bounds = rect(1839, 1160, 1841, 1176);
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[10].bounds.right = elements[10].bounds.left;
        elements[10].is_control_element = false;
        assert_eq!(select(&elements), Ok((1840, 1160, 1898, 1192)));
        elements[7].class = "Pane".to_owned();
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
    }

    #[test]
    fn limits_the_cover_to_time_on_a_compact_tray_button() {
        let taskbar = rect(0, 1032, 1920, 1080);
        let mut elements = [
            root(taskbar),
            button(0, "SystemTray.AccentButton", rect(1854, 1048, 1890, 1080)),
            text(1, TIME_ID, rect(1857, 1056, 1887, 1072)),
            text(1, DATE_ID, RECT::default()),
        ];
        elements[3].offscreen = true;
        let clock = select_clock(SHELL_PROCESS, &taskbar, &elements).unwrap();
        let monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            rcMonitor: rect(0, 0, 1920, 1080),
            rcWork: rect(0, 0, 1920, 1032),
            dwFlags: 0,
        };
        let cover = verified_cover_bounds(&clock, &taskbar, &monitor, 96).unwrap();
        assert_eq!(cover.position, PhysicalPosition::new(1857, 1056));
        assert_eq!(cover.size, PhysicalSize::new(30, 16));
    }

    #[test]
    fn keeps_the_bell_uncovered_in_a_shared_button_with_horizontal_labels() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut elements = [
            root(taskbar),
            xaml(
                0,
                BUTTON_CONTROL_TYPE,
                "SystemTray.OmniButton",
                "NotificationCenterButton",
                rect(815, 720, 1012, 768),
            ),
            xaml(1, PANE_CONTROL_TYPE, "Grid", "", rect(815, 720, 1012, 768)),
            xaml(
                2,
                PANE_CONTROL_TYPE,
                "SystemTray.DateTimeIconContent",
                "",
                rect(882, 720, 1006, 768),
            ),
            text(3, DATE_ID, rect(882, 736, 950, 752)),
            text(3, TIME_ID, rect(955, 736, 1006, 752)),
            text(2, "InnerTextBlock", rect(847, 735, 865, 753)),
        ];
        assert_eq!(select(&elements), Ok((882, 736, 1006, 752)));

        elements[6].bounds = rect(950, 736, 955, 752);
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[6].bounds = RECT::default();
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[6].bounds = rect(847, 735, 865, 753);
        elements[4].parent = Some(2);
        assert_eq!(select(&elements), Ok((882, 736, 1006, 752)));
    }

    #[test]
    fn covers_the_labels_from_separate_clock_content_under_the_same_button() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut elements = [
            root(taskbar),
            button(0, "SystemTray.OmniButton", rect(815, 720, 1012, 768)),
            xaml(
                1,
                PANE_CONTROL_TYPE,
                "SystemTray.DateTimeIconContent",
                "",
                rect(882, 720, 950, 768),
            ),
            text(2, DATE_ID, rect(882, 736, 950, 752)),
            xaml(
                1,
                PANE_CONTROL_TYPE,
                "SystemTray.DateTimeIconContent",
                "",
                rect(955, 720, 1006, 768),
            ),
            text(4, TIME_ID, rect(955, 736, 1006, 752)),
            Element {
                offscreen: true,
                ..text(1, "InnerTextBlock", rect(847, 735, 865, 753))
            },
        ];
        assert_eq!(select(&elements), Ok((882, 736, 1006, 752)));

        elements[1].id = "NotificationCenterButton".to_owned();
        elements[6].offscreen = false;
        assert_eq!(select(&elements), Ok((882, 736, 1006, 752)));

        elements[6].bounds = rect(951, 736, 952, 752);
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[6].bounds = RECT::default();
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
    }

    #[test]
    fn exempts_only_verified_empty_layout_peers_and_checks_their_children() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut elements = [
            root(taskbar),
            button(0, "SystemTray.OmniButton", rect(910, 720, 984, 768)),
            text(1, TIME_ID, rect(918, 727, 981, 743)),
            Element {
                is_control_element: false,
                ..xaml(1, PANE_CONTROL_TYPE, "Grid", "", RECT::default())
            },
            Element {
                offscreen: true,
                ..text(3, "InnerTextBlock", RECT::default())
            },
        ];
        assert_eq!(select(&elements), Ok((918, 727, 981, 743)));

        elements[3].is_control_element = true;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[3].is_control_element = false;
        elements[3].control_type = BUTTON_CONTROL_TYPE;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[3].control_type = PANE_CONTROL_TYPE;
        elements[3].process += 1;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[3].process = SHELL_PROCESS;
        elements[3].class = "NamedContainerAutomationPeer".to_owned();
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[3].class = "Grid".to_owned();
        elements[3].bounds = rect(20, 20, 19, 20);
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[3].bounds = RECT::default();

        elements[4].offscreen = false;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[4].bounds = rect(945, 727, 970, 743);
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
    }

    #[test]
    fn selects_only_the_text_when_a_clock_content_container_is_the_known_owner() {
        let taskbar = rect(0, 720, 1024, 768);
        let elements = [
            root(taskbar),
            xaml(
                0,
                PANE_CONTROL_TYPE,
                "SystemTray.DateTimeIconContent",
                "",
                rect(910, 720, 984, 768),
            ),
            text(1, TIME_ID, rect(918, 743, 981, 759)),
            text(1, DATE_ID, rect(918, 727, 981, 743)),
            xaml(
                0,
                PANE_CONTROL_TYPE,
                "SystemTray.DateTimeIcon",
                "",
                rect(832, 720, 881, 768),
            ),
            text(4, DATE_ID, rect(832, 727, 881, 743)),
        ];
        assert_eq!(select(&elements), Ok((918, 727, 981, 759)));
    }

    #[test]
    fn rejects_lookalikes_that_lack_shell_tray_or_exact_label_identity() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut elements = [
            root(taskbar),
            button(0, "Button", rect(910, 720, 984, 768)),
            text(1, TIME_ID, rect(918, 727, 981, 743)),
        ];
        assert_eq!(select(&elements), Err(SelectionError::Missing));
        elements[1].class = "SystemTray.OmniButton".to_owned();
        elements[2].id = "timeinnertextblock".to_owned();
        assert_eq!(select(&elements), Err(SelectionError::Missing));
        elements[2].id = TIME_ID.to_owned();
        elements[2].offscreen = true;
        assert_eq!(select(&elements), Err(SelectionError::Missing));
        elements[2].offscreen = false;
        elements[2].control_type = BUTTON_CONTROL_TYPE;
        assert_eq!(select(&elements), Err(SelectionError::Missing));
        elements[2].control_type = TEXT_CONTROL_TYPE;
        elements[2].framework = "Win32".to_owned();
        assert_eq!(select(&elements), Err(SelectionError::Missing));
        elements[2].framework = "XAML".to_owned();
        elements[2].process += 1;
        assert_eq!(select(&elements), Err(SelectionError::Missing));
        elements[2].process = SHELL_PROCESS;
        elements[0].process += 1;
        assert_eq!(select(&elements), Err(SelectionError::Missing));
    }

    #[test]
    fn refuses_duplicate_clock_labels_even_at_the_same_coordinates() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut elements = [
            root(taskbar),
            button(0, "SystemTray.OmniButton", rect(910, 720, 984, 768)),
            text(1, TIME_ID, rect(918, 727, 981, 743)),
            text(1, TIME_ID, rect(918, 727, 981, 743)),
            text(1, DATE_ID, rect(918, 743, 981, 759)),
        ];
        assert_eq!(select(&elements), Err(SelectionError::Ambiguous));
        elements[3].id = DATE_ID.to_owned();
        assert_eq!(select(&elements), Err(SelectionError::Ambiguous));
    }

    #[test]
    fn refuses_two_distinct_clock_owners() {
        let taskbar = rect(0, 720, 1024, 768);
        let elements = [
            root(taskbar),
            button(0, "SystemTray.OmniButton", rect(910, 720, 984, 768)),
            text(1, TIME_ID, rect(918, 727, 981, 743)),
            button(0, "SystemTray.OmniButtonLeft", rect(800, 720, 884, 768)),
            text(3, TIME_ID, rect(810, 727, 880, 743)),
        ];
        assert_eq!(select(&elements), Err(SelectionError::Ambiguous));
    }

    #[test]
    fn refuses_invalid_parent_indices_or_text_geometry() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut elements = [
            root(taskbar),
            button(0, "SystemTray.OmniButton", rect(910, 720, 984, 768)),
            text(1, TIME_ID, rect(909, 727, 981, 743)),
            text(1, DATE_ID, rect(918, 742, 981, 759)),
        ];
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[2].bounds.left = 918;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[3].bounds.top = 743;
        elements[1].bounds.top = 719;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[1].bounds.top = 720;
        elements[2].parent = Some(2);
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
    }

    #[test]
    fn falls_back_to_text_when_only_the_outer_margin_overlaps_a_neighbor() {
        let taskbar = rect(0, 720, 1024, 768);
        let mut elements = [
            root(taskbar),
            button(0, "SystemTray.OmniButtonLeft", rect(910, 720, 984, 768)),
            text(1, TIME_ID, rect(918, 727, 981, 743)),
            text(1, DATE_ID, rect(918, 743, 981, 759)),
            button(0, "SystemTray.OmniButtonRight", rect(983, 720, 1012, 768)),
            xaml(0, PANE_CONTROL_TYPE, "", "", RECT::default()),
        ];
        assert_eq!(select(&elements), Ok((918, 727, 981, 759)));
        elements[4].bounds.left = 980;
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[4].bounds = RECT::default();
        assert_eq!(select(&elements), Err(SelectionError::Unsafe));
        elements[4].offscreen = true;
        assert_eq!(select(&elements), Ok((910, 720, 984, 768)));
    }
}
