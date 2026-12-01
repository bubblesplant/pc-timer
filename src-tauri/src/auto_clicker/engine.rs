use std::{
    sync::{Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use tauri_plugin_global_shortcut::{Shortcut, ShortcutState};

use crate::toolbox_error::CommandError;

use super::{AutoClickerSettings, AutoClickerState, MouseButton};

const START_DELAY: Duration = Duration::from_secs(1);
const CLOSING: &str = "应用正在退出，连点器已停止。";
const SAVING: &str = "正在保存连点器设置，请稍后再试。";

pub(super) struct Engine {
    inner: Mutex<RuntimeState>,
    wake: Condvar,
}

struct RuntimeState {
    snapshot: AutoClickerState,
    shortcut: Option<Shortcut>,
    next_click: Option<Instant>,
    worker_failed: bool,
    configuring: bool,
    closing: bool,
}

impl RuntimeState {
    fn update(&mut self, mutate: impl FnOnce(&mut AutoClickerState)) -> bool {
        let previous = self.snapshot.clone();
        mutate(&mut self.snapshot);
        if self.snapshot == previous {
            return false;
        }
        self.snapshot.revision += 1;
        true
    }
}

impl Engine {
    pub(super) fn new(
        settings: AutoClickerSettings,
        shortcut: Option<Shortcut>,
        error: Option<String>,
    ) -> Self {
        Self {
            inner: Mutex::new(RuntimeState {
                snapshot: AutoClickerState {
                    revision: 0,
                    settings,
                    running: false,
                    shortcut_registered: shortcut.is_some(),
                    error,
                },
                shortcut,
                next_click: None,
                worker_failed: false,
                configuring: false,
                closing: false,
            }),
            wake: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, RuntimeState> {
        self.inner.lock().expect("无法锁定连点器状态")
    }

    pub(super) fn snapshot(&self) -> AutoClickerState {
        self.state().snapshot.clone()
    }

    pub(super) fn worker_failed(&self, error: String) {
        let mut inner = self.state();
        inner.worker_failed = true;
        inner.update(|snapshot| snapshot.error = Some(error));
    }

    pub(super) fn configure(
        &self,
        settings: AutoClickerSettings,
        shortcut: Shortcut,
        apply: impl FnOnce(
            Option<Shortcut>,
            &AutoClickerSettings,
        ) -> Result<Option<String>, CommandError>,
    ) -> Result<(AutoClickerState, bool), CommandError> {
        let previous = {
            let mut inner = self.state();
            if inner.closing {
                return Err(CommandError::unavailable(CLOSING));
            }
            if inner.snapshot.running {
                return Err(CommandError::busy("请先停止连点器，再修改设置。"));
            }
            if inner.configuring {
                return Err(CommandError::busy(SAVING));
            }
            inner.configuring = true;
            inner.shortcut
        };

        let result = apply(previous, &settings);
        let mut inner = self.state();
        inner.configuring = false;
        let warning = result?;
        if inner.closing {
            return Err(CommandError::unavailable(CLOSING));
        }
        let preserve_error = inner.worker_failed;
        inner.shortcut = Some(shortcut);
        let changed = inner.update(|snapshot| {
            snapshot.settings = settings;
            snapshot.shortcut_registered = true;
            if !preserve_error {
                snapshot.error = warning;
            }
        });
        Ok((inner.snapshot.clone(), changed))
    }

    fn change_running(&self, inner: &mut RuntimeState, running: bool) -> Result<bool, String> {
        if inner.snapshot.running == running {
            return Ok(false);
        }
        if running {
            if inner.closing {
                return Err(CLOSING.to_owned());
            }
            if inner.configuring {
                return Err(SAVING.to_owned());
            }
            if inner.worker_failed {
                return Err("连点器线程未启动，请重启应用后再试。".to_owned());
            }
            if inner.shortcut.is_none() {
                return Err("全局快捷键尚未注册。请更换快捷键并保存后再开始。".to_owned());
            }
            let interval = Duration::from_millis(inner.snapshot.settings.interval_ms);
            inner.next_click = Some(Instant::now() + START_DELAY.max(interval));
        } else {
            inner.next_click = None;
        }
        let changed = inner.update(|snapshot| {
            snapshot.running = running;
            if running {
                snapshot.error = None;
            }
        });
        self.wake.notify_one();
        Ok(changed)
    }

    pub(super) fn set_running(&self, running: bool) -> Result<(AutoClickerState, bool), String> {
        let mut inner = self.state();
        let changed = self.change_running(&mut inner, running)?;
        Ok((inner.snapshot.clone(), changed))
    }

    pub(super) fn hotkey(
        &self,
        shortcut: Shortcut,
        state: ShortcutState,
    ) -> Option<AutoClickerState> {
        if state != ShortcutState::Pressed {
            return None;
        }
        let mut inner = self.state();
        if inner.shortcut != Some(shortcut) {
            return None;
        }
        let running = !inner.snapshot.running;
        self.change_running(&mut inner, running)
            .ok()
            .filter(|changed| *changed)
            .map(|_| inner.snapshot.clone())
    }

    pub(super) fn shutdown(&self) {
        let mut inner = self.state();
        inner.closing = true;
        inner.next_click = None;
        inner.update(|snapshot| snapshot.running = false);
        self.wake.notify_one();
    }

    pub(super) fn run(
        &self,
        click: impl Fn(MouseButton) -> Result<(), String>,
        emit: impl Fn(AutoClickerState),
    ) {
        let mut inner = self.state();
        while !inner.closing {
            let Some(next_click) = inner.next_click else {
                inner = self.wake.wait(inner).expect("无法等待连点器启动");
                continue;
            };
            let remaining = next_click.saturating_duration_since(Instant::now());
            if !remaining.is_zero() {
                inner = self
                    .wake
                    .wait_timeout(inner, remaining)
                    .expect("无法等待下一次点击")
                    .0;
                continue;
            }
            match click(inner.snapshot.settings.button) {
                Ok(()) => {
                    let interval = Duration::from_millis(inner.snapshot.settings.interval_ms);
                    inner.next_click = Some(Instant::now() + interval);
                }
                Err(error) => {
                    inner.next_click = None;
                    inner.update(|snapshot| {
                        snapshot.running = false;
                        snapshot.error = Some(error);
                    });
                    let snapshot = inner.snapshot.clone();
                    drop(inner);
                    emit(snapshot);
                    inner = self.state();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, mpsc},
        thread,
    };

    use super::*;

    fn bound_engine(settings: AutoClickerSettings) -> (Engine, Shortcut) {
        let shortcut = settings.validate().unwrap().shortcut;
        (Engine::new(settings, Some(shortcut), None), shortcut)
    }

    #[test]
    fn refuses_to_start_without_a_registered_shortcut_or_when_closing() {
        let missing = Engine::new(AutoClickerSettings::default(), None, None);
        assert!(missing.set_running(true).is_err());
        assert!(!missing.snapshot().running);

        let (closing, shortcut) = bound_engine(AutoClickerSettings::default());
        closing.shutdown();
        assert!(closing.set_running(true).is_err());
        assert!(closing.hotkey(shortcut, ShortcutState::Pressed).is_none());
    }

    #[test]
    fn only_current_shortcut_presses_toggle_and_first_click_waits() {
        let (engine, shortcut) = bound_engine(AutoClickerSettings::default());
        let unrelated: Shortcut = "Ctrl+Alt+F9".parse().unwrap();
        assert!(engine.hotkey(unrelated, ShortcutState::Pressed).is_none());
        assert!(engine.hotkey(shortcut, ShortcutState::Released).is_none());
        let requested_at = Instant::now();
        let started = engine.hotkey(shortcut, ShortcutState::Pressed).unwrap();
        assert!(started.running);
        assert!(engine.state().next_click.unwrap() >= requested_at + Duration::from_secs(1));
        assert!(engine.hotkey(shortcut, ShortcutState::Released).is_none());
        let stopped = engine.hotkey(shortcut, ShortcutState::Pressed).unwrap();
        assert!(!stopped.running);
        assert!(stopped.revision > started.revision);
        assert!(engine.state().next_click.is_none());
    }

    #[test]
    fn blocks_configuration_while_clicking_and_start_while_saving() {
        let (engine, shortcut) = bound_engine(AutoClickerSettings::default());
        let next = AutoClickerSettings {
            interval_ms: 1000,
            ..Default::default()
        };
        engine.set_running(true).unwrap();
        let error = engine.configure(next.clone(), shortcut, |_, _| panic!("运行时不应保存"));
        assert!(error.is_err());
        let (stopped, _) = engine.set_running(false).unwrap();
        let (saved, changed) = engine
            .configure(next.clone(), shortcut, |previous, _| {
                assert!(engine.inner.try_lock().is_ok());
                assert_eq!(previous, Some(shortcut));
                assert!(engine.set_running(true).is_err());
                assert!(engine.hotkey(shortcut, ShortcutState::Pressed).is_none());
                Ok(None)
            })
            .unwrap();
        assert!(changed);
        assert_eq!(saved.settings, next);
        assert!(saved.revision > stopped.revision);
        let (_, changed) = engine.set_running(false).unwrap();
        assert!(!changed);
    }

    #[test]
    fn stop_cancels_the_pending_click_and_shutdown_wakes_the_worker() {
        let (engine, _) = bound_engine(AutoClickerSettings {
            interval_ms: 60_000,
            ..Default::default()
        });
        let engine = Arc::new(engine);
        engine.set_running(true).unwrap();
        let (worker_ready, entered) = mpsc::channel();
        let (sent_click, clicks) = mpsc::channel();
        let (exited, finished) = mpsc::channel();
        let worker = engine.clone();
        let task = thread::spawn(move || {
            worker_ready.send(()).unwrap();
            worker.run(
                |button| {
                    sent_click.send(button).unwrap();
                    Ok(())
                },
                |_| {},
            );
            exited.send(()).unwrap();
        });
        let ready = entered.recv_timeout(Duration::from_secs(2));
        let (stopped, changed) = engine.set_running(false).unwrap();
        let next_click = engine.state().next_click;
        engine.shutdown();
        let finished = finished.recv_timeout(Duration::from_secs(2));
        assert!(ready.is_ok());
        assert!(finished.is_ok());
        task.join().unwrap();
        assert!(changed);
        assert!(!stopped.running);
        assert!(next_click.is_none());
        assert_eq!(clicks.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn injection_failure_stops_and_notifies_with_a_new_revision() {
        let (engine, _) = bound_engine(AutoClickerSettings {
            button: MouseButton::Middle,
            ..Default::default()
        });
        let engine = Arc::new(engine);
        let (started, _) = engine.set_running(true).unwrap();
        engine.state().next_click = Some(Instant::now());
        let (sent_state, states) = mpsc::channel();
        let worker = engine.clone();
        let task = thread::spawn(move || {
            worker.run(
                |button| {
                    assert_eq!(button, MouseButton::Middle);
                    Err("模拟注入失败".to_owned())
                },
                |state| sent_state.send(state).unwrap(),
            );
        });
        let failed = states.recv_timeout(Duration::from_secs(2));
        engine.shutdown();
        task.join().unwrap();
        let failed = failed.unwrap();
        assert!(failed.revision > started.revision);
        assert!(!failed.running);
        assert_eq!(failed.error.as_deref(), Some("模拟注入失败"));
        assert!(engine.state().next_click.is_none());
        assert_eq!(states.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
