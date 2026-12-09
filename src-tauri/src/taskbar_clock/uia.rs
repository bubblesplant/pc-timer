use std::{
    sync::{
        OnceLock,
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{ERROR_TIMEOUT, HWND, RPC_E_TIMEOUT},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Accessibility::{
            AutomationElementMode_None, CUIAutomation8, IUIAutomation2, IUIAutomationCacheRequest,
            IUIAutomationElement, TreeScope_Subtree, UIA_AutomationIdPropertyId,
            UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
            UIA_E_TIMEOUT, UIA_FrameworkIdPropertyId, UIA_IsControlElementPropertyId,
            UIA_IsOffscreenPropertyId, UIA_ProcessIdPropertyId,
        },
    },
    core::{Error, HRESULT, Result as WindowsResult},
};
use windows_sys::Win32::Foundation::RECT;

use super::candidate::{Element, SelectionError, select_clock};

const QUERY_TIMEOUT: Duration = Duration::from_millis(1600);
const MAX_NODES: usize = 1024;
const MAX_DEPTH: usize = 24;
static WORKER: OnceLock<Option<SyncSender<ClockRequest>>> = OnceLock::new();

#[derive(Debug, Clone, Copy)]
pub(super) enum LocateError {
    Unavailable,
    TimedOut,
    ReadFailed,
    Selection(SelectionError),
}

struct ClockRequest {
    taskbar: isize,
    process: u32,
    taskbar_bounds: RECT,
    deadline: Instant,
    reply: SyncSender<Result<RECT, LocateError>>,
}

impl ClockRequest {
    fn check_deadline(&self) -> Result<(), LocateError> {
        if Instant::now() >= self.deadline {
            return Err(LocateError::TimedOut);
        }
        Ok(())
    }
}

struct ComApartment;

impl ComApartment {
    fn enter() -> WindowsResult<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Automation {
    client: IUIAutomation2,
    cache: IUIAutomationCacheRequest,
}

impl Automation {
    fn new() -> WindowsResult<Self> {
        let client: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
        unsafe {
            client.SetConnectionTimeout(600)?;
            client.SetTransactionTimeout(1200)?;
            let cache = client.CreateCacheRequest()?;
            cache.SetTreeFilter(&client.RawViewCondition()?)?;
            cache.SetTreeScope(TreeScope_Subtree)?;
            cache.SetAutomationElementMode(AutomationElementMode_None)?;
            for property in [
                UIA_AutomationIdPropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_ClassNamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_FrameworkIdPropertyId,
                UIA_IsControlElementPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_ProcessIdPropertyId,
            ] {
                cache.AddProperty(property)?;
            }
            Ok(Self { client, cache })
        }
    }

    fn search(&self, request: &ClockRequest) -> Result<RECT, LocateError> {
        request.check_deadline()?;
        if request.taskbar == 0 || request.process == 0 {
            return Err(LocateError::ReadFailed);
        }
        let root = unsafe {
            self.client
                .ElementFromHandleBuildCache(HWND(request.taskbar as _), &self.cache)
        }
        .map_err(read_error)?;
        let elements = cached_tree(root, request)?;
        select_clock(request.process, &request.taskbar_bounds, &elements)
            .map_err(LocateError::Selection)
    }
}

fn is_timeout(error: &Error) -> bool {
    let code = error.code();
    code.0 as u32 == UIA_E_TIMEOUT
        || code == RPC_E_TIMEOUT
        || code == HRESULT::from_win32(ERROR_TIMEOUT.0)
}

fn read_error(error: Error) -> LocateError {
    if is_timeout(&error) {
        LocateError::TimedOut
    } else {
        LocateError::ReadFailed
    }
}

fn cached_element(element: &IUIAutomationElement, parent: Option<usize>) -> WindowsResult<Element> {
    unsafe {
        let bounds = element.CachedBoundingRectangle()?;
        Ok(Element {
            parent,
            bounds: RECT {
                left: bounds.left,
                top: bounds.top,
                right: bounds.right,
                bottom: bounds.bottom,
            },
            process: u32::try_from(element.CachedProcessId()?).unwrap_or_default(),
            offscreen: element.CachedIsOffscreen()?.as_bool(),
            is_control_element: element
                .CachedIsControlElement()
                .map_or(true, |value| value.as_bool()),
            framework: element.CachedFrameworkId()?.to_string(),
            class: element.CachedClassName()?.to_string(),
            id: element.CachedAutomationId()?.to_string(),
            control_type: element.CachedControlType()?.0,
        })
    }
}

fn cached_tree(
    root: IUIAutomationElement,
    request: &ClockRequest,
) -> Result<Vec<Element>, LocateError> {
    let mut elements = Vec::new();
    let mut pending = vec![(root, None, 0usize)];
    while let Some((source, parent, depth)) = pending.pop() {
        request.check_deadline()?;
        let element = cached_element(&source, parent).map_err(read_error)?;
        if parent.is_none() && element.process != request.process {
            return Err(LocateError::ReadFailed);
        }
        let parent_index = elements.len();
        elements.push(element);
        let children = match unsafe { source.GetCachedChildren() } {
            Ok(children) => children,
            Err(error) if error.code().is_ok() => continue,
            Err(error) => return Err(read_error(error)),
        };
        let count = unsafe { children.Length() }.map_err(read_error)?;
        let remaining = MAX_NODES - elements.len() - pending.len();
        if count < 0 || count as usize > remaining || (count > 0 && depth == MAX_DEPTH) {
            return Err(LocateError::ReadFailed);
        }
        for index in (0..count).rev() {
            let child = unsafe { children.GetElement(index) }.map_err(read_error)?;
            pending.push((child, Some(parent_index), depth + 1));
        }
    }
    if elements.len() < 2 {
        return Err(LocateError::ReadFailed);
    }
    Ok(elements)
}

fn run_worker(requests: Receiver<ClockRequest>) {
    let Ok(_com) = ComApartment::enter() else {
        return;
    };
    let mut automation = None;
    while let Ok(request) = requests.recv() {
        if request.check_deadline().is_err() {
            continue;
        }
        let result = (|| {
            let client = match automation.as_ref() {
                Some(client) => client,
                None => automation.insert(Automation::new().map_err(|error| {
                    if is_timeout(&error) {
                        LocateError::TimedOut
                    } else {
                        LocateError::Unavailable
                    }
                })?),
            };
            client.search(&request)
        })();
        let _ = request.reply.try_send(request.check_deadline().and(result));
    }
}

fn start_worker() -> Option<SyncSender<ClockRequest>> {
    let (sender, receiver) = sync_channel(1);
    thread::Builder::new()
        .name("taskbar-clock-uia".into())
        .spawn(move || run_worker(receiver))
        .ok()?;
    Some(sender)
}

pub(super) fn find_clock(
    taskbar: isize,
    process: u32,
    taskbar_bounds: RECT,
) -> Result<RECT, LocateError> {
    let deadline = Instant::now() + QUERY_TIMEOUT;
    let worker = WORKER
        .get_or_init(start_worker)
        .as_ref()
        .ok_or(LocateError::Unavailable)?;
    let (reply, result) = sync_channel(1);
    worker
        .try_send(ClockRequest {
            taskbar,
            process,
            taskbar_bounds,
            deadline,
            reply,
        })
        .map_err(|_| LocateError::Unavailable)?;
    result
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|error| match error {
            RecvTimeoutError::Timeout => LocateError::TimedOut,
            RecvTimeoutError::Disconnected => LocateError::Unavailable,
        })?
}
