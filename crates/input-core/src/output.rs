use std::collections::BTreeSet;

use thiserror::Error;

use crate::{MouseButton, Vector2};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionState {
    Granted,
    Denied,
    NotRequired,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForegroundTarget {
    pub application_id: String,
    pub window_id: String,
}

#[derive(Debug, Error)]
pub enum OutputError {
    #[error("input injection permission is not granted")]
    PermissionDenied,
    #[error("the requested key is unsupported: {0}")]
    UnsupportedKey(String),
    #[error("the foreground target is unavailable")]
    ForegroundUnavailable,
    #[error("native input operation failed: {0}")]
    Native(String),
}

pub trait OutputSink {
    fn permission_state(&self) -> PermissionState;
    fn request_permission(&self) -> PermissionState;
    fn foreground_target(&self) -> Result<ForegroundTarget, OutputError>;
    fn move_pointer(&mut self, delta: Vector2) -> Result<(), OutputError>;
    fn scroll(&mut self, delta: Vector2) -> Result<(), OutputError>;
    fn set_mouse_button(&mut self, button: MouseButton, pressed: bool) -> Result<(), OutputError>;
    fn set_key(&mut self, key: &str, pressed: bool) -> Result<(), OutputError>;
    fn insert_text(&mut self, text: &str) -> Result<(), OutputError>;
    fn release_all(&mut self) -> Result<(), OutputError>;
}

#[derive(Debug, Default)]
pub struct OutputLedger {
    mouse_buttons: BTreeSet<MouseButton>,
    keys: BTreeSet<String>,
}

impl OutputLedger {
    pub fn set_mouse_button(&mut self, button: MouseButton, pressed: bool) {
        if pressed {
            self.mouse_buttons.insert(button);
        } else {
            self.mouse_buttons.remove(&button);
        }
    }

    pub fn set_key(&mut self, key: &str, pressed: bool) {
        if pressed {
            self.keys.insert(key.to_owned());
        } else {
            self.keys.remove(key);
        }
    }

    pub fn mouse_buttons(&self) -> impl DoubleEndedIterator<Item = MouseButton> + '_ {
        self.mouse_buttons.iter().copied()
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &str> + '_ {
        self.keys.iter().map(String::as_str)
    }

    pub fn clear(&mut self) {
        self.mouse_buttons.clear();
        self.keys.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.mouse_buttons.is_empty() && self.keys.is_empty()
    }
}

#[derive(Debug, Default)]
pub struct NoopOutputSink {
    pub ledger: OutputLedger,
    pub pointer_position: Vector2,
    pub inserted_text: Vec<String>,
}

impl OutputSink for NoopOutputSink {
    fn permission_state(&self) -> PermissionState {
        PermissionState::NotRequired
    }

    fn request_permission(&self) -> PermissionState {
        PermissionState::NotRequired
    }

    fn foreground_target(&self) -> Result<ForegroundTarget, OutputError> {
        Ok(ForegroundTarget {
            application_id: if cfg!(target_os = "windows") {
                "WindowsTerminal.exe".to_owned()
            } else {
                "com.apple.Terminal".to_owned()
            },
            window_id: "test-window".to_owned(),
        })
    }

    fn move_pointer(&mut self, delta: Vector2) -> Result<(), OutputError> {
        self.pointer_position.x += delta.x;
        self.pointer_position.y += delta.y;
        Ok(())
    }

    fn scroll(&mut self, _delta: Vector2) -> Result<(), OutputError> {
        Ok(())
    }

    fn set_mouse_button(&mut self, button: MouseButton, pressed: bool) -> Result<(), OutputError> {
        self.ledger.set_mouse_button(button, pressed);
        Ok(())
    }

    fn set_key(&mut self, key: &str, pressed: bool) -> Result<(), OutputError> {
        self.ledger.set_key(key, pressed);
        Ok(())
    }

    fn insert_text(&mut self, text: &str) -> Result<(), OutputError> {
        self.inserted_text.push(text.to_owned());
        Ok(())
    }

    fn release_all(&mut self) -> Result<(), OutputError> {
        self.ledger.clear();
        Ok(())
    }
}
