use serde::{Deserialize, Serialize};
use std::fmt;

/// Normalized physical remote buttons (platform-agnostic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteButton {
    Select,
    Up,
    Down,
    Left,
    Right,
    Back,
    Home,
    Voice,
    Mute,
    VolumeUp,
    VolumeDown,
    Power,
    Input,
    App1, // e.g. YouTube (Chromecast code 588)
    App2, // e.g. Netflix (Chromecast code 589)
    Custom(u16),
}

impl RemoteButton {
    /// Ordered list of standard buttons for UI display & default profiles.
    pub const ALL_STANDARD: &'static [RemoteButton] = &[
        RemoteButton::Voice,
        RemoteButton::Select,
        RemoteButton::Up,
        RemoteButton::Down,
        RemoteButton::Left,
        RemoteButton::Right,
        RemoteButton::Back,
        RemoteButton::Home,
        RemoteButton::Mute,
        RemoteButton::VolumeUp,
        RemoteButton::VolumeDown,
        RemoteButton::App1,
        RemoteButton::App2,
        RemoteButton::Power,
        RemoteButton::Input,
    ];

    pub fn display_name(&self) -> String {
        match self {
            RemoteButton::Select => "OK / Select".into(),
            RemoteButton::Up => "Up".into(),
            RemoteButton::Down => "Down".into(),
            RemoteButton::Left => "Left".into(),
            RemoteButton::Right => "Right".into(),
            RemoteButton::Back => "Back".into(),
            RemoteButton::Home => "Home".into(),
            RemoteButton::Voice => "Voice (Assistant)".into(),
            RemoteButton::Mute => "Mute".into(),
            RemoteButton::VolumeUp => "Volume +".into(),
            RemoteButton::VolumeDown => "Volume -".into(),
            RemoteButton::Power => "Power".into(),
            RemoteButton::Input => "Input / TV".into(),
            RemoteButton::App1 => "App 1 (YouTube)".into(),
            RemoteButton::App2 => "App 2 (Netflix)".into(),
            RemoteButton::Custom(code) => format!("Custom ({code})"),
        }
    }
}

impl fmt::Display for RemoteButton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_name())
    }
}

/// Raw press/release event emitted by an `InputSource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonInputEvent {
    Pressed(RemoteButton),
    Released(RemoteButton),
}
