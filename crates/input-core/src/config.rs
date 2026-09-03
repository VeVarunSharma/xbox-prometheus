use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{ControllerButton, MouseButton};

pub const CONFIG_SCHEMA_VERSION: u32 = 2;
pub const NAMED_SHORTCUT_KEYS: &[&str] = &[
    "alt",
    "backtick",
    "backspace",
    "command",
    "control",
    "ctrl",
    "delete",
    "down",
    "enter",
    "escape",
    "left",
    "meta",
    "option",
    "return",
    "right",
    "shift",
    "slash",
    "space",
    "tab",
    "up",
    "windows",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppConfig {
    pub schema_version: u32,
    pub active_profile_id: String,
    pub suspended: bool,
    pub launch_at_login: bool,
    pub active_controller_id: Option<String>,
    pub pointer: PointerConfig,
    pub scroll: ScrollConfig,
    pub wheel: WheelConfig,
    pub terminal_targets: Vec<TerminalTarget>,
    pub profiles: Vec<Profile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PointerConfig {
    pub stick: StickCalibration,
    pub max_speed_pixels_per_second: f64,
    pub acceleration_exponent: f64,
    pub update_rate_hz: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScrollConfig {
    pub stick: StickCalibration,
    pub lines_per_second: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StickCalibration {
    pub center_x: f64,
    pub center_y: f64,
    pub dead_zone: f64,
    pub outer_dead_zone: f64,
    pub invert_x: bool,
    pub invert_y: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WheelConfig {
    pub activation_threshold: f64,
    pub release_threshold: f64,
    pub selection_dead_zone: f64,
    pub angular_hysteresis_degrees: f64,
    pub overlay_ack_timeout_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalTarget {
    pub platform: Platform,
    pub id: String,
    pub label: String,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Darwin,
    Win32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub bindings: Vec<Binding>,
    pub wheel: Vec<WheelEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Binding {
    pub input: ControllerButton,
    pub action: BindingAction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BindingAction {
    MouseButton { button: MouseButton },
    KeyChord { keys: Vec<String>, repeat: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WheelEntry {
    pub id: String,
    pub label: String,
    pub text: String,
    pub enabled: bool,
}

#[derive(Debug, Error, PartialEq)]
pub enum ConfigError {
    #[error("unsupported configuration schema version {0}")]
    UnsupportedVersion(u32),
    #[error("active profile does not exist")]
    MissingActiveProfile,
    #[error("profile {profile_id} must contain exactly eight wheel entries")]
    InvalidWheelSize { profile_id: String },
    #[error("wheel release threshold must be lower than activation threshold")]
    InvalidTriggerHysteresis,
    #[error("wheel entry {entry_id} contains a forbidden line break or NUL")]
    UnsafeWheelText { entry_id: String },
    #[error("wheel entry {entry_id} exceeds 1024 characters")]
    WheelTextTooLong { entry_id: String },
    #[error("profile {profile_id} binds {button:?} more than once")]
    DuplicateBinding {
        profile_id: String,
        button: ControllerButton,
    },
    #[error("profile {profile_id} uses unsupported shortcut key {key}")]
    UnsupportedShortcutKey { profile_id: String, key: String },
    #[error("repeating shortcuts are not supported in profile {profile_id}")]
    UnsupportedShortcutRepeat { profile_id: String },
    #[error("profile {profile_id} repeats shortcut key {key}")]
    DuplicateShortcutKey { profile_id: String, key: String },
}

impl AppConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema_version != CONFIG_SCHEMA_VERSION {
            return Err(ConfigError::UnsupportedVersion(self.schema_version));
        }

        if !self
            .profiles
            .iter()
            .any(|profile| profile.id == self.active_profile_id)
        {
            return Err(ConfigError::MissingActiveProfile);
        }

        if self.wheel.release_threshold >= self.wheel.activation_threshold {
            return Err(ConfigError::InvalidTriggerHysteresis);
        }

        for profile in &self.profiles {
            if profile.wheel.len() != 8 {
                return Err(ConfigError::InvalidWheelSize {
                    profile_id: profile.id.clone(),
                });
            }

            let mut bound_buttons = std::collections::BTreeSet::new();
            for binding in &profile.bindings {
                if !bound_buttons.insert(binding.input) {
                    return Err(ConfigError::DuplicateBinding {
                        profile_id: profile.id.clone(),
                        button: binding.input,
                    });
                }
                if let BindingAction::KeyChord { keys, repeat } = &binding.action {
                    if *repeat {
                        return Err(ConfigError::UnsupportedShortcutRepeat {
                            profile_id: profile.id.clone(),
                        });
                    }
                    if let Some(key) = keys.iter().find(|key| !is_supported_shortcut_key(key)) {
                        return Err(ConfigError::UnsupportedShortcutKey {
                            profile_id: profile.id.clone(),
                            key: key.clone(),
                        });
                    }
                    let mut normalized_keys = std::collections::BTreeSet::new();
                    for key in keys {
                        if !normalized_keys.insert(key.to_ascii_lowercase()) {
                            return Err(ConfigError::DuplicateShortcutKey {
                                profile_id: profile.id.clone(),
                                key: key.clone(),
                            });
                        }
                    }
                }
            }

            for entry in &profile.wheel {
                if entry.text.chars().count() > 1024 {
                    return Err(ConfigError::WheelTextTooLong {
                        entry_id: entry.id.clone(),
                    });
                }
                if entry
                    .text
                    .chars()
                    .any(|character| matches!(character, '\r' | '\n' | '\0'))
                {
                    return Err(ConfigError::UnsafeWheelText {
                        entry_id: entry.id.clone(),
                    });
                }
            }
        }

        Ok(())
    }

    pub fn active_profile(&self) -> &Profile {
        self.profiles
            .iter()
            .find(|profile| profile.id == self.active_profile_id)
            .expect("validated configuration always has an active profile")
    }
}

pub fn is_supported_shortcut_key(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase();
    (normalized.len() == 1 && normalized.as_bytes()[0].is_ascii_alphanumeric())
        || NAMED_SHORTCUT_KEYS.contains(&normalized.as_str())
}

impl Default for AppConfig {
    fn default() -> Self {
        let general_wheel = (1..=8)
            .map(|index| WheelEntry {
                id: format!("general-{index}"),
                label: format!("Command {index}"),
                text: String::new(),
                enabled: true,
            })
            .collect();
        let copilot_labels = [
            "Explain error",
            "Review changes",
            "Write tests",
            "Summarize",
            "Refactor",
            "Find root cause",
            "Document",
            "Security check",
        ];
        let copilot_text = [
            "Explain this error and propose the smallest safe fix: ",
            "Review these changes for correctness and regressions: ",
            "Write focused tests for this behavior: ",
            "Summarize the current implementation: ",
            "Refactor this without changing behavior: ",
            "Identify the root cause before editing code: ",
            "Document the important tradeoffs: ",
            "Check this for security and privacy risks: ",
        ];
        let copilot_wheel = copilot_labels
            .into_iter()
            .zip(copilot_text)
            .enumerate()
            .map(|(index, (label, text))| WheelEntry {
                id: format!("copilot-{}", index + 1),
                label: label.to_owned(),
                text: text.to_owned(),
                enabled: true,
            })
            .collect();
        let bindings = vec![
            Binding {
                input: ControllerButton::RightTrigger,
                action: BindingAction::MouseButton {
                    button: MouseButton::Left,
                },
            },
            Binding {
                input: ControllerButton::RightBumper,
                action: BindingAction::MouseButton {
                    button: MouseButton::Right,
                },
            },
            Binding {
                input: ControllerButton::A,
                action: BindingAction::MouseButton {
                    button: MouseButton::Left,
                },
            },
            Binding {
                input: ControllerButton::B,
                action: BindingAction::KeyChord {
                    keys: vec!["escape".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::Y,
                action: BindingAction::KeyChord {
                    keys: vec!["slash".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::X,
                action: BindingAction::KeyChord {
                    keys: vec!["meta".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::LeftBumper,
                action: BindingAction::KeyChord {
                    keys: vec!["tab".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::View,
                action: BindingAction::KeyChord {
                    keys: vec![
                        "control".to_owned(),
                        "shift".to_owned(),
                        "backtick".to_owned(),
                    ],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadUp,
                action: BindingAction::KeyChord {
                    keys: vec!["up".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadDown,
                action: BindingAction::KeyChord {
                    keys: vec!["down".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadLeft,
                action: BindingAction::KeyChord {
                    keys: vec!["left".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadRight,
                action: BindingAction::KeyChord {
                    keys: vec!["right".to_owned()],
                    repeat: false,
                },
            },
        ];

        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            active_profile_id: "general".to_owned(),
            suspended: false,
            launch_at_login: false,
            active_controller_id: None,
            pointer: PointerConfig {
                stick: StickCalibration::default(),
                max_speed_pixels_per_second: 1600.0,
                acceleration_exponent: 1.7,
                update_rate_hz: 120,
            },
            scroll: ScrollConfig {
                stick: StickCalibration {
                    dead_zone: 0.2,
                    ..StickCalibration::default()
                },
                lines_per_second: 18.0,
            },
            wheel: WheelConfig {
                activation_threshold: 0.65,
                release_threshold: 0.45,
                selection_dead_zone: 0.55,
                angular_hysteresis_degrees: 6.0,
                overlay_ack_timeout_ms: 150,
            },
            terminal_targets: vec![
                TerminalTarget {
                    platform: Platform::Darwin,
                    id: "com.apple.Terminal".to_owned(),
                    label: "Terminal".to_owned(),
                    enabled: true,
                },
                TerminalTarget {
                    platform: Platform::Darwin,
                    id: "com.googlecode.iterm2".to_owned(),
                    label: "iTerm2".to_owned(),
                    enabled: true,
                },
                TerminalTarget {
                    platform: Platform::Win32,
                    id: "WindowsTerminal.exe".to_owned(),
                    label: "Windows Terminal".to_owned(),
                    enabled: true,
                },
            ],
            profiles: vec![
                Profile {
                    id: "general".to_owned(),
                    name: "General".to_owned(),
                    bindings: bindings.clone(),
                    wheel: general_wheel,
                },
                Profile {
                    id: "copilot-cli".to_owned(),
                    name: "Copilot CLI".to_owned(),
                    bindings,
                    wheel: copilot_wheel,
                },
            ],
        }
    }
}

impl Default for StickCalibration {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_y: 0.0,
            dead_zone: 0.16,
            outer_dead_zone: 0.04,
            invert_x: false,
            invert_y: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_starter_profiles_have_the_exact_default_bindings() {
        let expected = vec![
            Binding {
                input: ControllerButton::RightTrigger,
                action: BindingAction::MouseButton {
                    button: MouseButton::Left,
                },
            },
            Binding {
                input: ControllerButton::RightBumper,
                action: BindingAction::MouseButton {
                    button: MouseButton::Right,
                },
            },
            Binding {
                input: ControllerButton::A,
                action: BindingAction::MouseButton {
                    button: MouseButton::Left,
                },
            },
            Binding {
                input: ControllerButton::B,
                action: BindingAction::KeyChord {
                    keys: vec!["escape".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::Y,
                action: BindingAction::KeyChord {
                    keys: vec!["slash".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::X,
                action: BindingAction::KeyChord {
                    keys: vec!["meta".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::LeftBumper,
                action: BindingAction::KeyChord {
                    keys: vec!["tab".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::View,
                action: BindingAction::KeyChord {
                    keys: vec![
                        "control".to_owned(),
                        "shift".to_owned(),
                        "backtick".to_owned(),
                    ],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadUp,
                action: BindingAction::KeyChord {
                    keys: vec!["up".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadDown,
                action: BindingAction::KeyChord {
                    keys: vec!["down".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadLeft,
                action: BindingAction::KeyChord {
                    keys: vec!["left".to_owned()],
                    repeat: false,
                },
            },
            Binding {
                input: ControllerButton::DpadRight,
                action: BindingAction::KeyChord {
                    keys: vec!["right".to_owned()],
                    repeat: false,
                },
            },
        ];

        for profile in AppConfig::default().profiles {
            assert_eq!(profile.bindings, expected);
            assert!(
                !profile
                    .bindings
                    .iter()
                    .any(|binding| binding.input == ControllerButton::Menu)
            );
        }
    }

    #[test]
    fn named_backtick_and_slash_shortcuts_are_supported() {
        assert!(is_supported_shortcut_key("backtick"));
        assert!(is_supported_shortcut_key("slash"));
    }

    #[test]
    fn duplicate_button_bindings_are_rejected() {
        let mut config = AppConfig::default();
        let duplicate = config.profiles[0].bindings[0].clone();
        config.profiles[0].bindings.push(duplicate);
        assert!(matches!(
            config.validate(),
            Err(ConfigError::DuplicateBinding { .. })
        ));
    }

    #[test]
    fn unsupported_shortcut_keys_are_rejected() {
        let mut config = AppConfig::default();
        config.profiles[0].bindings = vec![Binding {
            input: ControllerButton::X,
            action: BindingAction::KeyChord {
                keys: vec!["volume_up".to_owned()],
                repeat: false,
            },
        }];
        assert!(matches!(
            config.validate(),
            Err(ConfigError::UnsupportedShortcutKey { .. })
        ));
    }

    #[test]
    fn duplicate_shortcut_keys_are_rejected_case_insensitively() {
        let mut config = AppConfig::default();
        config.profiles[0].bindings = vec![Binding {
            input: ControllerButton::X,
            action: BindingAction::KeyChord {
                keys: vec!["control".to_owned(), "Control".to_owned()],
                repeat: false,
            },
        }];
        assert!(matches!(
            config.validate(),
            Err(ConfigError::DuplicateShortcutKey { .. })
        ));
    }
}
