use std::{
    cell::RefCell,
    fs,
    io::ErrorKind,
    path::Path,
    ptr::null_mut,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tauri::{App, AppHandle, Emitter, Manager, State, WebviewWindow, Wry, async_runtime};
use tauri_plugin_global_shortcut::{GlobalShortcut, Shortcut, ShortcutEvent, ShortcutState};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_F1, VK_F11, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetForegroundWindow, HC_ACTION, HHOOK, IsIconic, IsWindowVisible,
            KBDLLHOOKSTRUCT, KillTimer, LLKHF_INJECTED, SetTimer, SetWindowsHookExW,
            UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
        },
    },
};

use crate::{auto_clicker, capture, image_tools::pins, mouse_macro, toolbox_error::CommandError};

const CHANGED: &str = "toolbox-shortcuts-changed";
const CAPTURED: &str = "toolbox-shortcut-captured";
const SETTINGS_FILE: &str = "toolbox-shortcuts.json";
const RECORD_TIMEOUT: Duration = Duration::from_secs(15);
const HOTKEY_SETTLE: Duration = Duration::from_millis(150);
const UNREGISTER_WARNING: &str =
    "未能释放不再生效的快捷键。旧键不会执行动作，请重启工具箱以释放它。";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ActionId {
    CaptureRegion,
    ToggleAutoClicker,
    PinClipboard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Chord {
    pub(crate) text: String,
    pub(crate) shortcut: Shortcut,
}

impl Chord {
    pub(crate) fn parse(input: &str) -> Result<Self, CommandError> {
        let invalid = || {
            CommandError::invalid(
                "请选择 F1–F11，或使用 Ctrl、Alt、Shift 与 A–Z、0–9、F1–F11 的组合。",
            )
        };
        if input.len() > 48 {
            return Err(invalid());
        }
        let mut parts = input.split('+').map(str::trim).peekable();
        let mut modifiers = [false; 3];
        let mut key = String::new();
        while let Some(part) = parts.next() {
            let part = part.to_ascii_uppercase();
            if parts.peek().is_none() {
                key = part;
                break;
            }
            let modifier = match part.as_str() {
                "CTRL" | "CONTROL" => 0,
                "ALT" => 1,
                "SHIFT" => 2,
                _ => return Err(invalid()),
            };
            if modifiers[modifier] {
                return Err(invalid());
            }
            modifiers[modifier] = true;
        }
        let function = matches!(
            key.as_bytes(),
            [b'F', b'1'..=b'9'] | [b'F', b'1', b'0'..=b'1']
        );
        let alphanumeric = matches!(key.as_bytes(), [b'A'..=b'Z'] | [b'0'..=b'9']);
        if modifiers == [false, true, false] && key == "F4" {
            return Err(CommandError::invalid(
                "Alt+F4 是 Windows 的关闭窗口快捷键，请换一组按键。",
            ));
        }
        if !(function || alphanumeric && modifiers.iter().any(|enabled| *enabled)) {
            return Err(invalid());
        }
        let mut text = String::new();
        for (enabled, name) in modifiers.into_iter().zip(["Ctrl+", "Alt+", "Shift+"]) {
            if enabled {
                text.push_str(name);
            }
        }
        text.push_str(&key);
        let shortcut = text.parse().map_err(|_| invalid())?;
        Ok(Self { text, shortcut })
    }
}

#[derive(Clone, Debug)]
struct Binding {
    id: ActionId,
    chord: Option<Chord>,
    registered: bool,
    warning: Option<String>,
}

impl Binding {
    fn empty(id: ActionId) -> Self {
        Self {
            id,
            chord: None,
            registered: false,
            warning: None,
        }
    }

    fn registered_shortcut(&self) -> Option<Shortcut> {
        self.chord
            .as_ref()
            .filter(|_| self.registered)
            .map(|chord| chord.shortcut)
    }

    fn snapshot(&self) -> BindingSnapshot {
        BindingSnapshot {
            action_id: self.id,
            chord: self.chord.as_ref().map(|chord| chord.text.clone()),
            registered: self.registered,
            warning: self.warning.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BindingSnapshot {
    action_id: ActionId,
    chord: Option<String>,
    registered: bool,
    warning: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Recording {
    capture_id: String,
    action_id: ActionId,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShortcutSnapshot {
    revision: u64,
    bindings: Vec<BindingSnapshot>,
    recording: Option<Recording>,
}

struct Registry {
    revision: u64,
    bindings: [Binding; 3],
    next_capture: u64,
    recording: Option<Recording>,
    pending_hotkey: Option<(Shortcut, Instant)>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            revision: 0,
            bindings: [
                Binding::empty(ActionId::CaptureRegion),
                Binding::empty(ActionId::ToggleAutoClicker),
                Binding::empty(ActionId::PinClipboard),
            ],
            next_capture: 0,
            recording: None,
            pending_hotkey: None,
        }
    }
}

impl Registry {
    fn index(id: ActionId) -> usize {
        match id {
            ActionId::CaptureRegion => 0,
            ActionId::ToggleAutoClicker => 1,
            ActionId::PinClipboard => 2,
        }
    }

    fn binding(&self, action: ActionId) -> &Binding {
        &self.bindings[Self::index(action)]
    }

    fn binding_mut(&mut self, action: ActionId) -> &mut Binding {
        &mut self.bindings[Self::index(action)]
    }

    fn conflicts(&self, action: ActionId, shortcut: Shortcut) -> bool {
        self.bindings.iter().any(|binding| {
            binding.id != action
                && binding
                    .chord
                    .as_ref()
                    .is_some_and(|existing| existing.shortcut == shortcut)
        })
    }

    fn snapshot(&self) -> ShortcutSnapshot {
        ShortcutSnapshot {
            revision: self.revision,
            bindings: self.bindings.iter().map(Binding::snapshot).collect(),
            recording: self.recording.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Shortcuts {
    registry: Mutex<Registry>,
    commits: Mutex<()>,
}

fn registry(shortcuts: &Shortcuts) -> Result<MutexGuard<'_, Registry>, CommandError> {
    shortcuts
        .registry
        .lock()
        .map_err(|_| CommandError::unavailable("全局快捷键设置暂不可用。"))
}

fn emit(app: &AppHandle, snapshot: ShortcutSnapshot) {
    let _ = app.emit_to("main", CHANGED, snapshot);
}

fn manager(app: &AppHandle) -> Result<State<'_, GlobalShortcut<Wry>>, CommandError> {
    app.try_state::<GlobalShortcut<Wry>>()
        .ok_or_else(|| CommandError::unavailable("无法连接 Windows 全局快捷键，请重启工具箱。"))
}

fn register(app: &AppHandle, shortcut: Shortcut) -> Result<(), CommandError> {
    manager(app)?.register(shortcut).map_err(|_| {
        CommandError::new(
            "SHORTCUT_REGISTER_FAILED",
            "Windows 拒绝注册这个快捷键。它可能被系统或其他应用使用，请换一组按键。",
            true,
        )
    })
}

fn conflict() -> CommandError {
    CommandError::new(
        "SHORTCUT_CONFLICT",
        "此快捷键已分配给工具箱中的另一项操作。",
        true,
    )
}

pub(crate) fn install(app: &App) {
    let _ = app.handle().plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(on_shortcut)
            .build(),
    );
}

pub(crate) fn initialize(
    app: &AppHandle,
    action: ActionId,
    chord: Option<Chord>,
    warning: Option<String>,
) -> (Option<Shortcut>, Option<String>) {
    let shortcuts = app.state::<Shortcuts>();
    let attempt = chord
        .as_ref()
        .map(|chord| {
            if registry(&shortcuts)?.conflicts(action, chord.shortcut) {
                return Err(conflict());
            }
            register(app, chord.shortcut)?;
            Ok(chord.shortcut)
        })
        .transpose();
    let (registered, warning) = match attempt {
        Ok(registered) => (registered, warning),
        Err(error) => (None, Some(error.message)),
    };
    if let Ok(mut bindings) = registry(&shortcuts) {
        let binding = bindings.binding_mut(action);
        binding.chord = chord;
        binding.registered = registered.is_some();
        binding.warning = warning.clone();
    }
    (registered, warning)
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ImageShortcutPreferences {
    capture_region: Option<String>,
    pin_clipboard: Option<String>,
}

fn image_shortcuts_path(app: &AppHandle) -> Result<std::path::PathBuf, CommandError> {
    app.path()
        .app_local_data_dir()
        .map(|directory| directory.join(SETTINGS_FILE))
        .map_err(|_| CommandError::unavailable("找不到图片快捷键设置目录。"))
}

pub(crate) fn load_image_bindings(app: &AppHandle) {
    let loaded = image_shortcuts_path(app).and_then(|path| {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(ImageShortcutPreferences::default());
            }
            Err(_) => return Err(CommandError::io("无法读取已保存的图片快捷键。")),
        };
        serde_json::from_slice(&bytes)
            .map_err(|_| CommandError::invalid("保存的图片快捷键无效，请重新设置。"))
    });
    match loaded {
        Ok(config) => {
            for (action, text) in [
                (ActionId::CaptureRegion, config.capture_region),
                (ActionId::PinClipboard, config.pin_clipboard),
            ] {
                match text.as_deref().map(Chord::parse).transpose() {
                    Ok(chord) => initialize(app, action, chord, None),
                    Err(error) => initialize(app, action, None, Some(error.message)),
                };
            }
        }
        Err(error) => {
            for action in [ActionId::CaptureRegion, ActionId::PinClipboard] {
                initialize(app, action, None, Some(error.message.clone()));
            }
        }
    }
}

pub(crate) fn persist_json(
    path: &Path,
    value: &impl Serialize,
    message: &'static str,
) -> Result<(), CommandError> {
    let error = || CommandError::io(message);
    let directory = path.parent().ok_or_else(error)?;
    fs::create_dir_all(directory).map_err(|_| error())?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let content = serde_json::to_vec(value).map_err(|_| error())?;
    let written = fs::write(&temporary, content).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written.map_err(|_| error())
}

pub(crate) fn with_commit<R>(
    app: &AppHandle,
    operation: impl FnOnce() -> Result<R, CommandError>,
) -> Result<R, CommandError> {
    let _work = crate::app_update::begin_work(app)?;
    let shortcuts = app.state::<Shortcuts>();
    let _commit = shortcuts
        .commits
        .lock()
        .map_err(|_| CommandError::unavailable("无法保存快捷键设置。"))?;
    operation()
}

fn set_warning(
    app: &AppHandle,
    shortcuts: &Shortcuts,
    action: ActionId,
    warning: String,
) -> Result<(), CommandError> {
    let mut bindings = registry(shortcuts)?;
    if bindings.binding(action).warning.as_deref() == Some(warning.as_str()) {
        return Ok(());
    }
    bindings.binding_mut(action).warning = Some(warning);
    bindings.revision += 1;
    let snapshot = bindings.snapshot();
    drop(bindings);
    emit(app, snapshot);
    Ok(())
}

fn change_binding(
    previous: Option<Shortcut>,
    next: Option<Shortcut>,
    register: impl FnOnce(Shortcut) -> Result<(), CommandError>,
    persist: impl FnOnce() -> Result<(), CommandError>,
    activate: impl FnOnce(),
    unregister: impl FnOnce(Shortcut) -> bool,
) -> Result<bool, (CommandError, bool)> {
    let candidate = next.filter(|_| next != previous);
    if let Some(candidate) = candidate {
        register(candidate).map_err(|error| (error, false))?;
    }
    if let Err(error) = persist() {
        let cleanup_failed = candidate.is_some_and(|candidate| !unregister(candidate));
        return Err((error, cleanup_failed));
    }
    activate();
    Ok(previous
        .filter(|_| next != previous)
        .is_some_and(|prior| !unregister(prior)))
}

pub(crate) fn configure_binding(
    app: &AppHandle,
    action: ActionId,
    chord: Option<Chord>,
    persist: impl FnOnce() -> Result<(), CommandError>,
) -> Result<Option<String>, CommandError> {
    let shortcuts = app.state::<Shortcuts>();
    let next = chord.as_ref().map(|chord| chord.shortcut);
    let previous = {
        let bindings = registry(&shortcuts)?;
        if next.is_some_and(|next| bindings.conflicts(action, next)) {
            return Err(conflict());
        }
        bindings.binding(action).registered_shortcut()
    };
    let mut activated = None;
    let result = change_binding(
        previous,
        next,
        |shortcut| register(app, shortcut),
        persist,
        || {
            let mut bindings = shortcuts
                .registry
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let binding = bindings.binding_mut(action);
            if binding.chord != chord
                || binding.registered != next.is_some()
                || previous.is_none() && binding.warning.is_some()
            {
                if previous.is_none() {
                    binding.warning = None;
                }
                binding.chord = chord;
                binding.registered = next.is_some();
                bindings.revision += 1;
                activated = Some(bindings.snapshot());
            }
        },
        |shortcut| manager(app).is_ok_and(|manager| manager.unregister(shortcut).is_ok()),
    );
    if let Some(snapshot) = activated {
        emit(app, snapshot);
    }
    match result {
        Err((mut error, cleanup_failed)) => {
            if cleanup_failed {
                set_warning(app, &shortcuts, action, UNREGISTER_WARNING.to_owned())?;
                error.message.push_str(UNREGISTER_WARNING);
            }
            Err(error)
        }
        Ok(cleanup_failed) => {
            if cleanup_failed {
                set_warning(app, &shortcuts, action, UNREGISTER_WARNING.to_owned())?;
            }
            Ok(registry(&shortcuts)?.binding(action).warning.clone())
        }
    }
}

pub(crate) fn while_not_recording<R>(
    app: &AppHandle,
    operation: impl FnOnce() -> Result<R, CommandError>,
) -> Result<R, CommandError> {
    let shortcuts = app.state::<Shortcuts>();
    let current = registry(&shortcuts)?;
    if current.recording.is_some() {
        return Err(CommandError::busy("请先结束快捷键录入，再开始鼠标操作。"));
    }
    let result = operation();
    drop(current);
    result
}

fn on_shortcut(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state != ShortcutState::Pressed {
        return;
    }
    let shortcuts = app.state::<Shortcuts>();
    let Ok(bindings) = registry(&shortcuts) else {
        return;
    };
    let binding = bindings
        .bindings
        .iter()
        .find(|binding| binding.registered_shortcut() == Some(*shortcut));
    if bindings.recording.is_some() {
        let chord = binding.and_then(|binding| binding.chord.clone());
        drop(bindings);
        offer_recorded_shortcut(|| chord);
        return;
    }
    if bindings
        .pending_hotkey
        .is_some_and(|(key, until)| key == *shortcut && Instant::now() < until)
    {
        return;
    }
    let action = binding.map(|binding| binding.id);
    let clicker = if action == Some(ActionId::ToggleAutoClicker) {
        auto_clicker::hotkey(app, *shortcut, event.state)
    } else {
        None
    };
    drop(bindings);
    if let Some(state) = clicker {
        auto_clicker::emit_state(app, &state);
    }
    match action {
        Some(ActionId::CaptureRegion) => capture::via_shortcut(app),
        Some(ActionId::PinClipboard) => pins::via_shortcut(app),
        _ => {}
    }
}

fn require_main(window: &WebviewWindow) -> Result<&AppHandle, CommandError> {
    if window.label() == "main" {
        Ok(window.app_handle())
    } else {
        Err(CommandError::denied("只有设置主窗口能管理全局快捷键。"))
    }
}

#[tauri::command]
pub(crate) fn shortcuts_get(window: WebviewWindow) -> Result<ShortcutSnapshot, CommandError> {
    let shortcuts = require_main(&window)?.state::<Shortcuts>();
    Ok(registry(&shortcuts)?.snapshot())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SetRequest {
    action_id: ActionId,
    chord: Option<String>,
    expected_revision: u64,
}

#[tauri::command]
pub(crate) async fn shortcut_set(
    window: WebviewWindow,
    request: SetRequest,
) -> Result<ShortcutSnapshot, CommandError> {
    let app = require_main(&window)?.clone();
    let next = request.chord.as_deref().map(Chord::parse).transpose()?;
    async_runtime::spawn_blocking(move || {
        with_commit(&app, || {
            let shortcuts = app.state::<Shortcuts>();
            if registry(&shortcuts)?.revision != request.expected_revision {
                return Err(CommandError::stale("快捷键已变化，请刷新后重试。"));
            }
            match request.action_id {
                ActionId::CaptureRegion | ActionId::PinClipboard => {
                    let settings = {
                        let bindings = registry(&shortcuts)?;
                        let chord_for = |action| {
                            if action == request.action_id {
                                next.as_ref()
                            } else {
                                bindings.binding(action).chord.as_ref()
                            }
                            .map(|chord| chord.text.clone())
                        };
                        ImageShortcutPreferences {
                            capture_region: chord_for(ActionId::CaptureRegion),
                            pin_clipboard: chord_for(ActionId::PinClipboard),
                        }
                    };
                    let path = image_shortcuts_path(&app)?;
                    configure_binding(&app, request.action_id, next, || {
                        persist_json(&path, &settings, "无法保存图片快捷键。")
                    })?;
                }
                ActionId::ToggleAutoClicker => {
                    let next = next.ok_or_else(|| {
                        CommandError::invalid("连点器必须保留一个全局启停快捷键。")
                    })?;
                    auto_clicker::configure_shortcut(&app, next)?;
                }
            }
            Ok(registry(&shortcuts)?.snapshot())
        })
    })
    .await
    .map_err(|_| CommandError::io("保存快捷键任务异常退出。"))?
}

#[derive(Default)]
struct RecordedShortcut {
    first: Option<Chord>,
    reported: bool,
}

impl RecordedShortcut {
    fn offer(&mut self, read: impl FnOnce() -> Option<Chord>) {
        if self.first.is_none() {
            self.first = read();
        }
    }

    fn take_unreported(&mut self) -> Option<&Chord> {
        let chord = self.first.as_ref()?;
        if self.reported {
            return None;
        }
        self.reported = true;
        Some(chord)
    }

    fn pending_hotkey(&self, ended_at: Instant) -> Option<(Shortcut, Instant)> {
        self.first
            .as_ref()
            .map(|chord| (chord.shortcut, ended_at + HOTKEY_SETTLE))
    }
}

struct Observer {
    app: AppHandle,
    target: HWND,
    recording: Recording,
    deadline: Instant,
    hook: HHOOK,
    timer: usize,
    candidate: RecordedShortcut,
}

impl Observer {
    fn is_active(&self) -> bool {
        Instant::now() < self.deadline && foreground(self.target)
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        if !self.hook.is_null() {
            unsafe { UnhookWindowsHookEx(self.hook) };
        }
        unsafe { KillTimer(null_mut(), self.timer) };
    }
}

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

fn foreground(handle: HWND) -> bool {
    unsafe {
        GetForegroundWindow() == handle && IsWindowVisible(handle) != 0 && IsIconic(handle) == 0
    }
}

fn key_pressed(key: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

fn observed_chord(key: u32) -> Option<Chord> {
    if key_pressed(VK_LWIN) || key_pressed(VK_RWIN) {
        return None;
    }
    let key = u16::try_from(key).ok()?;
    let key = if (VK_F1..=VK_F11).contains(&key) {
        format!("F{}", key - VK_F1 + 1)
    } else if matches!(key, 0x30..=0x39 | 0x41..=0x5A) {
        char::from_u32(u32::from(key))?.to_string()
    } else {
        return None;
    };
    let mut chord = String::new();
    for (modifier, name) in [
        (VK_CONTROL, "Ctrl+"),
        (VK_MENU, "Alt+"),
        (VK_SHIFT, "Shift+"),
    ] {
        if key_pressed(modifier) {
            chord.push_str(name);
        }
    }
    chord.push_str(&key);
    Chord::parse(&chord).ok()
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Captured {
    capture_id: String,
    chord: String,
}

fn offer_recorded_shortcut(read: impl FnOnce() -> Option<Chord>) {
    OBSERVER.with(|cell| {
        if let Ok(mut current) = cell.try_borrow_mut()
            && let Some(observer) = current.as_mut().filter(|observer| observer.is_active())
        {
            observer.candidate.offer(read);
        }
    });
}

unsafe extern "system" fn observe_keyboard(code: i32, message: WPARAM, info: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && matches!(message as u32, WM_KEYDOWN | WM_SYSKEYDOWN) && info != 0
    {
        let input = unsafe { &*(info as *const KBDLLHOOKSTRUCT) };
        if input.flags & LLKHF_INJECTED == 0 {
            offer_recorded_shortcut(|| observed_chord(input.vkCode));
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, message, info) }
}

fn end_observation(expected: Option<&str>) {
    let taken = OBSERVER.with(|cell| {
        let mut current = cell.borrow_mut();
        if let Some(expected) = expected
            && current
                .as_ref()
                .is_none_or(|observer| observer.recording.capture_id != expected)
        {
            return None;
        }
        current.take()
    });
    let Some(observer) = taken else {
        return;
    };
    let app = observer.app.clone();
    let pending_hotkey = observer.candidate.pending_hotkey(Instant::now());
    drop(observer);
    let shortcuts = app.state::<Shortcuts>();
    if let Ok(mut bindings) = registry(&shortcuts) {
        if pending_hotkey.is_some() {
            bindings.pending_hotkey = pending_hotkey;
        }
        bindings.recording = None;
        bindings.revision += 1;
        let snapshot = bindings.snapshot();
        drop(bindings);
        emit(&app, snapshot);
    }
}

unsafe extern "system" fn tick_observer(_window: HWND, _message: u32, timer: usize, _time: u32) {
    let current_timer = OBSERVER.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|observer| observer.timer == timer)
    });
    if !current_timer || cancel_inactive_observer() {
        return;
    }
    let event = OBSERVER.with(|cell| {
        let mut current = cell.borrow_mut();
        let observer = current.as_mut()?;
        let chord = observer.candidate.take_unreported()?;
        Some((
            observer.app.clone(),
            Captured {
                capture_id: observer.recording.capture_id.clone(),
                chord: chord.text.clone(),
            },
        ))
    });
    if let Some((app, captured)) = event {
        let _ = app.emit_to("main", CAPTURED, captured);
    }
}

pub(crate) fn cancel_inactive_observer() -> bool {
    let should_stop = OBSERVER.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|observer| !observer.is_active())
    });
    if should_stop {
        end_observation(None);
    }
    should_stop
}

