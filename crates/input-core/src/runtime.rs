use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};

use uuid::Uuid;

use crate::{
    AppConfig, BindingAction, ConfigError, ControllerButton, ControllerSnapshot, RuntimeEffect,
    StickCalibration, SuspensionReason, Vector2, WheelPhase,
};

const EMERGENCY_HOLD_MS: u64 = 2_000;
const RIGHT_TRIGGER_PRESS_THRESHOLD: f64 = 0.65;
const RIGHT_TRIGGER_RELEASE_THRESHOLD: f64 = 0.45;

#[derive(Clone, Debug)]
enum WheelState {
    Idle,
    Opening {
        session_id: Uuid,
        opened_at_ms: u64,
    },
    Active {
        session_id: Uuid,
        selected_index: Option<usize>,
    },
}

#[derive(Debug)]
pub struct Runtime {
    config: AppConfig,
    wheel_state: WheelState,
    wheel_armed: bool,
    previous_buttons: BTreeSet<ControllerButton>,
    suppressed_buttons: BTreeSet<ControllerButton>,
    last_sample_ms: Option<u64>,
    connected: bool,
    emergency_started_ms: Option<u64>,
    emergency_fired: bool,
    right_trigger_pressed: bool,
}

impl Runtime {
    pub fn new(config: AppConfig) -> Result<Self, ConfigError> {
        config.validate()?;
        Ok(Self {
            wheel_armed: true,
            wheel_state: WheelState::Idle,
            previous_buttons: BTreeSet::new(),
            suppressed_buttons: BTreeSet::new(),
            last_sample_ms: None,
            connected: false,
            emergency_started_ms: None,
            emergency_fired: false,
            right_trigger_pressed: false,
            config,
        })
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn replace_config(&mut self, config: AppConfig) -> Result<Vec<RuntimeEffect>, ConfigError> {
        config.validate()?;
        let mut effects = self.cancel_wheel("configuration_replaced");
        self.config = config;
        self.reset_transient_state();
        effects.push(RuntimeEffect::ReleaseAll {
            reason: SuspensionReason::Configuration,
        });
        Ok(effects)
    }

    pub fn set_suspended(
        &mut self,
        suspended: bool,
        reason: SuspensionReason,
    ) -> Vec<RuntimeEffect> {
        if self.config.suspended == suspended {
            return Vec::new();
        }

        self.config.suspended = suspended;
        let mut effects = self.cancel_wheel("suspended");
        self.reset_transient_state();
        if suspended {
            effects.push(RuntimeEffect::ReleaseAll { reason });
            effects.push(RuntimeEffect::Suspended { reason });
        } else {
            effects.push(RuntimeEffect::Resumed);
        }
        effects
    }

    pub fn acknowledge_overlay(&mut self, session_id: Uuid) -> Vec<RuntimeEffect> {
        let WheelState::Opening {
            session_id: pending,
            ..
        } = self.wheel_state
        else {
            return Vec::new();
        };
        if pending != session_id {
            return Vec::new();
        }

        self.wheel_state = WheelState::Active {
            session_id,
            selected_index: None,
        };
        vec![RuntimeEffect::Wheel {
            phase: WheelPhase::Active,
            session_id,
            selected_index: None,
            reason: None,
        }]
    }

    pub fn cancel_active_wheel(&mut self, reason: &str) -> Vec<RuntimeEffect> {
        self.cancel_wheel(reason)
    }

    pub fn update(&mut self, snapshot: &ControllerSnapshot) -> Vec<RuntimeEffect> {
        let mut effects = Vec::new();
        let delta_seconds = self
            .last_sample_ms
            .map(|last| snapshot.timestamp_ms.saturating_sub(last) as f64 / 1_000.0)
            .unwrap_or(0.0)
            .min(0.1);
        self.last_sample_ms = Some(snapshot.timestamp_ms);

        if !snapshot.connected {
            if self.connected {
                effects.extend(self.cancel_wheel("controller_disconnected"));
                effects.push(RuntimeEffect::ReleaseAll {
                    reason: SuspensionReason::Disconnect,
                });
            }
            self.connected = false;
            self.previous_buttons.clear();
            self.suppressed_buttons.clear();
            self.right_trigger_pressed = false;
            return effects;
        }
        self.connected = true;

        let mut snapshot = snapshot.clone();
        if self.right_trigger_pressed {
            if snapshot.right_trigger <= RIGHT_TRIGGER_RELEASE_THRESHOLD {
                self.right_trigger_pressed = false;
            }
        } else if snapshot.right_trigger >= RIGHT_TRIGGER_PRESS_THRESHOLD {
            self.right_trigger_pressed = true;
        }
        snapshot.buttons.remove(&ControllerButton::RightTrigger);
        if self.right_trigger_pressed {
            snapshot.buttons.insert(ControllerButton::RightTrigger);
        }
        let snapshot = &snapshot;

        if self.config.suspended {
            self.previous_buttons = snapshot.buttons.clone();
            return effects;
        }
        effects.extend(self.handle_emergency_chord(snapshot));
        if self.config.suspended {
            self.previous_buttons = snapshot.buttons.clone();
            return effects;
        }

        if !self.wheel_armed && snapshot.left_trigger <= self.config.wheel.release_threshold {
            self.wheel_armed = true;
        }

        let wheel_was_idle = matches!(self.wheel_state, WheelState::Idle);
        effects.extend(self.handle_wheel(snapshot));

        if wheel_was_idle && matches!(self.wheel_state, WheelState::Idle) {
            effects.extend(self.handle_pointer(snapshot, delta_seconds));
            effects.extend(self.handle_scroll(snapshot, delta_seconds));
            effects.extend(self.handle_bindings(snapshot));
        } else {
            self.suppressed_buttons
                .extend(snapshot.buttons.iter().copied());
        }

        self.suppressed_buttons
            .retain(|button| snapshot.buttons.contains(button));
        self.previous_buttons = snapshot.buttons.clone();
        effects
    }

    fn handle_emergency_chord(&mut self, snapshot: &ControllerSnapshot) -> Vec<RuntimeEffect> {
        let held = snapshot.buttons.contains(&ControllerButton::View)
            && snapshot.buttons.contains(&ControllerButton::Menu);
        if !held {
            self.emergency_started_ms = None;
            self.emergency_fired = false;
            return Vec::new();
        }

        let mut effects = Vec::new();
        let started = match self.emergency_started_ms {
            Some(started) => started,
            None => {
                self.emergency_started_ms = Some(snapshot.timestamp_ms);
                self.suppressed_buttons.insert(ControllerButton::View);
                self.suppressed_buttons.insert(ControllerButton::Menu);
                effects.push(RuntimeEffect::ReleaseAll {
                    reason: SuspensionReason::EmergencyChord,
                });
                snapshot.timestamp_ms
            }
        };
        if !self.emergency_fired
            && snapshot.timestamp_ms.saturating_sub(started) >= EMERGENCY_HOLD_MS
        {
            self.emergency_fired = true;
            effects.extend(self.set_suspended(true, SuspensionReason::EmergencyChord));
        }

        effects
    }

    fn handle_wheel(&mut self, snapshot: &ControllerSnapshot) -> Vec<RuntimeEffect> {
        if self.just_pressed(snapshot, ControllerButton::B)
            && !matches!(self.wheel_state, WheelState::Idle)
        {
            self.suppressed_buttons.insert(ControllerButton::B);
            return self.cancel_wheel("cancel_button");
        }

        match self.wheel_state.clone() {
            WheelState::Idle => {
                if self.wheel_armed
                    && snapshot.left_trigger >= self.config.wheel.activation_threshold
                {
                    self.wheel_armed = false;
                    self.suppressed_buttons
                        .extend(snapshot.buttons.iter().copied());
                    let session_id = Uuid::new_v4();
                    self.wheel_state = WheelState::Opening {
                        session_id,
                        opened_at_ms: snapshot.timestamp_ms,
                    };
                    return vec![
                        RuntimeEffect::ReleaseAll {
                            reason: SuspensionReason::Configuration,
                        },
                        RuntimeEffect::Wheel {
                            phase: WheelPhase::Opening,
                            session_id,
                            selected_index: None,
                            reason: None,
                        },
                    ];
                }
            }
            WheelState::Opening {
                session_id,
                opened_at_ms,
            } => {
                if snapshot.left_trigger <= self.config.wheel.release_threshold {
                    return self.close_wheel(session_id, None, "released_before_ready");
                }
                if snapshot.timestamp_ms.saturating_sub(opened_at_ms)
                    >= self.config.wheel.overlay_ack_timeout_ms
                {
                    return self.close_wheel(session_id, None, "overlay_timeout");
                }
            }
            WheelState::Active {
                session_id,
                selected_index,
            } => {
                if snapshot.left_trigger <= self.config.wheel.release_threshold {
                    let mut effects = Vec::new();
                    if let Some(index) = selected_index {
                        let entry = &self.config.active_profile().wheel[index];
                        if entry.enabled && !entry.text.is_empty() {
                            effects.push(RuntimeEffect::CommitWheel {
                                session_id,
                                selected_index: index,
                                text: entry.text.clone(),
                            });
                        }
                    }
                    effects.extend(self.close_wheel(session_id, selected_index, "released"));
                    return effects;
                }

                let calibrated = self.config.pointer.stick.apply(snapshot.right_stick);
                let candidate = select_wheel_segment(
                    calibrated,
                    selected_index,
                    self.config.wheel.selection_dead_zone,
                    self.config.wheel.angular_hysteresis_degrees,
                );
                if candidate != selected_index {
                    self.wheel_state = WheelState::Active {
                        session_id,
                        selected_index: candidate,
                    };
                    return vec![RuntimeEffect::Wheel {
                        phase: WheelPhase::Selection,
                        session_id,
                        selected_index: candidate,
                        reason: None,
                    }];
                }
            }
        }

        Vec::new()
    }

    fn handle_pointer(
        &self,
        snapshot: &ControllerSnapshot,
        delta_seconds: f64,
    ) -> Vec<RuntimeEffect> {
        let stick = self.config.pointer.stick.apply(snapshot.right_stick);
        let magnitude = stick.magnitude();
        if magnitude == 0.0 || delta_seconds == 0.0 {
            return Vec::new();
        }

        let speed = self.config.pointer.max_speed_pixels_per_second
            * magnitude.powf(self.config.pointer.acceleration_exponent);
        let scale = speed * delta_seconds / magnitude;
        vec![RuntimeEffect::PointerMoved {
            delta: Vector2 {
                x: stick.x * scale,
                y: -stick.y * scale,
            },
        }]
    }

    fn handle_scroll(
        &self,
        snapshot: &ControllerSnapshot,
        delta_seconds: f64,
    ) -> Vec<RuntimeEffect> {
        let stick = self.config.scroll.stick.apply(snapshot.left_stick);
        if stick.magnitude() == 0.0 || delta_seconds == 0.0 {
            return Vec::new();
        }

        vec![RuntimeEffect::Scrolled {
            delta: Vector2 {
                x: stick.x * self.config.scroll.lines_per_second * delta_seconds,
                y: stick.y * self.config.scroll.lines_per_second * delta_seconds,
            },
        }]
    }

    fn handle_bindings(&mut self, snapshot: &ControllerSnapshot) -> Vec<RuntimeEffect> {
        let mut effects = Vec::new();
        let mut released_key_chords = Vec::new();
        let bindings = self.config.active_profile().bindings.clone();
        for binding in bindings {
            let was_pressed = self.previous_buttons.contains(&binding.input);
            let is_pressed = snapshot.buttons.contains(&binding.input);

            if self.suppressed_buttons.contains(&binding.input) {
                if !is_pressed {
                    self.suppressed_buttons.remove(&binding.input);
                }
                continue;
            }

            match (&binding.action, was_pressed, is_pressed) {
                (BindingAction::MouseButton { button }, false, true) => {
                    effects.push(RuntimeEffect::MouseButton {
                        button: *button,
                        pressed: true,
                    });
                }
                (BindingAction::MouseButton { button }, true, false) => {
                    effects.push(RuntimeEffect::MouseButton {
                        button: *button,
                        pressed: false,
                    });
                }
                (BindingAction::KeyChord { keys, .. }, false, true) => {
                    effects.extend(
                        keys.iter()
                            .cloned()
                            .map(|key| RuntimeEffect::Key { key, pressed: true }),
                    );
                }
                (BindingAction::KeyChord { keys, .. }, true, false) => {
                    released_key_chords.push(keys.clone());
                }
                _ => {}
            }
        }
        for keys in released_key_chords.into_iter().rev() {
            effects.extend(keys.into_iter().rev().map(|key| RuntimeEffect::Key {
                key,
                pressed: false,
            }));
        }
        effects
    }

    fn just_pressed(&self, snapshot: &ControllerSnapshot, button: ControllerButton) -> bool {
        !self.previous_buttons.contains(&button) && snapshot.buttons.contains(&button)
    }

    fn cancel_wheel(&mut self, reason: &str) -> Vec<RuntimeEffect> {
        let session_id = match self.wheel_state {
            WheelState::Opening { session_id, .. } | WheelState::Active { session_id, .. } => {
                session_id
            }
            WheelState::Idle => return Vec::new(),
        };
        self.close_wheel(session_id, None, reason)
    }

    fn close_wheel(
        &mut self,
        session_id: Uuid,
        selected_index: Option<usize>,
        reason: &str,
    ) -> Vec<RuntimeEffect> {
        self.wheel_state = WheelState::Idle;
        vec![RuntimeEffect::Wheel {
            phase: WheelPhase::Closed,
            session_id,
            selected_index,
            reason: Some(reason.to_owned()),
        }]
    }

    fn reset_transient_state(&mut self) {
        self.wheel_state = WheelState::Idle;
        self.wheel_armed = false;
        self.previous_buttons.clear();
        self.suppressed_buttons.clear();
        self.last_sample_ms = None;
        self.emergency_started_ms = None;
        self.emergency_fired = false;
        self.right_trigger_pressed = false;
    }
}

impl StickCalibration {
    pub fn apply(&self, raw: Vector2) -> Vector2 {
        let mut x = raw.x - self.center_x;
        let mut y = raw.y - self.center_y;
        if self.invert_x {
            x = -x;
        }
        if self.invert_y {
            y = -y;
        }

        let magnitude = x.hypot(y);
        if magnitude <= self.dead_zone || magnitude == 0.0 {
            return Vector2::default();
        }

        let usable_range = (1.0 - self.dead_zone - self.outer_dead_zone).max(f64::EPSILON);
        let normalized_magnitude = ((magnitude - self.dead_zone) / usable_range).clamp(0.0, 1.0);
        Vector2 {
            x: x / magnitude * normalized_magnitude,
            y: y / magnitude * normalized_magnitude,
        }
    }
}

fn select_wheel_segment(
    stick: Vector2,
    current: Option<usize>,
    dead_zone: f64,
    hysteresis_degrees: f64,
) -> Option<usize> {
    if stick.magnitude() < dead_zone {
        return None;
    }

    let angle = stick.x.atan2(stick.y).rem_euclid(TAU);
    let segment_width = TAU / 8.0;
    let candidate = ((angle + segment_width / 2.0) / segment_width).floor() as usize % 8;

    let Some(current) = current else {
        return Some(candidate);
    };
    if candidate == current {
        return Some(current);
    }

    let center = current as f64 * segment_width;
    let distance = angular_distance(angle, center);
    let switch_threshold = segment_width / 2.0 + hysteresis_degrees * PI / 180.0;
    if distance <= switch_threshold {
        Some(current)
    } else {
        Some(candidate)
    }
}

fn angular_distance(left: f64, right: f64) -> f64 {
    let difference = (left - right).abs().rem_euclid(TAU);
    difference.min(TAU - difference)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{AppConfig, ControllerSnapshot, MouseButton, RuntimeEffect, Vector2, WheelPhase};

    fn snapshot(timestamp_ms: u64) -> ControllerSnapshot {
        ControllerSnapshot {
            timestamp_ms,
            connected: true,
            device_id: Some("test-controller".to_owned()),
            right_stick: Vector2::default(),
            left_stick: Vector2::default(),
            left_trigger: 0.0,
            right_trigger: 0.0,
            buttons: BTreeSet::new(),
        }
    }

    #[test]
    fn calibration_removes_drift_and_rescales_the_remaining_range() {
        let calibration = StickCalibration::default();
        assert_eq!(
            calibration.apply(Vector2 { x: 0.1, y: 0.0 }),
            Vector2::default()
        );
        let full = calibration.apply(Vector2 { x: 1.0, y: 0.0 });
        assert!((full.x - 1.0).abs() < f64::EPSILON);
        assert!(full.y.abs() < f64::EPSILON);
    }

    #[test]
    fn wheel_requires_overlay_ack_and_commits_once() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.left_trigger = 0.8;
        let opened = runtime.update(&input);
        let session_id = opened
            .iter()
            .find_map(|effect| match effect {
                RuntimeEffect::Wheel {
                    phase: WheelPhase::Opening,
                    session_id,
                    ..
                } => Some(*session_id),
                _ => None,
            })
            .unwrap();

        assert!(
            runtime
                .acknowledge_overlay(session_id)
                .iter()
                .any(|effect| {
                    matches!(
                        effect,
                        RuntimeEffect::Wheel {
                            phase: WheelPhase::Active,
                            ..
                        }
                    )
                })
        );

        input.timestamp_ms = 20;
        input.right_stick.y = -1.0;
        runtime.update(&input);
        input.timestamp_ms = 30;
        input.left_trigger = 0.0;
        let released = runtime.update(&input);
        assert_eq!(
            released
                .iter()
                .filter(|effect| matches!(effect, RuntimeEffect::CommitWheel { .. }))
                .count(),
            0,
            "the default general profile contains empty wheel entries"
        );

        input.timestamp_ms = 40;
        assert!(
            !runtime
                .update(&input)
                .iter()
                .any(|effect| matches!(effect, RuntimeEffect::CommitWheel { .. }))
        );
    }

