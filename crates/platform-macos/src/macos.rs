use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::event::{
    CGEvent, CGEventTapLocation, CGEventType, CGKeyCode, CGMouseButton, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use core_graphics::window::{
    CGWindowListCopyWindowInfo, kCGNullWindowID, kCGWindowLayer,
    kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly, kCGWindowNumber,
    kCGWindowOwnerPID,
};
use input_core::{
    ForegroundTarget, MouseButton, OutputError, OutputLedger, OutputSink, PermissionState, Vector2,
};
use macos_accessibility_client::accessibility::{
    application_is_trusted, application_is_trusted_with_prompt,
};
use objc2_app_kit::NSWorkspace;

pub struct MacOutputSink {
    source: CGEventSource,
    ledger: OutputLedger,
    scroll_remainder: Vector2,
}

impl MacOutputSink {
    pub fn new() -> Result<Self, OutputError> {
        let source =
            CGEventSource::new(CGEventSourceStateID::CombinedSessionState).map_err(|_| {
                OutputError::Native("could not create CoreGraphics event source".into())
            })?;
        Ok(Self {
            source,
            ledger: OutputLedger::default(),
            scroll_remainder: Vector2::default(),
        })
    }

    fn ensure_permission(&self) -> Result<(), OutputError> {
        if self.permission_state() == PermissionState::Granted {
            Ok(())
        } else {
            Err(OutputError::PermissionDenied)
        }
    }

    fn cursor_position(&self) -> Result<CGPoint, OutputError> {
        CGEvent::new(self.source.clone())
            .map(|event| event.location())
            .map_err(|_| OutputError::Native("could not read cursor position".into()))
    }

    fn post_mouse(
        &self,
        event_type: CGEventType,
        button: CGMouseButton,
        position: CGPoint,
    ) -> Result<(), OutputError> {
        let event = CGEvent::new_mouse_event(self.source.clone(), event_type, position, button)
            .map_err(|_| OutputError::Native("could not create mouse event".into()))?;
        event.post(CGEventTapLocation::HID);
        Ok(())
    }

    fn post_key(&self, keycode: CGKeyCode, pressed: bool) -> Result<(), OutputError> {
        let event = CGEvent::new_keyboard_event(self.source.clone(), keycode, pressed)
            .map_err(|_| OutputError::Native("could not create keyboard event".into()))?;
        event.post(CGEventTapLocation::HID);
        Ok(())
    }
}

impl Drop for MacOutputSink {
    fn drop(&mut self) {
        if !self.ledger.is_empty()
            && let Err(error) = self.release_all()
        {
            eprintln!("could not release macOS outputs during teardown: {error}");
        }
    }
}

impl OutputSink for MacOutputSink {
    fn permission_state(&self) -> PermissionState {
        if application_is_trusted() {
            PermissionState::Granted
        } else {
            PermissionState::Denied
        }
    }

    fn request_permission(&self) -> PermissionState {
        if application_is_trusted_with_prompt() {
            PermissionState::Granted
        } else {
            PermissionState::Denied
        }
    }

    fn foreground_target(&self) -> Result<ForegroundTarget, OutputError> {
        let workspace = NSWorkspace::sharedWorkspace();
        let application = workspace
            .frontmostApplication()
            .ok_or(OutputError::ForegroundUnavailable)?;
        let application_id = application
            .bundleIdentifier()
            .map(|identifier| identifier.to_string())
            .ok_or(OutputError::ForegroundUnavailable)?;
        let process_id = application.processIdentifier();
        let window_id = frontmost_window_id(process_id)?;
        Ok(ForegroundTarget {
            application_id,
            window_id: window_id.to_string(),
        })
    }

    fn move_pointer(&mut self, delta: Vector2) -> Result<(), OutputError> {
        self.ensure_permission()?;
        let position = self.cursor_position()?;
        let destination = CGPoint::new(position.x + delta.x, position.y + delta.y);
        let (event_type, button) = if self.ledger.mouse_buttons().any(|b| b == MouseButton::Left) {
            (CGEventType::LeftMouseDragged, CGMouseButton::Left)
        } else if self.ledger.mouse_buttons().any(|b| b == MouseButton::Right) {
            (CGEventType::RightMouseDragged, CGMouseButton::Right)
        } else if self
            .ledger
            .mouse_buttons()
            .any(|b| b == MouseButton::Middle)
        {
            (CGEventType::OtherMouseDragged, CGMouseButton::Center)
        } else {
            (CGEventType::MouseMoved, CGMouseButton::Left)
        };
        self.post_mouse(event_type, button, destination)
    }

    fn scroll(&mut self, delta: Vector2) -> Result<(), OutputError> {
        self.ensure_permission()?;
        self.scroll_remainder.x += delta.x;
        self.scroll_remainder.y += delta.y;
        let vertical = self.scroll_remainder.y.trunc() as i32;
        let horizontal = self.scroll_remainder.x.trunc() as i32;
        if vertical == 0 && horizontal == 0 {
            return Ok(());
        }
        let event = CGEvent::new_scroll_event(
            self.source.clone(),
            ScrollEventUnit::LINE,
            2,
            vertical,
            horizontal,
            0,
        )
        .map_err(|_| OutputError::Native("could not create scroll event".into()))?;
        event.post(CGEventTapLocation::HID);
        self.scroll_remainder.x -= f64::from(horizontal);
        self.scroll_remainder.y -= f64::from(vertical);
        Ok(())
    }

    fn set_mouse_button(&mut self, button: MouseButton, pressed: bool) -> Result<(), OutputError> {
        self.ensure_permission()?;
        let position = self.cursor_position()?;
        let (native_button, event_type) = match (button, pressed) {
            (MouseButton::Left, true) => (CGMouseButton::Left, CGEventType::LeftMouseDown),
            (MouseButton::Left, false) => (CGMouseButton::Left, CGEventType::LeftMouseUp),
            (MouseButton::Right, true) => (CGMouseButton::Right, CGEventType::RightMouseDown),
            (MouseButton::Right, false) => (CGMouseButton::Right, CGEventType::RightMouseUp),
            (MouseButton::Middle, true) => (CGMouseButton::Center, CGEventType::OtherMouseDown),
            (MouseButton::Middle, false) => (CGMouseButton::Center, CGEventType::OtherMouseUp),
        };
        self.post_mouse(event_type, native_button, position)?;
        self.ledger.set_mouse_button(button, pressed);
        Ok(())
    }

    fn set_key(&mut self, key: &str, pressed: bool) -> Result<(), OutputError> {
        self.ensure_permission()?;
        let keycode =
            keycode_for_name(key).ok_or_else(|| OutputError::UnsupportedKey(key.to_owned()))?;
        self.post_key(keycode, pressed)?;
        self.ledger.set_key(key, pressed);
        Ok(())
    }

    fn insert_text(&mut self, text: &str) -> Result<(), OutputError> {
        self.ensure_permission()?;
        if text
            .chars()
            .any(|character| matches!(character, '\r' | '\n' | '\0'))
        {
            return Err(OutputError::Native(
                "text insertion rejected a line break or NUL".into(),
            ));
        }

        for chunk in unicode_chunks(text, 20) {
            let down = CGEvent::new_keyboard_event(self.source.clone(), 0, true)
                .map_err(|_| OutputError::Native("could not create Unicode key event".into()))?;
            down.set_string(&chunk);
            down.post(CGEventTapLocation::HID);

            let up = CGEvent::new_keyboard_event(self.source.clone(), 0, false)
                .map_err(|_| OutputError::Native("could not create Unicode key event".into()))?;
            up.set_string(&chunk);
            up.post(CGEventTapLocation::HID);
        }
        Ok(())
    }

    fn release_all(&mut self) -> Result<(), OutputError> {
        let keys: Vec<String> = self.ledger.keys().map(str::to_owned).collect();
        let buttons: Vec<MouseButton> = self.ledger.mouse_buttons().collect();
        let mut first_error = None;

        for key in keys.into_iter().rev() {
            if let Err(error) = self.set_key(&key, false)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        for button in buttons.into_iter().rev() {
            if let Err(error) = self.set_mouse_button(button, false)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }

        first_error.map_or(Ok(()), Err)
    }
}

fn frontmost_window_id(process_id: i32) -> Result<u32, OutputError> {
    let options = kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements;
    // SAFETY: The returned array follows CoreFoundation's create rule and is
    // wrapped immediately. Quartz owns every dictionary element.
    let windows: CFArray<CFDictionary<CFString, CFType>> = unsafe {
        let raw = CGWindowListCopyWindowInfo(options, kCGNullWindowID);
        if raw.is_null() {
            return Err(OutputError::ForegroundUnavailable);
        }
        TCFType::wrap_under_create_rule(raw)
    };
    // SAFETY: Quartz exports these process-lifetime CFString constants.
    let owner_pid_key = unsafe { CFString::wrap_under_get_rule(kCGWindowOwnerPID) };
    let window_number_key = unsafe { CFString::wrap_under_get_rule(kCGWindowNumber) };
    let window_layer_key = unsafe { CFString::wrap_under_get_rule(kCGWindowLayer) };

    for window in windows.iter() {
        let owner_pid = window
            .find(&owner_pid_key)
            .and_then(|value| value.downcast::<CFNumber>())
            .and_then(|value| value.to_i64());
        let layer = window
            .find(&window_layer_key)
            .and_then(|value| value.downcast::<CFNumber>())
            .and_then(|value| value.to_i64());
        if owner_pid != Some(i64::from(process_id)) || layer != Some(0) {
            continue;
        }
        if let Some(window_id) = window
            .find(&window_number_key)
            .and_then(|value| value.downcast::<CFNumber>())
            .and_then(|value| value.to_i64())
            .and_then(|value| u32::try_from(value).ok())
        {
            return Ok(window_id);
        }
    }
    Err(OutputError::ForegroundUnavailable)
}

fn unicode_chunks(text: &str, max_utf16_units: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut units = 0;

    for character in text.chars() {
        let next_units = character.len_utf16();
        if units > 0 && units + next_units > max_utf16_units {
            chunks.push(std::mem::take(&mut current));
            units = 0;
        }
        current.push(character);
        units += next_units;
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn keycode_for_name(key: &str) -> Option<CGKeyCode> {
    let keycode = match key.to_ascii_lowercase().as_str() {
        "a" => 0,
        "s" => 1,
        "d" => 2,
        "f" => 3,
        "h" => 4,
        "g" => 5,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "b" => 11,
        "q" => 12,
        "w" => 13,
        "e" => 14,
        "r" => 15,
        "y" => 16,
        "t" => 17,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "6" => 22,
        "5" => 23,
        "=" => 24,
        "9" => 25,
        "7" => 26,
        "-" => 27,
        "8" => 28,
        "0" => 29,
        "]" => 30,
        "o" => 31,
        "u" => 32,
        "[" => 33,
        "i" => 34,
        "p" => 35,
        "enter" | "return" => 36,
        "l" => 37,
        "j" => 38,
        "'" => 39,
        "k" => 40,
        ";" => 41,
        "\\" => 42,
        "," => 43,
        "/" | "slash" => 44,
        "n" => 45,
        "m" => 46,
        "." => 47,
        "tab" => 48,
        "space" => 49,
        "`" | "backtick" => 50,
        "backspace" | "delete" => 51,
        "escape" => 53,
        "command" | "meta" | "windows" => 55,
        "shift" => 56,
        "option" | "alt" => 58,
        "control" | "ctrl" => 59,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        _ => return None,
    };
    Some(keycode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_core::NAMED_SHORTCUT_KEYS;

    #[test]
    fn unicode_chunks_do_not_split_surrogate_pairs() {
        let chunks = unicode_chunks("1234567890123456789😀x", 20);
        assert_eq!(chunks, ["1234567890123456789", "😀x"]);
    }

    #[test]
    fn key_names_are_case_insensitive() {
        assert_eq!(keycode_for_name("Command"), keycode_for_name("command"));
    }

    #[test]
    fn every_named_shortcut_key_has_a_macos_mapping() {
        for key in NAMED_SHORTCUT_KEYS {
            assert!(keycode_for_name(key).is_some(), "missing mapping for {key}");
        }
        for key in 'a'..='z' {
            assert!(keycode_for_name(&key.to_string()).is_some());
        }
        for key in '0'..='9' {
            assert!(keycode_for_name(&key.to_string()).is_some());
        }
    }

    #[test]
    fn named_punctuation_uses_the_expected_macos_keycodes() {
        assert_eq!(keycode_for_name("slash"), Some(44));
        assert_eq!(keycode_for_name("backtick"), Some(50));
    }
}
