use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vector2 {
    pub x: f64,
    pub y: f64,
}

impl Vector2 {
    pub fn magnitude(self) -> f64 {
        self.x.hypot(self.y)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerButton {
    A,
    B,
    X,
    Y,
    LeftBumper,
    RightBumper,
    RightTrigger,
    LeftStick,
    RightStick,
    View,
    Menu,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControllerSnapshot {
    pub timestamp_ms: u64,
    pub connected: bool,
    pub device_id: Option<String>,
    pub right_stick: Vector2,
    pub left_stick: Vector2,
    pub left_trigger: f64,
    pub right_trigger: f64,
    pub buttons: BTreeSet<ControllerButton>,
}

impl ControllerSnapshot {
    pub fn disconnected(timestamp_ms: u64) -> Self {
        Self {
            timestamp_ms,
            connected: false,
            device_id: None,
            right_stick: Vector2::default(),
            left_stick: Vector2::default(),
            left_trigger: 0.0,
            right_trigger: 0.0,
            buttons: BTreeSet::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ControllerButton;

    #[test]
    fn right_trigger_uses_the_canonical_serialized_input_name() {
        assert_eq!(
            serde_json::to_string(&ControllerButton::RightTrigger).unwrap(),
            "\"right_trigger\""
        );
        assert_eq!(
            serde_json::from_str::<ControllerButton>("\"right_trigger\"").unwrap(),
            ControllerButton::RightTrigger
        );
        assert!(serde_json::from_str::<ControllerButton>("\"left_trigger\"").is_err());
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WheelPhase {
    Opening,
    Active,
    Selection,
    Closed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SuspensionReason {
    User,
    EmergencyChord,
    Disconnect,
    Configuration,
    PermissionLost,
    Shutdown,
    Sleep,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuntimeEffect {
    PointerMoved {
        delta: Vector2,
    },
    Scrolled {
        delta: Vector2,
    },
    MouseButton {
        button: MouseButton,
        pressed: bool,
    },
    Key {
        key: String,
        pressed: bool,
    },
    Wheel {
        phase: WheelPhase,
        session_id: Uuid,
        selected_index: Option<usize>,
        reason: Option<String>,
    },
    CommitWheel {
        session_id: Uuid,
        selected_index: usize,
        text: String,
    },
    Suspended {
        reason: SuspensionReason,
    },
    Resumed,
    ReleaseAll {
        reason: SuspensionReason,
    },
}
