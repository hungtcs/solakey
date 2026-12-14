pub mod action;
pub mod button;
pub mod config;
pub mod key;

pub use action::{Action, ButtonBinding, DictationSubmitMode};
pub use button::{ButtonInputEvent, RemoteButton};
pub use config::{AppConfig, AsrConfig, AudioConfig, DeviceConfig, Profile};
pub use key::{KeyCombo, LogicalKey};

/// High-level device metadata exposed to UIs / frontends.
#[derive(Debug, Clone)]
pub struct RemoteDeviceInfo {
    pub name: String,
    pub id: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

/// Real-time audio level metrics (0.0 ..= 1.0) for VU meters and future VAD/ASR.
#[derive(Debug, Clone, Copy, Default)]
pub struct AudioLevel {
    pub peak: f32,
    pub rms: f32,
}

/// Complete point-in-time state snapshot for UIs to hydrate immediately upon opening.
#[derive(Debug, Clone)]
pub struct EngineSnapshot {
    pub active_profile: String,
    pub remote: Option<RemoteDeviceInfo>,
    pub input_connected: bool,
    pub input_device_name: Option<String>,
    pub virtual_mic_name: Option<String>,
    pub mic_active: bool,
    pub last_audio_level: AudioLevel,
}

/// Events broadcast by the core engine for any frontend (GTK4, SwiftUI, CLI, Tray).
#[derive(Debug, Clone)]
pub enum EngineEvent {
    RemoteConnected(RemoteDeviceInfo),
    RemoteDisconnected,
    InputConnected {
        name: String,
        path: String,
    },
    InputDisconnected,
    BatteryUpdated(u8),
    ButtonActivity {
        button: RemoteButton,
        pressed: bool,
    },
    ActionTriggered {
        button: RemoteButton,
        description: String,
    },
    ProfileChanged(String),
    ConfigUpdated,
    MicStateChanged {
        active: bool,
    },
    AudioLevelUpdated(AudioLevel),
    TranscriptionCompleted(String),
    Error(String),
}

/// Commands that any frontend can send to the core engine.
#[derive(Debug, Clone)]
pub enum EngineCommand {
    ReloadConfig(AppConfig),
    SwitchProfile(String),
    SetMicActive(bool),
    ReloadAsr,
    Shutdown,
}
