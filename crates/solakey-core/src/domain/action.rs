use serde::{Deserialize, Serialize};

use super::key::KeyCombo;

/// How `VoiceDictate` submits text after committing it via the input method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DictationSubmitMode {
    /// Only commit text; user manually presses Enter / OK button.
    #[default]
    Manual,
    /// Always press `combo` (e.g. `Enter` or `Ctrl+Enter`) shortly after committing text.
    Always { combo: KeyCombo },
    /// Trigger `combo` only when the transcription ends with one of `keywords` (stripping the keyword).
    Keyword {
        keywords: Vec<String>,
        combo: KeyCombo,
    },
}

/// Action executed when a remote button trigger fires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Do nothing (swallow the key if device is grabbed).
    None,
    /// Press and immediately release a key combination.
    TapKey { combo: KeyCombo },
    /// Hold the key combination while the remote button is held down, release on button up.
    /// Ideal for push-to-talk shortcuts in third-party voice tools.
    HoldKey { combo: KeyCombo },
    /// Open the remote microphone while held (and optionally hold a companion key combo).
    VoiceHold {
        #[serde(default)]
        also_hold: Option<KeyCombo>,
    },
    /// Toggle the remote microphone open/closed on each click.
    VoiceToggle,
    /// Hold to record speech, transcribe locally (SenseVoice), and commit via native input method (IBus).
    VoiceDictate {
        #[serde(default)]
        submit: DictationSubmitMode,
    },
    /// Switch to the next mapping profile.
    SwitchProfile,
    /// Launch a desktop application (Linux: `.desktop` ID, macOS: bundle ID / app path).
    LaunchApp {
        app_id: String,
        #[serde(default)]
        display_name: String,
    },
    /// Execute a shell command asynchronously.
    RunCommand {
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

/// Per-button mapping supporting short click and optional long press.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonBinding {
    pub click: Action,
    #[serde(default)]
    pub long_press: Option<Action>,
}

impl ButtonBinding {
    pub fn click_only(action: Action) -> Self {
        Self {
            click: action,
            long_press: None,
        }
    }

    pub fn with_long_press(click: Action, long_press: Action) -> Self {
        Self {
            click,
            long_press: Some(long_press),
        }
    }
}
