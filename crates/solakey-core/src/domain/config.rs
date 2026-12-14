use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::action::{Action, ButtonBinding};
use super::button::RemoteButton;
use super::key::{KeyCombo, LogicalKey};

/// A named mapping profile (e.g. "Vibe Coding", "Media").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub bindings: BTreeMap<String, ButtonBinding>,
}

impl Profile {
    pub fn get_binding(&self, button: RemoteButton) -> Option<&ButtonBinding> {
        let key = button_config_key(button);
        self.bindings.get(&key)
    }

    pub fn set_binding(&mut self, button: RemoteButton, binding: ButtonBinding) {
        self.bindings.insert(button_config_key(button), binding);
    }
}

/// Stable string key for TOML tables (e.g. `"select"`, `"app1"`, `"custom_588"`).
pub fn button_config_key(button: RemoteButton) -> String {
    match button {
        RemoteButton::Select => "select".into(),
        RemoteButton::Up => "up".into(),
        RemoteButton::Down => "down".into(),
        RemoteButton::Left => "left".into(),
        RemoteButton::Right => "right".into(),
        RemoteButton::Back => "back".into(),
        RemoteButton::Home => "home".into(),
        RemoteButton::Voice => "voice".into(),
        RemoteButton::Mute => "mute".into(),
        RemoteButton::VolumeUp => "volume_up".into(),
        RemoteButton::VolumeDown => "volume_down".into(),
        RemoteButton::Power => "power".into(),
        RemoteButton::Input => "input".into(),
        RemoteButton::App1 => "app1".into(),
        RemoteButton::App2 => "app2".into(),
        RemoteButton::Custom(c) => format!("custom_{c}"),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConfig {
    /// Optional preferred Bluetooth MAC address (auto-detects connected ATVV remote if omitted).
    #[serde(default)]
    pub preferred_mac: Option<String>,
    /// Exclusively grab the remote's input device so the OS doesn't also process raw keys.
    #[serde(default = "default_true")]
    pub grab_input: bool,
    /// Long-press threshold in milliseconds.
    #[serde(default = "default_long_press_ms")]
    pub long_press_ms: u64,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            preferred_mac: None,
            grab_input: true,
            long_press_ms: default_long_press_ms(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioConfig {
    /// Enable the virtual microphone sink (e.g. PipeWire `Audio/Source`).
    #[serde(default = "default_true")]
    pub enable_virtual_mic: bool,
    /// Display name of the virtual microphone in system sound settings.
    #[serde(default = "default_mic_name")]
    pub virtual_mic_name: String,
    /// Sample rate in Hz (Chromecast Remote ATVV v1.0 uses 16000 Hz).
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enable_virtual_mic: true,
            virtual_mic_name: default_mic_name(),
            sample_rate: default_sample_rate(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsrConfig {
    /// Enable local offline speech recognition (SenseVoice via sherpa-onnx).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Optional custom path to SenseVoice model directory (auto-discovers ~/.local/share/solakey/models/* if omitted).
    #[serde(default)]
    pub model_dir: Option<String>,
    /// Recognition language ("auto", "zh", "en", "ja", "ko", "yue").
    #[serde(default = "default_asr_language")]
    pub language: String,
    /// CPU threads used for ONNX inference.
    #[serde(default = "default_asr_threads")]
    pub num_threads: usize,
}

impl Default for AsrConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            model_dir: None,
            language: default_asr_language(),
            num_threads: default_asr_threads(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_profile_name")]
    pub active_profile: String,
    #[serde(default)]
    pub device: DeviceConfig,
    #[serde(default)]
    pub audio: AudioConfig,
    #[serde(default)]
    pub asr: AsrConfig,
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

fn default_true() -> bool {
    true
}
fn default_long_press_ms() -> u64 {
    450
}
fn default_mic_name() -> String {
    "SolaKey Remote Mic".into()
}
fn default_sample_rate() -> u32 {
    16_000
}
fn default_asr_language() -> String {
    "auto".into()
}
fn default_asr_threads() -> usize {
    4
}
fn default_profile_name() -> String {
    "Vibe Coding".into()
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut vibe = Profile {
            name: "Vibe Coding".into(),
            bindings: BTreeMap::new(),
        };
        vibe.set_binding(
            RemoteButton::Voice,
            ButtonBinding::click_only(Action::VoiceHold { also_hold: None }),
        );
        vibe.set_binding(
            RemoteButton::Select,
            ButtonBinding::with_long_press(
                Action::TapKey {
                    combo: KeyCombo::single(LogicalKey::Enter),
                },
                Action::TapKey {
                    combo: KeyCombo::new(vec![LogicalKey::LeftShift, LogicalKey::Tab]),
                },
            ),
        );
        vibe.set_binding(
            RemoteButton::Up,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Up),
            }),
        );
        vibe.set_binding(
            RemoteButton::Down,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Down),
            }),
        );
        vibe.set_binding(
            RemoteButton::Left,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Left),
            }),
        );
        vibe.set_binding(
            RemoteButton::Right,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Right),
            }),
        );
        vibe.set_binding(
            RemoteButton::Back,
            ButtonBinding::with_long_press(
                Action::TapKey {
                    combo: KeyCombo::single(LogicalKey::Esc),
                },
                Action::TapKey {
                    combo: KeyCombo::new(vec![LogicalKey::LeftCtrl, LogicalKey::C]),
                },
            ),
        );
        vibe.set_binding(
            RemoteButton::Home,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Tab),
            }),
        );
        vibe.set_binding(
            RemoteButton::VolumeUp,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::PageUp),
            }),
        );
        vibe.set_binding(
            RemoteButton::VolumeDown,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::PageDown),
            }),
        );
        vibe.set_binding(
            RemoteButton::Mute,
            ButtonBinding::click_only(Action::VoiceToggle),
        );
        vibe.set_binding(
            RemoteButton::Input,
            ButtonBinding::click_only(Action::SwitchProfile),
        );

        let mut media = Profile {
            name: "Media".into(),
            bindings: BTreeMap::new(),
        };
        media.set_binding(
            RemoteButton::Select,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::PlayPause),
            }),
        );
        media.set_binding(
            RemoteButton::VolumeUp,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::VolumeUp),
            }),
        );
        media.set_binding(
            RemoteButton::VolumeDown,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::VolumeDown),
            }),
        );
        media.set_binding(
            RemoteButton::Mute,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Mute),
            }),
        );
        media.set_binding(
            RemoteButton::Left,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::PrevSong),
            }),
        );
        media.set_binding(
            RemoteButton::Right,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::NextSong),
            }),
        );
        media.set_binding(
            RemoteButton::Input,
            ButtonBinding::click_only(Action::SwitchProfile),
        );

        Self {
            active_profile: "Vibe Coding".into(),
            device: DeviceConfig::default(),
            audio: AudioConfig::default(),
            asr: AsrConfig::default(),
            profiles: vec![vibe, media],
        }
    }
}

