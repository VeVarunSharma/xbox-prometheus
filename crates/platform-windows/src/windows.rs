use std::mem::size_of;
use std::path::Path;

use input_core::{
    ForegroundTarget, MouseButton, OutputError, OutputLedger, OutputSink, PermissionState, Vector2,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_MENU,
    VK_OEM_2, VK_OEM_3, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::PWSTR;

const WHEEL_DELTA: i32 = 120;

pub struct WindowsOutputSink {
    ledger: OutputLedger,
    pointer_remainder: Vector2,
    scroll_remainder: Vector2,
}

struct OwnedProcessHandle(HANDLE);

impl Drop for OwnedProcessHandle {
    fn drop(&mut self) {
        // SAFETY: This type uniquely owns the process handle.
        if let Err(error) = unsafe { CloseHandle(self.0) } {
            eprintln!("could not close foreground process handle: {error}");
        }
    }
}

impl WindowsOutputSink {
    pub fn new() -> Result<Self, OutputError> {
        Ok(Self {
            ledger: OutputLedger::default(),
            pointer_remainder: Vector2::default(),
            scroll_remainder: Vector2::default(),
        })
    }

    fn send(&self, inputs: &[INPUT]) -> Result<(), OutputError> {
        // SAFETY: INPUT values are fully initialized and remain valid for the call.
        let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        if sent == inputs.len() as u32 {
            Ok(())
        } else {
            Err(OutputError::Native(format!(
                "SendInput accepted {sent} of {} events; the target may be elevated",
                inputs.len()
            )))
        }
    }
}

impl Drop for WindowsOutputSink {
    fn drop(&mut self) {
        if !self.ledger.is_empty()
            && let Err(error) = self.release_all()
        {
            eprintln!("could not release Windows outputs during teardown: {error}");
        }
    }
}

impl OutputSink for WindowsOutputSink {
    fn permission_state(&self) -> PermissionState {
        PermissionState::NotRequired
    }

    fn request_permission(&self) -> PermissionState {
        PermissionState::NotRequired
    }

    fn foreground_target(&self) -> Result<ForegroundTarget, OutputError> {
        // SAFETY: The returned HWND is borrowed, and process handles are closed below.
        unsafe {
            let window = GetForegroundWindow();
            if window == HWND::default() {
                return Err(OutputError::ForegroundUnavailable);
            }

            let mut process_id = 0;
            GetWindowThreadProcessId(window, Some(&mut process_id));
            if process_id == 0 {
                return Err(OutputError::ForegroundUnavailable);
            }

            let process = OwnedProcessHandle(
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id)
                    .map_err(|error| OutputError::Native(error.to_string()))?,
            );
            let application_id = process_image_name(process.0)?;
            Ok(ForegroundTarget {
                application_id,
                window_id: format!("{:p}", window.0),
            })
        }
    }

    fn move_pointer(&mut self, delta: Vector2) -> Result<(), OutputError> {
        self.pointer_remainder.x += delta.x;
        self.pointer_remainder.y += delta.y;
        let dx = self.pointer_remainder.x.trunc() as i32;
        let dy = self.pointer_remainder.y.trunc() as i32;
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        self.send(&[mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE)])?;
        self.pointer_remainder.x -= f64::from(dx);
        self.pointer_remainder.y -= f64::from(dy);
        Ok(())
    }

    fn scroll(&mut self, delta: Vector2) -> Result<(), OutputError> {
        self.scroll_remainder.x += delta.x;
        self.scroll_remainder.y += delta.y;
        let mut inputs = Vec::with_capacity(2);
        let vertical_lines = self.scroll_remainder.y.trunc() as i32;
        let horizontal_lines = self.scroll_remainder.x.trunc() as i32;
        let vertical = vertical_lines * WHEEL_DELTA;
        let horizontal = horizontal_lines * WHEEL_DELTA;
        if vertical != 0 {
            inputs.push(mouse_input(0, 0, vertical as u32, MOUSEEVENTF_WHEEL));
        }
        if horizontal != 0 {
            inputs.push(mouse_input(0, 0, horizontal as u32, MOUSEEVENTF_HWHEEL));
        }
        if !inputs.is_empty() {
            self.send(&inputs)?;
        }
        self.scroll_remainder.x -= f64::from(horizontal_lines);
        self.scroll_remainder.y -= f64::from(vertical_lines);
        Ok(())
    }

    fn set_mouse_button(&mut self, button: MouseButton, pressed: bool) -> Result<(), OutputError> {
        let flags = match (button, pressed) {
            (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
            (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
            (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        self.send(&[mouse_input(0, 0, 0, flags)])?;
        self.ledger.set_mouse_button(button, pressed);
        Ok(())
    }

    fn set_key(&mut self, key: &str, pressed: bool) -> Result<(), OutputError> {
        let virtual_key =
            virtual_key_for_name(key).ok_or_else(|| OutputError::UnsupportedKey(key.to_owned()))?;
        let flags = if pressed {
            KEYBD_EVENT_FLAGS::default()
        } else {
            KEYEVENTF_KEYUP
        };
        self.send(&[keyboard_input(virtual_key, 0, flags)])?;
        self.ledger.set_key(key, pressed);
        Ok(())
    }

    fn insert_text(&mut self, text: &str) -> Result<(), OutputError> {
        if text
            .chars()
            .any(|character| matches!(character, '\r' | '\n' | '\0'))
        {
            return Err(OutputError::Native(
                "text insertion rejected a line break or NUL".into(),
            ));
        }

        let mut inputs = Vec::with_capacity(text.encode_utf16().count() * 2);
        for unit in text.encode_utf16() {
            inputs.push(keyboard_input(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE));
            inputs.push(keyboard_input(
                VIRTUAL_KEY(0),
                unit,
                KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
            ));
        }
        self.send(&inputs)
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

fn keyboard_input(virtual_key: VIRTUAL_KEY, scan_code: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: scan_code,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse_input(dx: i32, dy: i32, data: u32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn virtual_key_for_name(key: &str) -> Option<VIRTUAL_KEY> {
    let normalized = key.to_ascii_lowercase();
    if normalized.len() == 1 {
        let character = normalized.as_bytes()[0];
        if character.is_ascii_alphanumeric() {
            return Some(VIRTUAL_KEY(character.to_ascii_uppercase().into()));
        }
    }

    Some(match normalized.as_str() {
        "backspace" => VK_BACK,
        "control" | "ctrl" => VK_CONTROL,
        "delete" => VK_DELETE,
        "down" => VK_DOWN,
        "enter" | "return" => VK_RETURN,
        "escape" => VK_ESCAPE,
        "left" => VK_LEFT,
        "command" | "meta" | "windows" => VK_LWIN,
        "option" | "alt" => VK_MENU,
        "right" => VK_RIGHT,
        "shift" => VK_SHIFT,
        "slash" => VK_OEM_2,
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "up" => VK_UP,
        "backtick" => VK_OEM_3,
        _ => return None,
    })
}

unsafe fn process_image_name(process: HANDLE) -> Result<String, OutputError> {
    let mut buffer = vec![0_u16; 32_768];
    let mut length = buffer.len() as u32;
    // SAFETY: The buffer is writable for `length` UTF-16 units.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .map_err(|error| OutputError::Native(error.to_string()))?;
    let path = String::from_utf16(&buffer[..length as usize])
        .map_err(|error| OutputError::Native(error.to_string()))?;
    Path::new(&path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or(OutputError::ForegroundUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_core::NAMED_SHORTCUT_KEYS;

    #[test]
    fn every_named_shortcut_key_has_a_windows_mapping() {
        for key in NAMED_SHORTCUT_KEYS {
            assert!(
                virtual_key_for_name(key).is_some(),
                "missing mapping for {key}"
            );
        }
        for key in 'a'..='z' {
            assert!(virtual_key_for_name(&key.to_string()).is_some());
        }
        for key in '0'..='9' {
            assert!(virtual_key_for_name(&key.to_string()).is_some());
        }
    }

    #[test]
    fn named_punctuation_uses_the_expected_windows_virtual_keys() {
        assert_eq!(virtual_key_for_name("slash"), Some(VK_OEM_2));
        assert_eq!(virtual_key_for_name("backtick"), Some(VK_OEM_3));
    }
}
