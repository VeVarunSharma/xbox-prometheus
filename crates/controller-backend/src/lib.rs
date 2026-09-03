use std::collections::BTreeSet;

use input_core::{ControllerButton, ControllerSnapshot, Vector2};
use sdl3::EventPump;
use sdl3::gamepad::{Axis, Button, Gamepad, GamepadType};
use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControllerEvent {
    Connected(DeviceInfo),
    Disconnected(DeviceInfo),
    Snapshot(ControllerSnapshot),
}

pub trait ControllerSource {
    fn poll(&mut self, timestamp_ms: u64) -> Result<Vec<ControllerEvent>, ControllerError>;
}

#[derive(Debug, Error)]
pub enum ControllerError {
    #[error("SDL initialization failed: {0}")]
    Initialization(String),
    #[error("SDL gamepad operation failed: {0}")]
    Gamepad(String),
}

pub struct SdlControllerSource {
    _sdl: sdl3::Sdl,
    subsystem: sdl3::GamepadSubsystem,
    event_pump: EventPump,
    active: Option<ActiveGamepad>,
    preferred_id: Option<String>,
    pending_disconnect: Option<DeviceInfo>,
    last_discovery_ms: Option<u64>,
}

struct ActiveGamepad {
    gamepad: Gamepad,
    info: DeviceInfo,
}

impl SdlControllerSource {
    pub fn new(preferred_id: Option<String>) -> Result<Self, ControllerError> {
        if !sdl3::hint::set("SDL_JOYSTICK_THREAD", "1")
            || !sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1")
        {
            return Err(ControllerError::Initialization(
                "could not configure SDL background gamepad processing".to_owned(),
            ));
        }

        let sdl = sdl3::init().map_err(|error| {
            ControllerError::Initialization(format!("could not initialize SDL: {error}"))
        })?;
        let subsystem = sdl.gamepad().map_err(|error| {
            ControllerError::Initialization(format!(
                "could not initialize SDL gamepad subsystem: {error}"
            ))
        })?;
        subsystem.set_events_processing_state(true);
        let event_pump = sdl.event_pump().map_err(|error| {
            ControllerError::Initialization(format!("could not create SDL event pump: {error}"))
        })?;

        Ok(Self {
            _sdl: sdl,
            subsystem,
            event_pump,
            active: None,
            preferred_id,
            pending_disconnect: None,
            last_discovery_ms: None,
        })
    }

    pub fn set_preferred_id(&mut self, preferred_id: Option<String>) {
        self.preferred_id = preferred_id;
        let should_switch = self.active.as_ref().is_some_and(|active| {
            self.preferred_id
                .as_ref()
                .is_some_and(|preferred| preferred != &active.info.id)
        });
        if should_switch && let Some(active) = self.active.take() {
            self.pending_disconnect = Some(active.info);
        }
        self.last_discovery_ms = None;
    }

    fn discover(&self) -> Result<Option<ActiveGamepad>, ControllerError> {
        let ids = self
            .subsystem
            .gamepads()
            .map_err(|error| ControllerError::Gamepad(error.to_string()))?;

        let mut candidates = Vec::new();
        for id in ids {
            let gamepad_type = self.subsystem.real_type_for_id(id);
            if !matches!(
                gamepad_type,
                GamepadType::Xbox360 | GamepadType::XboxOne | GamepadType::Standard
            ) {
                continue;
            }

            let gamepad = self
                .subsystem
                .open(id)
                .map_err(|error| ControllerError::Gamepad(error.to_string()))?;
            let id = stable_device_id(&gamepad);
            let name = gamepad.name().unwrap_or_else(|| "SDL gamepad".to_owned());
            candidates.push(ActiveGamepad {
                gamepad,
                info: DeviceInfo { id, name },
            });
        }

        candidates.sort_by(|left, right| left.info.id.cmp(&right.info.id));
        if let Some(preferred_id) = &self.preferred_id
            && let Some(index) = candidates
                .iter()
                .position(|candidate| candidate.info.id == *preferred_id)
        {
            return Ok(Some(candidates.swap_remove(index)));
        }

        Ok(candidates.into_iter().next())
    }
}

impl ControllerSource for SdlControllerSource {
    fn poll(&mut self, timestamp_ms: u64) -> Result<Vec<ControllerEvent>, ControllerError> {
        for _ in self.event_pump.poll_iter() {}
        self.subsystem.update();

        let mut events = Vec::new();
        if let Some(info) = self.pending_disconnect.take() {
            events.push(ControllerEvent::Disconnected(info));
        }
        let disconnected = self
            .active
            .as_ref()
            .is_some_and(|active| !active.gamepad.connected());
        if disconnected && let Some(active) = self.active.take() {
            events.push(ControllerEvent::Disconnected(active.info));
        }

        let should_discover = self.active.is_none()
            && self
                .last_discovery_ms
                .is_none_or(|last| timestamp_ms.saturating_sub(last) >= 1_000);
        if should_discover {
            self.last_discovery_ms = Some(timestamp_ms);
            if let Some(active) = self.discover()? {
                events.push(ControllerEvent::Connected(active.info.clone()));
                self.active = Some(active);
            }
        }

        if let Some(active) = &self.active {
            events.push(ControllerEvent::Snapshot(snapshot(
                &active.gamepad,
                &active.info,
                timestamp_ms,
            )));
        } else {
            events.push(ControllerEvent::Snapshot(ControllerSnapshot::disconnected(
                timestamp_ms,
            )));
        }

        Ok(events)
    }
}