pub(crate) fn stop_recording() {
    end_observation(None);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CaptureBeginRequest {
    action_id: ActionId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CaptureId {
    capture_id: String,
}

fn observe(window: &WebviewWindow, action_id: ActionId) -> Result<CaptureId, CommandError> {
    let target = window
        .hwnd()
        .map_err(|_| CommandError::unavailable("找不到快捷键录入窗口。"))?
        .0;
    if !foreground(target) {
        return Err(CommandError::denied("请先切回设置主窗口再录入快捷键。"));
    }
    let app = window.app_handle();
    let shortcuts = app.state::<Shortcuts>();
    let _commit = shortcuts
        .commits
        .try_lock()
        .map_err(|_| CommandError::busy("正在保存快捷键，请稍候。"))?;
    let mut bindings = registry(&shortcuts)?;
    if auto_clicker::is_running(app) {
        return Err(CommandError::busy("请先停止连点器，再录入快捷键。"));
    }
    if mouse_macro::is_active(app) {
        return Err(CommandError::busy("请先停止鼠标录制或播放，再录入快捷键。"));
    }
    if bindings.recording.is_some() {
        return Err(CommandError::busy("正在录入其他快捷键。"));
    }
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(observe_keyboard), module, 0) };
    let timer = unsafe { SetTimer(null_mut(), 0, 100, Some(tick_observer)) };
    if timer == 0 {
        if !hook.is_null() {
            unsafe { UnhookWindowsHookEx(hook) };
        }
        return Err(CommandError::unavailable("无法启动快捷键录入计时器。"));
    }
    bindings.next_capture += 1;
    let capture_id = format!("shortcut-{}", bindings.next_capture);
    let recording = Recording {
        capture_id: capture_id.clone(),
        action_id,
    };
    OBSERVER.with(|cell| {
        cell.replace(Some(Observer {
            app: app.clone(),
            target,
            recording: recording.clone(),
            deadline: Instant::now() + RECORD_TIMEOUT,
            hook,
            timer,
            candidate: RecordedShortcut::default(),
        }));
    });
    bindings.recording = Some(recording);
    bindings.revision += 1;
    let snapshot = bindings.snapshot();
    drop(bindings);
    emit(app, snapshot);
    Ok(CaptureId { capture_id })
}