impl AppConfig {
    pub fn default_path() -> Result<PathBuf> {
        let base = dirs::config_dir().context("cannot determine user config directory")?;
        Ok(base.join("solakey").join("config.toml"))
    }

    pub fn load_or_create(path: &Path) -> Result<Self> {
        if path.exists() {
            let content = fs::read_to_string(path)
                .with_context(|| format!("failed to read config {}", path.display()))?;
            let cfg: Self = toml::from_str(&content)
                .with_context(|| format!("failed to parse TOML config {}", path.display()))?;
            Ok(cfg)
        } else {
            let cfg = Self::default();
            cfg.save(path)?;
            Ok(cfg)
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = toml::to_string_pretty(self)?;
        fs::write(path, body)
            .with_context(|| format!("failed to write config {}", path.display()))?;
        Ok(())
    }

    pub fn current_profile(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|p| p.name == self.active_profile)
            .or_else(|| self.profiles.first())
    }

    pub fn cycle_profile(&mut self) -> Option<&str> {
        if self.profiles.is_empty() {
            return None;
        }
        let idx = self
            .profiles
            .iter()
            .position(|p| p.name == self.active_profile)
            .unwrap_or(0);
        let next = (idx + 1) % self.profiles.len();
        self.active_profile = self.profiles[next].name.clone();
        Some(&self.active_profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_roundtrips_toml() {
        let cfg = AppConfig::default();
        let text = toml::to_string_pretty(&cfg).unwrap();
        let parsed: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(parsed.active_profile, "Vibe Coding");
        assert_eq!(parsed.profiles.len(), 2);
    }
}
