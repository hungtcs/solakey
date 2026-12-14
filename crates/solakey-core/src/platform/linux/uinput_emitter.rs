//! Linux uinput virtual keyboard implementing `KeyEmitter`.

use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use tracing::debug;

use crate::domain::{KeyCombo, LogicalKey};
use crate::traits::KeyEmitter;

pub struct UinputKeyEmitter {
    device: Mutex<VirtualDevice>,
}

impl UinputKeyEmitter {
    pub fn new() -> Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for lk in ALL_LOGICAL_KEYS {
            keys.insert(to_evdev_keycode(*lk));
        }

        let device = VirtualDevice::builder()
            .context("failed to open /dev/uinput (check 70-solakey.rules permissions)")?
            .name("SolaKey Virtual Keyboard")
            .with_keys(&keys)?
            .build()
            .context("failed to create uinput virtual keyboard")?;

        Ok(Self {
            device: Mutex::new(device),
        })
    }

    fn emit_key(&self, code: KeyCode, pressed: bool) -> Result<()> {
        let mut dev = self.device.lock().unwrap();
        let ev = InputEvent::new(EventType::KEY.0, code.0, if pressed { 1 } else { 0 });
        dev.emit(&[ev])?;
        Ok(())
    }
}

impl KeyEmitter for UinputKeyEmitter {
    fn tap_combo(&self, combo: &KeyCombo) -> Result<()> {
        debug!("uinput tap: {combo}");
        self.press_combo(combo)?;
        // Tiny delay ensures Wayland compositors process modifier + key order reliably.
        thread::sleep(Duration::from_millis(12));
        self.release_combo(combo)?;
        Ok(())
    }

    fn press_combo(&self, combo: &KeyCombo) -> Result<()> {
        debug!("uinput press: {combo}");
        for &k in &combo.keys {
            self.emit_key(to_evdev_keycode(k), true)?;
        }
        Ok(())
    }

    fn release_combo(&self, combo: &KeyCombo) -> Result<()> {
        debug!("uinput release: {combo}");
        for &k in combo.keys.iter().rev() {
            self.emit_key(to_evdev_keycode(k), false)?;
        }
        Ok(())
    }
}

pub fn to_evdev_keycode(key: LogicalKey) -> KeyCode {
    match key {
        LogicalKey::LeftCtrl => KeyCode::KEY_LEFTCTRL,
        LogicalKey::RightCtrl => KeyCode::KEY_RIGHTCTRL,
        LogicalKey::LeftShift => KeyCode::KEY_LEFTSHIFT,
        LogicalKey::RightShift => KeyCode::KEY_RIGHTSHIFT,
        LogicalKey::LeftAlt => KeyCode::KEY_LEFTALT,
        LogicalKey::RightAlt => KeyCode::KEY_RIGHTALT,
        LogicalKey::LeftMeta => KeyCode::KEY_LEFTMETA,
        LogicalKey::RightMeta => KeyCode::KEY_RIGHTMETA,
        LogicalKey::Enter => KeyCode::KEY_ENTER,
        LogicalKey::Esc => KeyCode::KEY_ESC,
        LogicalKey::Backspace => KeyCode::KEY_BACKSPACE,
        LogicalKey::Tab => KeyCode::KEY_TAB,
        LogicalKey::Space => KeyCode::KEY_SPACE,
        LogicalKey::Delete => KeyCode::KEY_DELETE,
        LogicalKey::Insert => KeyCode::KEY_INSERT,
        LogicalKey::Home => KeyCode::KEY_HOME,
        LogicalKey::End => KeyCode::KEY_END,
        LogicalKey::PageUp => KeyCode::KEY_PAGEUP,
        LogicalKey::PageDown => KeyCode::KEY_PAGEDOWN,
        LogicalKey::Up => KeyCode::KEY_UP,
        LogicalKey::Down => KeyCode::KEY_DOWN,
        LogicalKey::Left => KeyCode::KEY_LEFT,
        LogicalKey::Right => KeyCode::KEY_RIGHT,
        LogicalKey::A => KeyCode::KEY_A,
        LogicalKey::B => KeyCode::KEY_B,
        LogicalKey::C => KeyCode::KEY_C,
        LogicalKey::D => KeyCode::KEY_D,
        LogicalKey::E => KeyCode::KEY_E,
        LogicalKey::F => KeyCode::KEY_F,
        LogicalKey::G => KeyCode::KEY_G,
        LogicalKey::H => KeyCode::KEY_H,
        LogicalKey::I => KeyCode::KEY_I,
        LogicalKey::J => KeyCode::KEY_J,
        LogicalKey::K => KeyCode::KEY_K,
        LogicalKey::L => KeyCode::KEY_L,
        LogicalKey::M => KeyCode::KEY_M,
        LogicalKey::N => KeyCode::KEY_N,
        LogicalKey::O => KeyCode::KEY_O,
        LogicalKey::P => KeyCode::KEY_P,
        LogicalKey::Q => KeyCode::KEY_Q,
        LogicalKey::R => KeyCode::KEY_R,
        LogicalKey::S => KeyCode::KEY_S,
        LogicalKey::T => KeyCode::KEY_T,
        LogicalKey::U => KeyCode::KEY_U,
        LogicalKey::V => KeyCode::KEY_V,
        LogicalKey::W => KeyCode::KEY_W,
        LogicalKey::X => KeyCode::KEY_X,
        LogicalKey::Y => KeyCode::KEY_Y,
        LogicalKey::Z => KeyCode::KEY_Z,
        LogicalKey::Key0 => KeyCode::KEY_0,
        LogicalKey::Key1 => KeyCode::KEY_1,
        LogicalKey::Key2 => KeyCode::KEY_2,
        LogicalKey::Key3 => KeyCode::KEY_3,
        LogicalKey::Key4 => KeyCode::KEY_4,
        LogicalKey::Key5 => KeyCode::KEY_5,
        LogicalKey::Key6 => KeyCode::KEY_6,
        LogicalKey::Key7 => KeyCode::KEY_7,
        LogicalKey::Key8 => KeyCode::KEY_8,
        LogicalKey::Key9 => KeyCode::KEY_9,
        LogicalKey::F1 => KeyCode::KEY_F1,
        LogicalKey::F2 => KeyCode::KEY_F2,
        LogicalKey::F3 => KeyCode::KEY_F3,
        LogicalKey::F4 => KeyCode::KEY_F4,
        LogicalKey::F5 => KeyCode::KEY_F5,
        LogicalKey::F6 => KeyCode::KEY_F6,
        LogicalKey::F7 => KeyCode::KEY_F7,
        LogicalKey::F8 => KeyCode::KEY_F8,
        LogicalKey::F9 => KeyCode::KEY_F9,
        LogicalKey::F10 => KeyCode::KEY_F10,
        LogicalKey::F11 => KeyCode::KEY_F11,
        LogicalKey::F12 => KeyCode::KEY_F12,
        LogicalKey::Minus => KeyCode::KEY_MINUS,
        LogicalKey::Equal => KeyCode::KEY_EQUAL,
        LogicalKey::LeftBrace => KeyCode::KEY_LEFTBRACE,
        LogicalKey::RightBrace => KeyCode::KEY_RIGHTBRACE,
        LogicalKey::Backslash => KeyCode::KEY_BACKSLASH,
        LogicalKey::Semicolon => KeyCode::KEY_SEMICOLON,
        LogicalKey::Apostrophe => KeyCode::KEY_APOSTROPHE,
        LogicalKey::Grave => KeyCode::KEY_GRAVE,
        LogicalKey::Comma => KeyCode::KEY_COMMA,
        LogicalKey::Dot => KeyCode::KEY_DOT,
        LogicalKey::Slash => KeyCode::KEY_SLASH,
        LogicalKey::VolumeUp => KeyCode::KEY_VOLUMEUP,
        LogicalKey::VolumeDown => KeyCode::KEY_VOLUMEDOWN,
        LogicalKey::Mute => KeyCode::KEY_MUTE,
        LogicalKey::PlayPause => KeyCode::KEY_PLAYPAUSE,
        LogicalKey::NextSong => KeyCode::KEY_NEXTSONG,
        LogicalKey::PrevSong => KeyCode::KEY_PREVIOUSSONG,
    }
}