#[tauri::command]
pub(crate) async fn shortcut_capture_begin(
    window: WebviewWindow,
    request: CaptureBeginRequest,
) -> Result<CaptureId, CommandError> {
    require_main(&window)?;
    capture::with_main(window.app_handle(), {
        let window = window.clone();
        move |_| observe(&window, request.action_id)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CaptureEndRequest {
    capture_id: String,
}

#[tauri::command]
pub(crate) async fn shortcut_capture_end(
    window: WebviewWindow,
    request: CaptureEndRequest,
) -> Result<(), CommandError> {
    let app = require_main(&window)?;
    capture::with_main(app, move |_| {
        end_observation(Some(&request.capture_id));
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn supports_bare_function_keys_and_rejects_ordinary_keys_without_modifiers() {
        assert_eq!(Chord::parse("f8").unwrap().text, "F8");
        assert_eq!(
            Chord::parse(" Shift + alt + CONTROL + z ").unwrap().text,
            "Ctrl+Alt+Shift+Z"
        );
        for value in [
            "a",
            "0",
            "F12",
            "Ctrl+Ctrl+F3",
            "Win+F8",
            "F01",
            "Ctrl+",
            "Alt+Ctrl+Delete",
            "Alt+F4",
        ] {
            assert!(Chord::parse(value).is_err(), "{value}");
        }
    }

    #[test]
    fn retains_the_first_valid_candidate_for_deferred_delivery_and_suppression() {
        let mut recorded = RecordedShortcut::default();
        recorded.offer(|| Chord::parse("Shift").ok());
        assert!(recorded.take_unreported().is_none());
        assert!(recorded.pending_hotkey(Instant::now()).is_none());

        let first = Chord::parse("F8").unwrap();
        let ended_at = Instant::now();
        recorded.offer(|| Some(first.clone()));
        let suppressed = Some((first.shortcut, ended_at + HOTKEY_SETTLE));
        assert_eq!(recorded.pending_hotkey(ended_at), suppressed);
        recorded.offer(|| Chord::parse("Ctrl+F8").ok());
        assert_eq!(recorded.take_unreported(), Some(&first));
        assert!(recorded.take_unreported().is_none());
        recorded.offer(|| Chord::parse("F9").ok());
        assert!(recorded.take_unreported().is_none());
        assert_eq!(recorded.pending_hotkey(ended_at), suppressed);
    }

    #[test]
    fn rejects_duplicates_across_actions_even_if_the_other_binding_failed_startup() {
        let mut state = Registry::default();
        let occupied = Chord::parse("Ctrl+Alt+F8").unwrap();
        state.binding_mut(ActionId::ToggleAutoClicker).chord = Some(occupied.clone());
        assert!(state.conflicts(ActionId::CaptureRegion, occupied.shortcut));
        assert!(state.conflicts(ActionId::PinClipboard, occupied.shortcut));
        assert!(!state.conflicts(ActionId::ToggleAutoClicker, occupied.shortcut));
    }

    #[test]
    fn reads_previous_image_shortcut_preferences() {
        let settings: ImageShortcutPreferences =
            serde_json::from_str(r#"{"captureRegion":"Ctrl+1"}"#).unwrap();
        assert_eq!(settings.capture_region.as_deref(), Some("Ctrl+1"));
        assert!(settings.pin_clipboard.is_none());
    }

    #[test]
    fn a_registration_failure_does_not_store_or_replace_the_old_key() {
        let old = Chord::parse("Ctrl+Alt+F8").unwrap().shortcut;
        let new = Chord::parse("F8").unwrap().shortcut;
        let result = change_binding(
            Some(old),
            Some(new),
            |_| Err(CommandError::unavailable("模拟系统注册失败")),
            || panic!("不得保存无法注册的设置"),
            || panic!("不得切换生效路由"),
            |_| panic!("不得注销旧键"),
        );
        assert!(matches!(result, Err((_, false))));
    }

    #[test]
    fn changes_routing_before_unregistering_and_rolls_back_failed_persistence() {
        let old = Chord::parse("Ctrl+Alt+F8").unwrap().shortcut;
        let new = Chord::parse("F8").unwrap().shortcut;
        let events = RefCell::new(Vec::new());
        for save_succeeds in [true, false] {
            events.borrow_mut().clear();
            let result = change_binding(
                Some(old),
                Some(new),
                |registered| {
                    assert_eq!(registered, new);
                    events.borrow_mut().push("register");
                    Ok(())
                },
                || {
                    events.borrow_mut().push("persist");
                    save_succeeds
                        .then_some(())
                        .ok_or_else(|| CommandError::io("模拟磁盘错误"))
                },
                || events.borrow_mut().push("activate"),
                |removed| {
                    assert_eq!(removed, if save_succeeds { old } else { new });
                    events.borrow_mut().push("unregister");
                    false
                },
            );
            if save_succeeds {
                assert_eq!(result, Ok(true));
                assert_eq!(
                    *events.borrow(),
                    ["register", "persist", "activate", "unregister"]
                );
            } else {
                assert!(matches!(result, Err((_, true))));
                assert_eq!(*events.borrow(), ["register", "persist", "unregister"]);
            }
        }
    }
}