#[derive(Debug)]
pub struct SimulatedControllerSource {
    snapshot: ControllerSnapshot,
    connected_announced: bool,
}

impl SimulatedControllerSource {
    pub fn new() -> Self {
        let mut snapshot = ControllerSnapshot::disconnected(0);
        snapshot.device_id = Some("simulated-controller".to_owned());
        Self {
            snapshot,
            connected_announced: false,
        }
    }

    pub fn set_snapshot(&mut self, snapshot: ControllerSnapshot) {
        self.snapshot = snapshot;
    }
}

impl Default for SimulatedControllerSource {
    fn default() -> Self {
        Self::new()
    }
}

impl ControllerSource for SimulatedControllerSource {
    fn poll(&mut self, timestamp_ms: u64) -> Result<Vec<ControllerEvent>, ControllerError> {
        self.snapshot.timestamp_ms = timestamp_ms;
        let mut events = Vec::new();
        if self.snapshot.connected && !self.connected_announced {
            events.push(ControllerEvent::Connected(DeviceInfo {
                id: "simulated-controller".to_owned(),
                name: "Simulated Xbox Controller".to_owned(),
            }));
            self.connected_announced = true;
        } else if !self.snapshot.connected && self.connected_announced {
            events.push(ControllerEvent::Disconnected(DeviceInfo {
                id: "simulated-controller".to_owned(),
                name: "Simulated Xbox Controller".to_owned(),
            }));
            self.connected_announced = false;
        }
        events.push(ControllerEvent::Snapshot(self.snapshot.clone()));
        Ok(events)
    }
}

fn stable_device_id(gamepad: &Gamepad) -> String {
    if let Some(serial) = gamepad.serial_number() {
        return format!("serial:{serial}");
    }
    if let Some(path) = gamepad.path() {
        return format!("path:{path}");
    }

    format!(
        "sdl:{:04x}:{:04x}:{}",
        gamepad.vendor_id().unwrap_or_default(),
        gamepad.product_id().unwrap_or_default(),
        gamepad.name().unwrap_or_else(|| "unknown".to_owned())
    )
}

fn snapshot(gamepad: &Gamepad, info: &DeviceInfo, timestamp_ms: u64) -> ControllerSnapshot {
    ControllerSnapshot {
        timestamp_ms,
        connected: true,
        device_id: Some(info.id.clone()),
        right_stick: Vector2 {
            x: normalize_stick(gamepad.axis(Axis::RightX)),
            y: normalize_stick(gamepad.axis(Axis::RightY)),
        },
        left_stick: Vector2 {
            x: normalize_stick(gamepad.axis(Axis::LeftX)),
            y: normalize_stick(gamepad.axis(Axis::LeftY)),
        },
        left_trigger: normalize_trigger(gamepad.axis(Axis::TriggerLeft)),
        right_trigger: normalize_trigger(gamepad.axis(Axis::TriggerRight)),
        buttons: pressed_buttons(gamepad),
    }
}

fn pressed_buttons(gamepad: &Gamepad) -> BTreeSet<ControllerButton> {
    [
        (Button::South, ControllerButton::A),
        (Button::East, ControllerButton::B),
        (Button::West, ControllerButton::X),
        (Button::North, ControllerButton::Y),
        (Button::LeftShoulder, ControllerButton::LeftBumper),
        (Button::RightShoulder, ControllerButton::RightBumper),
        (Button::LeftStick, ControllerButton::LeftStick),
        (Button::RightStick, ControllerButton::RightStick),
        (Button::Back, ControllerButton::View),
        (Button::Start, ControllerButton::Menu),
        (Button::DPadUp, ControllerButton::DpadUp),
        (Button::DPadDown, ControllerButton::DpadDown),
        (Button::DPadLeft, ControllerButton::DpadLeft),
        (Button::DPadRight, ControllerButton::DpadRight),
    ]
    .into_iter()
    .filter_map(|(source, target)| gamepad.button(source).then_some(target))
    .collect()
}

fn normalize_stick(value: i16) -> f64 {
    if value >= 0 {
        f64::from(value) / f64::from(i16::MAX)
    } else {
        f64::from(value) / 32_768.0
    }
}

fn normalize_trigger(value: i16) -> f64 {
    (f64::from(value) / f64::from(i16::MAX)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stick_normalization_preserves_full_range() {
        assert_eq!(normalize_stick(i16::MIN), -1.0);
        assert_eq!(normalize_stick(0), 0.0);
        assert_eq!(normalize_stick(i16::MAX), 1.0);
    }

    #[test]
    fn trigger_normalization_never_goes_negative() {
        assert_eq!(normalize_trigger(i16::MIN), 0.0);
        assert_eq!(normalize_trigger(0), 0.0);
        assert_eq!(normalize_trigger(i16::MAX), 1.0);
    }
}