    #[test]
    fn copilot_wheel_commits_selected_text_exactly_once() {
        let config = AppConfig {
            active_profile_id: "copilot-cli".to_owned(),
            ..AppConfig::default()
        };
        let mut runtime = Runtime::new(config).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.left_trigger = 0.8;
        let opened = runtime.update(&input);
        let session_id = opened
            .iter()
            .find_map(|effect| match effect {
                RuntimeEffect::Wheel {
                    phase: WheelPhase::Opening,
                    session_id,
                    ..
                } => Some(*session_id),
                _ => None,
            })
            .unwrap();
        runtime.acknowledge_overlay(session_id);

        input.timestamp_ms = 20;
        input.right_stick.y = -1.0;
        runtime.update(&input);
        input.timestamp_ms = 30;
        input.left_trigger = 0.0;
        let released = runtime.update(&input);
        assert_eq!(
            released,
            vec![
                RuntimeEffect::CommitWheel {
                    session_id,
                    selected_index: 0,
                    text: "Explain this error and propose the smallest safe fix: ".to_owned(),
                },
                RuntimeEffect::Wheel {
                    phase: WheelPhase::Closed,
                    session_id,
                    selected_index: Some(0),
                    reason: Some("released".to_owned()),
                },
            ]
        );

        input.timestamp_ms = 40;
        assert!(
            !runtime
                .update(&input)
                .iter()
                .any(|effect| matches!(effect, RuntimeEffect::CommitWheel { .. }))
        );
    }

