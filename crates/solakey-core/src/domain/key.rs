use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Platform-agnostic logical keyboard keys that can be emitted by a `KeyEmitter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogicalKey {
    // Modifiers
    LeftCtrl,
    RightCtrl,
    LeftShift,
    RightShift,
    LeftAlt,
    RightAlt,
    LeftMeta,
    RightMeta,

    // Navigation & editing
    Enter,
    Esc,
    Backspace,
    Tab,
    Space,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,

    // Letters
    A, B, C, D, E, F, G, H, I, J, K, L, M,
    N, O, P, Q, R, S, T, U, V, W, X, Y, Z,

    // Digits
    Key0, Key1, Key2, Key3, Key4, Key5, Key6, Key7, Key8, Key9,

    // Function keys
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,

    // Punctuation
    Minus,
    Equal,
    LeftBrace,
    RightBrace,
    Backslash,
    Semicolon,
    Apostrophe,
    Grave,
    Comma,
    Dot,
    Slash,

    // Media
    VolumeUp,
    VolumeDown,
    Mute,
    PlayPause,
    NextSong,
    PrevSong,
}

impl LogicalKey {
    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            LogicalKey::LeftCtrl
                | LogicalKey::RightCtrl
                | LogicalKey::LeftShift
                | LogicalKey::RightShift
                | LogicalKey::LeftAlt
                | LogicalKey::RightAlt
                | LogicalKey::LeftMeta
                | LogicalKey::RightMeta
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            LogicalKey::LeftCtrl => "Ctrl",
            LogicalKey::RightCtrl => "RCtrl",
            LogicalKey::LeftShift => "Shift",
            LogicalKey::RightShift => "RShift",
            LogicalKey::LeftAlt => "Alt",
            LogicalKey::RightAlt => "RAlt",
            LogicalKey::LeftMeta => "Super",
            LogicalKey::RightMeta => "RSuper",
            LogicalKey::Enter => "Enter",
            LogicalKey::Esc => "Esc",
            LogicalKey::Backspace => "Backspace",
            LogicalKey::Tab => "Tab",
            LogicalKey::Space => "Space",
            LogicalKey::Delete => "Delete",
            LogicalKey::Insert => "Insert",
            LogicalKey::Home => "Home",
            LogicalKey::End => "End",
            LogicalKey::PageUp => "PageUp",
            LogicalKey::PageDown => "PageDown",
            LogicalKey::Up => "Up",
            LogicalKey::Down => "Down",
            LogicalKey::Left => "Left",
            LogicalKey::Right => "Right",
            LogicalKey::A => "A", LogicalKey::B => "B", LogicalKey::C => "C",
            LogicalKey::D => "D", LogicalKey::E => "E", LogicalKey::F => "F",
            LogicalKey::G => "G", LogicalKey::H => "H", LogicalKey::I => "I",
            LogicalKey::J => "J", LogicalKey::K => "K", LogicalKey::L => "L",
            LogicalKey::M => "M", LogicalKey::N => "N", LogicalKey::O => "O",
            LogicalKey::P => "P", LogicalKey::Q => "Q", LogicalKey::R => "R",
            LogicalKey::S => "S", LogicalKey::T => "T", LogicalKey::U => "U",
            LogicalKey::V => "V", LogicalKey::W => "W", LogicalKey::X => "X",
            LogicalKey::Y => "Y", LogicalKey::Z => "Z",
            LogicalKey::Key0 => "0", LogicalKey::Key1 => "1", LogicalKey::Key2 => "2",
            LogicalKey::Key3 => "3", LogicalKey::Key4 => "4", LogicalKey::Key5 => "5",
            LogicalKey::Key6 => "6", LogicalKey::Key7 => "7", LogicalKey::Key8 => "8",
            LogicalKey::Key9 => "9",
            LogicalKey::F1 => "F1", LogicalKey::F2 => "F2", LogicalKey::F3 => "F3",
            LogicalKey::F4 => "F4", LogicalKey::F5 => "F5", LogicalKey::F6 => "F6",
            LogicalKey::F7 => "F7", LogicalKey::F8 => "F8", LogicalKey::F9 => "F9",
            LogicalKey::F10 => "F10", LogicalKey::F11 => "F11", LogicalKey::F12 => "F12",
            LogicalKey::Minus => "-",
            LogicalKey::Equal => "=",
            LogicalKey::LeftBrace => "[",
            LogicalKey::RightBrace => "]",
            LogicalKey::Backslash => "\\",
            LogicalKey::Semicolon => ";",
            LogicalKey::Apostrophe => "'",
            LogicalKey::Grave => "`",
            LogicalKey::Comma => ",",
            LogicalKey::Dot => ".",
            LogicalKey::Slash => "/",
            LogicalKey::VolumeUp => "VolumeUp",
            LogicalKey::VolumeDown => "VolumeDown",
            LogicalKey::Mute => "Mute",
            LogicalKey::PlayPause => "PlayPause",
            LogicalKey::NextSong => "NextSong",
            LogicalKey::PrevSong => "PrevSong",
        }
    }
}