const ALL_LOGICAL_KEYS: &[LogicalKey] = &[
    LogicalKey::LeftCtrl, LogicalKey::RightCtrl, LogicalKey::LeftShift, LogicalKey::RightShift,
    LogicalKey::LeftAlt, LogicalKey::RightAlt, LogicalKey::LeftMeta, LogicalKey::RightMeta,
    LogicalKey::Enter, LogicalKey::Esc, LogicalKey::Backspace, LogicalKey::Tab,
    LogicalKey::Space, LogicalKey::Delete, LogicalKey::Insert, LogicalKey::Home,
    LogicalKey::End, LogicalKey::PageUp, LogicalKey::PageDown, LogicalKey::Up,
    LogicalKey::Down, LogicalKey::Left, LogicalKey::Right,
    LogicalKey::A, LogicalKey::B, LogicalKey::C, LogicalKey::D, LogicalKey::E, LogicalKey::F,
    LogicalKey::G, LogicalKey::H, LogicalKey::I, LogicalKey::J, LogicalKey::K, LogicalKey::L,
    LogicalKey::M, LogicalKey::N, LogicalKey::O, LogicalKey::P, LogicalKey::Q, LogicalKey::R,
    LogicalKey::S, LogicalKey::T, LogicalKey::U, LogicalKey::V, LogicalKey::W, LogicalKey::X,
    LogicalKey::Y, LogicalKey::Z,
    LogicalKey::Key0, LogicalKey::Key1, LogicalKey::Key2, LogicalKey::Key3, LogicalKey::Key4,
    LogicalKey::Key5, LogicalKey::Key6, LogicalKey::Key7, LogicalKey::Key8, LogicalKey::Key9,
    LogicalKey::F1, LogicalKey::F2, LogicalKey::F3, LogicalKey::F4, LogicalKey::F5, LogicalKey::F6,
    LogicalKey::F7, LogicalKey::F8, LogicalKey::F9, LogicalKey::F10, LogicalKey::F11, LogicalKey::F12,
    LogicalKey::Minus, LogicalKey::Equal, LogicalKey::LeftBrace, LogicalKey::RightBrace,
    LogicalKey::Backslash, LogicalKey::Semicolon, LogicalKey::Apostrophe, LogicalKey::Grave,
    LogicalKey::Comma, LogicalKey::Dot, LogicalKey::Slash,
    LogicalKey::VolumeUp, LogicalKey::VolumeDown, LogicalKey::Mute,
    LogicalKey::PlayPause, LogicalKey::NextSong, LogicalKey::PrevSong,
];