    #[test]
    fn wheel_times_out_when_overlay_never_acknowledges() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);
        input.timestamp_ms = 10;
        input.left_trigger = 0.8;
        runtime.update(&input);
        input.timestamp_ms = 200;
        let effects = runtime.update(&input);
        assert!(effects.iter().any(|effect| matches!(
            effect,
            RuntimeEffect::Wheel {
                phase: WheelPhase::Closed,
                reason: Some(reason),
                ..
            } if reason == "overlay_timeout"
        )));
    }

    #[test]
    fn suspension_closes_an_open_wheel() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);
        input.timestamp_ms = 10;
        input.left_trigger = 0.8;
        runtime.update(&input);

        let effects = runtime.set_suspended(true, SuspensionReason::User);
        assert!(effects.iter().any(|effect| matches!(
            effect,
            RuntimeEffect::Wheel {
                phase: WheelPhase::Closed,
                ..
            }
        )));
        assert!(effects.iter().any(|effect| matches!(
            effect,
            RuntimeEffect::ReleaseAll {
                reason: SuspensionReason::User
            }
        )));
    }

    #[test]
    fn emergency_chord_suspends_and_releases_outputs() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        input.buttons = BTreeSet::from([ControllerButton::View, ControllerButton::Menu]);
        runtime.update(&input);
        input.timestamp_ms = EMERGENCY_HOLD_MS;
        let effects = runtime.update(&input);
        assert!(effects.iter().any(|effect| matches!(
            effect,
            RuntimeEffect::Suspended {
                reason: SuspensionReason::EmergencyChord
            }
        )));
        assert!(effects.iter().any(|effect| matches!(
            effect,
            RuntimeEffect::ReleaseAll {
                reason: SuspensionReason::EmergencyChord
            }
        )));
    }

    #[test]
    fn emergency_chord_buttons_never_execute_configured_mappings() {
        let mut config = AppConfig::default();
        config.profiles[0].bindings = vec![
            crate::Binding {
                input: ControllerButton::View,
                action: crate::BindingAction::KeyChord {
                    keys: vec!["control".to_owned()],
                    repeat: false,
                },
            },
            crate::Binding {
                input: ControllerButton::Menu,
                action: crate::BindingAction::KeyChord {
                    keys: vec!["c".to_owned()],
                    repeat: false,
                },
            },
        ];
        let mut runtime = Runtime::new(config).unwrap();
        let mut input = snapshot(0);
        input.buttons = BTreeSet::from([ControllerButton::View, ControllerButton::Menu]);
        let effects = runtime.update(&input);

        assert!(effects.iter().any(|effect| matches!(
            effect,
            RuntimeEffect::ReleaseAll {
                reason: SuspensionReason::EmergencyChord
            }
        )));
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, RuntimeEffect::Key { .. }))
        );

        input.timestamp_ms = 500;
        input.buttons = BTreeSet::from([ControllerButton::View]);
        let partial_release = runtime.update(&input);
        assert!(
            !partial_release
                .iter()
                .any(|effect| matches!(effect, RuntimeEffect::Key { .. }))
        );

        input.timestamp_ms = 750;
        input.buttons.clear();
        let full_release = runtime.update(&input);
        assert!(
            !full_release
                .iter()
                .any(|effect| matches!(effect, RuntimeEffect::Key { .. }))
        );
    }

    #[test]
    fn button_bindings_emit_balanced_transitions() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);
        input.timestamp_ms = 10;
        input.buttons.insert(ControllerButton::A);
        assert!(runtime.update(&input).iter().any(|effect| matches!(
            effect,
            RuntimeEffect::MouseButton {
                button: MouseButton::Left,
                pressed: true
            }
        )));
        input.timestamp_ms = 20;
        input.buttons.clear();
        assert!(runtime.update(&input).iter().any(|effect| matches!(
            effect,
            RuntimeEffect::MouseButton {
                button: MouseButton::Left,
                pressed: false
            }
        )));
    }

    #[test]
    fn b_and_y_emit_escape_and_slash_keypresses() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.buttons = BTreeSet::from([ControllerButton::B, ControllerButton::Y]);
        assert_eq!(
            runtime.update(&input),
            vec![
                RuntimeEffect::Key {
                    key: "escape".to_owned(),
                    pressed: true,
                },
                RuntimeEffect::Key {
                    key: "slash".to_owned(),
                    pressed: true,
                },
            ]
        );

        input.timestamp_ms = 20;
        input.buttons.clear();
        assert_eq!(
            runtime.update(&input),
            vec![
                RuntimeEffect::Key {
                    key: "slash".to_owned(),
                    pressed: false,
                },
                RuntimeEffect::Key {
                    key: "escape".to_owned(),
                    pressed: false,
                },
            ]
        );
    }

    #[test]
    fn x_and_left_bumper_emit_meta_tab_in_press_and_reverse_release_order() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.buttons = BTreeSet::from([ControllerButton::X, ControllerButton::LeftBumper]);
        assert_eq!(
            runtime.update(&input),
            vec![
                RuntimeEffect::Key {
                    key: "meta".to_owned(),
                    pressed: true,
                },
                RuntimeEffect::Key {
                    key: "tab".to_owned(),
                    pressed: true,
                },
            ]
        );

        input.timestamp_ms = 20;
        input.buttons.clear();
        assert_eq!(
            runtime.update(&input),
            vec![
                RuntimeEffect::Key {
                    key: "tab".to_owned(),
                    pressed: false,
                },
                RuntimeEffect::Key {
                    key: "meta".to_owned(),
                    pressed: false,
                },
            ]
        );
    }

    #[test]
    fn x_held_while_left_bumper_is_tapped_keeps_meta_balanced_around_tab() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.buttons.insert(ControllerButton::X);
        let mut effects = runtime.update(&input);

        input.timestamp_ms = 20;
        input.buttons.insert(ControllerButton::LeftBumper);
        effects.extend(runtime.update(&input));

        input.timestamp_ms = 30;
        input.buttons.remove(&ControllerButton::LeftBumper);
        effects.extend(runtime.update(&input));

        input.timestamp_ms = 40;
        input.buttons.remove(&ControllerButton::X);
        effects.extend(runtime.update(&input));

        assert_eq!(
            effects,
            vec![
                RuntimeEffect::Key {
                    key: "meta".to_owned(),
                    pressed: true,
                },
                RuntimeEffect::Key {
                    key: "tab".to_owned(),
                    pressed: true,
                },
                RuntimeEffect::Key {
                    key: "tab".to_owned(),
                    pressed: false,
                },
                RuntimeEffect::Key {
                    key: "meta".to_owned(),
                    pressed: false,
                },
            ]
        );
    }

    #[test]
    fn view_alone_emits_the_terminal_shortcut_in_balanced_order() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.buttons.insert(ControllerButton::View);
        assert_eq!(
            runtime.update(&input),
            vec![
                RuntimeEffect::Key {
                    key: "control".to_owned(),
                    pressed: true,
                },
                RuntimeEffect::Key {
                    key: "shift".to_owned(),
                    pressed: true,
                },
                RuntimeEffect::Key {
                    key: "backtick".to_owned(),
                    pressed: true,
                },
            ]
        );

        input.timestamp_ms = 20;
        input.buttons.clear();
        assert_eq!(
            runtime.update(&input),
            vec![
                RuntimeEffect::Key {
                    key: "backtick".to_owned(),
                    pressed: false,
                },
                RuntimeEffect::Key {
                    key: "shift".to_owned(),
                    pressed: false,
                },
                RuntimeEffect::Key {
                    key: "control".to_owned(),
                    pressed: false,
                },
            ]
        );
    }

    #[test]
    fn dpad_buttons_emit_matching_arrow_keys() {
        let cases = [
            (ControllerButton::DpadUp, "up"),
            (ControllerButton::DpadDown, "down"),
            (ControllerButton::DpadLeft, "left"),
            (ControllerButton::DpadRight, "right"),
        ];

        for (button, key) in cases {
            let mut runtime = Runtime::new(AppConfig::default()).unwrap();
            let mut input = snapshot(0);
            runtime.update(&input);

            input.timestamp_ms = 10;
            input.buttons.insert(button);
            assert_eq!(
                runtime.update(&input),
                vec![RuntimeEffect::Key {
                    key: key.to_owned(),
                    pressed: true,
                }]
            );

            input.timestamp_ms = 20;
            input.buttons.clear();
            assert_eq!(
                runtime.update(&input),
                vec![RuntimeEffect::Key {
                    key: key.to_owned(),
                    pressed: false,
                }]
            );
        }
    }

    #[test]
    fn b_cancels_an_open_wheel_without_emitting_escape() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.left_trigger = 0.8;
        let opened = runtime.update(&input);
        let session_id = opened
            .iter()
            .find_map(|effect| match effect {
                RuntimeEffect::Wheel {
                    phase: WheelPhase::Opening,
                    session_id,
                    ..
                } => Some(*session_id),
                _ => None,
            })
            .unwrap();
        runtime.acknowledge_overlay(session_id);

        input.timestamp_ms = 20;
        input.buttons.insert(ControllerButton::B);
        let cancelled = runtime.update(&input);
        assert_eq!(
            cancelled,
            vec![RuntimeEffect::Wheel {
                phase: WheelPhase::Closed,
                session_id,
                selected_index: None,
                reason: Some("cancel_button".to_owned()),
            }]
        );

        input.timestamp_ms = 30;
        input.buttons.clear();
        assert!(
            !runtime
                .update(&input)
                .iter()
                .any(|effect| matches!(effect, RuntimeEffect::Key { .. }))
        );
    }

    #[test]
    fn b_cancels_a_wheel_awaiting_overlay_ack_without_emitting_escape() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.left_trigger = 0.8;
        let opened = runtime.update(&input);
        let session_id = opened
            .iter()
            .find_map(|effect| match effect {
                RuntimeEffect::Wheel {
                    phase: WheelPhase::Opening,
                    session_id,
                    ..
                } => Some(*session_id),
                _ => None,
            })
            .unwrap();

        input.timestamp_ms = 20;
        input.buttons.insert(ControllerButton::B);
        assert_eq!(
            runtime.update(&input),
            vec![RuntimeEffect::Wheel {
                phase: WheelPhase::Closed,
                session_id,
                selected_index: None,
                reason: Some("cancel_button".to_owned()),
            }]
        );
        assert!(runtime.acknowledge_overlay(session_id).is_empty());

        input.timestamp_ms = 30;
        input.buttons.clear();
        assert!(runtime.update(&input).is_empty());
    }

    fn runtime_with_right_trigger_binding() -> Runtime {
        let mut config = AppConfig::default();
        config.profiles[0].bindings = vec![crate::Binding {
            input: ControllerButton::RightTrigger,
            action: crate::BindingAction::MouseButton {
                button: MouseButton::Left,
            },
        }];
        Runtime::new(config).unwrap()
    }

    #[test]
    fn right_trigger_thresholds_emit_one_balanced_transition_per_cycle() {
        let mut runtime = runtime_with_right_trigger_binding();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.right_trigger = RIGHT_TRIGGER_PRESS_THRESHOLD - 0.01;
        assert!(runtime.update(&input).is_empty());

        input.timestamp_ms = 20;
        input.right_trigger = RIGHT_TRIGGER_PRESS_THRESHOLD;
        assert_eq!(
            runtime
                .update(&input)
                .iter()
                .filter(|effect| matches!(
                    effect,
                    RuntimeEffect::MouseButton {
                        button: MouseButton::Left,
                        pressed: true
                    }
                ))
                .count(),
            1
        );

        input.timestamp_ms = 30;
        assert!(runtime.update(&input).is_empty());

        input.timestamp_ms = 40;
        input.right_trigger = RIGHT_TRIGGER_RELEASE_THRESHOLD;
        assert_eq!(
            runtime
                .update(&input)
                .iter()
                .filter(|effect| matches!(
                    effect,
                    RuntimeEffect::MouseButton {
                        button: MouseButton::Left,
                        pressed: false
                    }
                ))
                .count(),
            1
        );

        input.timestamp_ms = 50;
        assert!(runtime.update(&input).is_empty());
    }

    #[test]
    fn right_trigger_holds_its_state_between_thresholds() {
        let mut runtime = runtime_with_right_trigger_binding();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.right_trigger = 0.8;
        runtime.update(&input);

        input.timestamp_ms = 20;
        input.right_trigger = 0.55;
        let midpoint_effects = runtime.update(&input);
        assert!(midpoint_effects.is_empty(), "{midpoint_effects:?}");

        input.timestamp_ms = 30;
        input.right_trigger = 0.4;
        assert!(runtime.update(&input).iter().any(|effect| matches!(
            effect,
            RuntimeEffect::MouseButton {
                button: MouseButton::Left,
                pressed: false
            }
        )));

        input.timestamp_ms = 40;
        input.right_trigger = 0.55;
        assert!(runtime.update(&input).is_empty());
    }

    #[test]
    fn right_trigger_binding_and_pointer_move_are_processed_in_the_same_sample() {
        let mut runtime = runtime_with_right_trigger_binding();
        let mut input = snapshot(0);
        runtime.update(&input);

        input.timestamp_ms = 10;
        input.right_stick.x = 1.0;
        input.right_trigger = RIGHT_TRIGGER_PRESS_THRESHOLD;
        let effects = runtime.update(&input);

        assert_eq!(
            effects,
            vec![
                RuntimeEffect::PointerMoved {
                    delta: Vector2 { x: 16.0, y: 0.0 },
                },
                RuntimeEffect::MouseButton {
                    button: MouseButton::Left,
                    pressed: true,
                },
            ]
        );
    }

    #[test]
    fn disconnect_suspend_and_config_replacement_request_balanced_cleanup() {
        let mut runtime = Runtime::new(AppConfig::default()).unwrap();
        let mut input = snapshot(0);
        input.buttons.insert(ControllerButton::X);
        runtime.update(&input);

        assert_eq!(
            runtime.set_suspended(true, SuspensionReason::User),
            vec![
                RuntimeEffect::ReleaseAll {
                    reason: SuspensionReason::User,
                },
                RuntimeEffect::Suspended {
                    reason: SuspensionReason::User,
                },
            ]
        );
        assert_eq!(
            runtime.set_suspended(false, SuspensionReason::User),
            vec![RuntimeEffect::Resumed]
        );

        input.timestamp_ms = 10;
        input.buttons.clear();
        runtime.update(&input);
        input.timestamp_ms = 20;
        input.buttons.insert(ControllerButton::X);
        runtime.update(&input);
        assert_eq!(
            runtime.replace_config(AppConfig::default()).unwrap(),
            vec![RuntimeEffect::ReleaseAll {
                reason: SuspensionReason::Configuration,
            }]
        );

        input.timestamp_ms = 30;
        input.buttons.clear();
        runtime.update(&input);
        input.timestamp_ms = 40;
        input.buttons.insert(ControllerButton::X);
        runtime.update(&input);
        input.timestamp_ms = 50;
        input.connected = false;
        input.buttons.clear();
        assert_eq!(
            runtime.update(&input),
            vec![RuntimeEffect::ReleaseAll {
                reason: SuspensionReason::Disconnect,
            }]
        );
    }
}
