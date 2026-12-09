use std::time::{Duration, Instant};

use crate::toolbox_error::CommandError;

pub(super) const MAX_DURATION: Duration = Duration::from_secs(120);
const MAX_EVENTS: usize = 20_000;
const MOVE_INTERVAL: Duration = Duration::from_millis(8);
const BETWEEN_REPEATS: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

impl Button {
    const ALL: [Self; 5] = [
        Self::Left,
        Self::Middle,
        Self::Right,
        Self::Back,
        Self::Forward,
    ];
}

#[derive(Default)]
struct PressedButtons([bool; Button::ALL.len()]);

impl PressedButtons {
    fn set(&mut self, button: Button, pressed: bool) {
        self.0[button as usize] = pressed;
    }

    fn contains(&self, button: Button) -> bool {
        self.0[button as usize]
    }

    fn held(&self) -> impl Iterator<Item = Button> + use<> {
        let pressed = self.0;
        Button::ALL
            .into_iter()
            .filter(move |button| pressed[*button as usize])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MouseAction {
    Move,
    Button { button: Button, pressed: bool },
    Scroll { horizontal: bool, delta: i16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MouseEvent {
    pub(super) point: [i32; 2],
    pub(super) action: MouseAction,
}

struct TimedEvent {
    at: Duration,
    mouse: MouseEvent,
}

#[derive(Default)]
pub(super) struct Capture {
    events: Vec<TimedEvent>,
    pressed: PressedButtons,
    last_move_at: Option<Duration>,
}

impl Capture {
    pub(super) fn push(&mut self, elapsed: Duration, event: MouseEvent, over_controls: bool) {
        if self.is_full() || elapsed >= MAX_DURATION {
            return;
        }
        match event.action {
            MouseAction::Button { button, pressed } => {
                if pressed == self.pressed.contains(button) || (pressed && over_controls) {
                    return;
                }
                self.pressed.set(button, pressed);
            }
            MouseAction::Move => {
                if (over_controls && self.pressed.held().next().is_none())
                    || self
                        .events
                        .last()
                        .is_some_and(|last| last.mouse.point == event.point)
                    || self
                        .last_move_at
                        .is_some_and(|last| elapsed.saturating_sub(last) < MOVE_INTERVAL)
                {
                    return;
                }
                self.last_move_at = Some(elapsed);
            }
            MouseAction::Scroll { .. } if over_controls => return,
            MouseAction::Scroll { .. } => {}
        }
        self.events.push(TimedEvent {
            at: elapsed,
            mouse: event,
        });
    }

    pub(super) fn is_full(&self) -> bool {
        self.events.len() >= MAX_EVENTS - Button::ALL.len()
    }

    pub(super) fn finish(mut self, elapsed: Duration) -> Option<Timeline> {
        let mut last = self.events.last()?;
        let at = elapsed.min(MAX_DURATION).max(last.at);
        let point = last.mouse.point;
        for button in self.pressed.held() {
            self.events.push(TimedEvent {
                at,
                mouse: MouseEvent {
                    point,
                    action: MouseAction::Button {
                        button,
                        pressed: false,
                    },
                },
            });
        }
        last = self.events.last()?;
        let duration = last.at;
        Some(Timeline {
            events: self.events,
            duration,
        })
    }
}

pub(super) struct Timeline {
    events: Vec<TimedEvent>,
    duration: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReplayInput {
    Action(MouseEvent),
    Release(Button),
}

impl Timeline {
    pub(super) fn event_count(&self) -> usize {
        self.events.len()
    }

    pub(super) fn duration_ms(&self) -> u64 {
        self.duration.as_millis() as u64
    }

    pub(super) fn play(
        &self,
        repeats: u32,
        mut wait_until: impl FnMut(Instant) -> Result<bool, CommandError>,
        mut progress: impl FnMut(u32),
        mut send: impl FnMut(ReplayInput) -> Result<(), CommandError>,
    ) -> Result<bool, CommandError> {
        let mut pressed = PressedButtons::default();
        let result = (|| {
            for iteration in 1..=repeats {
                let started = Instant::now();
                if !wait_until(started)? {
                    return Ok(false);
                }
                progress(iteration);
                for event in &self.events {
                    if !wait_until(started + event.at)? {
                        return Ok(false);
                    }
                    send(ReplayInput::Action(event.mouse))?;
                    if let MouseAction::Button {
                        button,
                        pressed: down,
                    } = event.mouse.action
                    {
                        pressed.set(button, down);
                    }
                }
                if iteration < repeats && !wait_until(Instant::now() + BETWEEN_REPEATS)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })();

        let mut release_failed = false;
        for button in pressed.held() {
            if send(ReplayInput::Release(button)).is_err()
                && send(ReplayInput::Release(button)).is_err()
            {
                release_failed = true;
            }
        }
        if release_failed {
            return Err(CommandError::io(
                "Windows 未能释放模拟按下的鼠标键。请手动按下再松开对应鼠标键。",
            ));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(pressed: bool) -> MouseEvent {
        MouseEvent {
            point: [-300, 640],
            action: MouseAction::Button {
                button: Button::Left,
                pressed,
            },
        }
    }

    fn scroll(horizontal: bool, delta: i16) -> MouseEvent {
        MouseEvent {
            point: [400, 640],
            action: MouseAction::Scroll { horizontal, delta },
        }
    }

    #[test]
    fn ignores_controls_and_unmatched_releases_but_keeps_cross_window_drag() {
        let mut capture = Capture::default();
        capture.push(Duration::ZERO, left(false), false);
        capture.push(Duration::from_millis(1), left(true), true);
        capture.push(Duration::from_millis(2), scroll(false, -120), true);
        let movement = MouseEvent {
            point: [400, 640],
            action: MouseAction::Move,
        };
        capture.push(Duration::from_millis(20), movement, true);
        capture.push(Duration::from_millis(40), left(true), false);
        capture.push(Duration::from_millis(60), movement, true);
        capture.push(Duration::from_millis(80), left(false), true);
        let timeline = capture.finish(Duration::from_millis(150)).unwrap();
        assert_eq!(timeline.event_count(), 3);
        assert_eq!(timeline.duration_ms(), 80);
    }

    #[test]
    fn does_not_save_empty_trajectories_and_ends_held_buttons_at_recording_stop() {
        assert!(Capture::default().finish(Duration::from_secs(1)).is_none());
        let mut capture = Capture::default();
        capture.push(Duration::from_millis(40), left(true), false);
        let timeline = capture.finish(Duration::from_millis(160)).unwrap();
        assert_eq!(timeline.duration_ms(), 160);
        assert_eq!(timeline.events[1].mouse, left(false));
    }

    #[test]
    fn repeats_relative_timing_with_a_gap_and_reports_each_iteration() {
        let mut capture = Capture::default();
        capture.push(Duration::from_millis(20), left(true), false);
        capture.push(Duration::from_millis(34), left(false), false);
        capture.push(Duration::from_millis(57), scroll(true, -120), false);
        let timeline = capture.finish(Duration::from_millis(90)).unwrap();
        let mut iterations = Vec::new();
        let mut deadlines = Vec::new();
        let mut input = Vec::new();
        let completed = timeline
            .play(
                2,
                |deadline| {
                    deadlines.push(deadline);
                    Ok(true)
                },
                |iteration| iterations.push(iteration),
                |event| {
                    input.push(event);
                    Ok(())
                },
            )
            .unwrap();
        assert!(completed);
        assert_eq!(iterations, [1, 2]);
        assert_eq!(input[..3], input[3..]);
        assert_eq!(deadlines[3] - deadlines[0], Duration::from_millis(57));
        assert!(deadlines[4] >= deadlines[0] + BETWEEN_REPEATS);
        assert_eq!(deadlines[8] - deadlines[5], Duration::from_millis(57));
    }

    #[test]
    fn cancellation_or_send_failure_releases_all_buttons_pressed_by_playback() {
        let mut capture = Capture::default();
        capture.push(Duration::from_millis(5), left(true), false);
        capture.push(Duration::from_millis(30), scroll(false, 120), false);
        let timeline = capture.finish(Duration::from_millis(100)).unwrap();
        for fail_send in [false, true] {
            let mut waits = 0;
            let mut input = Vec::new();
            let result = timeline.play(
                2,
                |_| {
                    waits += 1;
                    Ok(fail_send || waits < 3)
                },
                |_| {},
                |event| {
                    input.push(event);
                    if fail_send && event == ReplayInput::Action(scroll(false, 120)) {
                        Err(CommandError::io("鼠标事件未发送"))
                    } else {
                        Ok(())
                    }
                },
            );
            assert_eq!(result.is_err(), fail_send);
            assert_eq!(input[0], ReplayInput::Action(left(true)));
            assert_eq!(input.last(), Some(&ReplayInput::Release(Button::Left)));
            assert_eq!(input.len(), if fail_send { 3 } else { 2 });
        }
    }
}