impl FromStr for LogicalKey {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let norm = s.trim().to_ascii_lowercase();
        let key = match norm.as_str() {
            "ctrl" | "lctrl" | "leftctrl" | "control" => LogicalKey::LeftCtrl,
            "rctrl" | "rightctrl" => LogicalKey::RightCtrl,
            "shift" | "lshift" | "leftshift" => LogicalKey::LeftShift,
            "rshift" | "rightshift" => LogicalKey::RightShift,
            "alt" | "lalt" | "leftalt" | "option" => LogicalKey::LeftAlt,
            "ralt" | "rightalt" => LogicalKey::RightAlt,
            "super" | "meta" | "cmd" | "win" | "lmeta" | "leftmeta" => LogicalKey::LeftMeta,
            "rsuper" | "rmeta" | "rightmeta" => LogicalKey::RightMeta,
            "enter" | "return" => LogicalKey::Enter,
            "esc" | "escape" => LogicalKey::Esc,
            "backspace" | "bs" => LogicalKey::Backspace,
            "tab" => LogicalKey::Tab,
            "space" => LogicalKey::Space,
            "delete" | "del" => LogicalKey::Delete,
            "insert" | "ins" => LogicalKey::Insert,
            "home" => LogicalKey::Home,
            "end" => LogicalKey::End,
            "pageup" | "pgup" => LogicalKey::PageUp,
            "pagedown" | "pgdn" => LogicalKey::PageDown,
            "up" => LogicalKey::Up,
            "down" => LogicalKey::Down,
            "left" => LogicalKey::Left,
            "right" => LogicalKey::Right,
            "a" => LogicalKey::A, "b" => LogicalKey::B, "c" => LogicalKey::C,
            "d" => LogicalKey::D, "e" => LogicalKey::E, "f" => LogicalKey::F,
            "g" => LogicalKey::G, "h" => LogicalKey::H, "i" => LogicalKey::I,
            "j" => LogicalKey::J, "k" => LogicalKey::K, "l" => LogicalKey::L,
            "m" => LogicalKey::M, "n" => LogicalKey::N, "o" => LogicalKey::O,
            "p" => LogicalKey::P, "q" => LogicalKey::Q, "r" => LogicalKey::R,
            "s" => LogicalKey::S, "t" => LogicalKey::T, "u" => LogicalKey::U,
            "v" => LogicalKey::V, "w" => LogicalKey::W, "x" => LogicalKey::X,
            "y" => LogicalKey::Y, "z" => LogicalKey::Z,
            "0" => LogicalKey::Key0, "1" => LogicalKey::Key1, "2" => LogicalKey::Key2,
            "3" => LogicalKey::Key3, "4" => LogicalKey::Key4, "5" => LogicalKey::Key5,
            "6" => LogicalKey::Key6, "7" => LogicalKey::Key7, "8" => LogicalKey::Key8,
            "9" => LogicalKey::Key9,
            "f1" => LogicalKey::F1, "f2" => LogicalKey::F2, "f3" => LogicalKey::F3,
            "f4" => LogicalKey::F4, "f5" => LogicalKey::F5, "f6" => LogicalKey::F6,
            "f7" => LogicalKey::F7, "f8" => LogicalKey::F8, "f9" => LogicalKey::F9,
            "f10" => LogicalKey::F10, "f11" => LogicalKey::F11, "f12" => LogicalKey::F12,
            "-" | "minus" => LogicalKey::Minus,
            "=" | "equal" => LogicalKey::Equal,
            "[" | "leftbrace" => LogicalKey::LeftBrace,
            "]" | "rightbrace" => LogicalKey::RightBrace,
            "\\" | "backslash" => LogicalKey::Backslash,
            ";" | "semicolon" => LogicalKey::Semicolon,
            "'" | "apostrophe" => LogicalKey::Apostrophe,
            "`" | "grave" => LogicalKey::Grave,
            "," | "comma" => LogicalKey::Comma,
            "." | "dot" => LogicalKey::Dot,
            "/" | "slash" => LogicalKey::Slash,
            "volumeup" | "volup" => LogicalKey::VolumeUp,
            "volumedown" | "voldown" => LogicalKey::VolumeDown,
            "mute" => LogicalKey::Mute,
            "playpause" | "play" => LogicalKey::PlayPause,
            "nextsong" | "next" => LogicalKey::NextSong,
            "prevsong" | "prev" => LogicalKey::PrevSong,
            _ => return Err(anyhow!("unknown logical key: {s}")),
        };
        Ok(key)
    }
}

/// A combination of one or more logical keys (e.g. `Ctrl+Shift+V` or `Enter`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyCombo {
    pub keys: Vec<LogicalKey>,
}

impl KeyCombo {
    pub fn single(key: LogicalKey) -> Self {
        Self { keys: vec![key] }
    }

    pub fn new(keys: Vec<LogicalKey>) -> Self {
        Self { keys }
    }

    /// Parse human-readable combo string like `"Ctrl+Shift+V"` or `"Enter"`.
    pub fn parse(spec: &str) -> Result<Self> {
        let mut keys = Vec::new();
        for part in spec.split('+') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                keys.push(LogicalKey::from_str(trimmed)?);
            }
        }
        if keys.is_empty() {
            return Err(anyhow!("empty key combo"));
        }
        Ok(Self { keys })
    }
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let joined: Vec<&str> = self.keys.iter().map(|k| k.label()).collect();
        f.write_str(&joined.join("+"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_combo() {
        let combo = KeyCombo::parse("Ctrl+Shift+V").unwrap();
        assert_eq!(
            combo.keys,
            vec![LogicalKey::LeftCtrl, LogicalKey::LeftShift, LogicalKey::V]
        );
        assert_eq!(combo.to_string(), "Ctrl+Shift+V");
    }
}
