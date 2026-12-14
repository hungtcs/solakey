//! Platform-agnostic core runtime engine.
//!
//! Coordinates button remapping, voice stream routing, profile switching,
//! sticky-key safety, live state snapshots, and broadcasts `EngineEvent`s
//! to any attached frontend (GTK4, macOS UI, CLI).

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use tokio::sync::{broadcast, mpsc};
use tracing::{debug, info, warn};

use crate::audio::{AudioPipeline, AtvvEvent};
use crate::domain::{
    AppConfig, AudioLevel, ButtonInputEvent, EngineCommand, EngineEvent, EngineSnapshot,
    RemoteButton, RemoteDeviceInfo,
};
use crate::remap::{ButtonRemapper, RemapEffect};
use crate::traits::KeyEmitter;

/// Trait abstracting host-side microphone open/close commands (e.g. BLE ATVV TX).
pub trait MicTransportControl: Send + Sync {
    fn open_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>>;
    fn close_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>>;
}

/// Messages fed from the platform voice supervisor into the core engine.
#[derive(Debug, Clone)]
pub enum VoiceTransportMessage {
    Connected(RemoteDeviceInfo),
    Disconnected,
    Battery(u8),
    Atvv(AtvvEvent),
}

/// Messages fed from the platform input supervisor into the core engine.
#[derive(Debug, Clone)]
pub enum InputTransportMessage {
    Connected { name: String, path: String },
    Disconnected,
    Button(ButtonInputEvent),
}

/// Frontend-facing handle to control the running engine and subscribe to live events.
#[derive(Clone)]
pub struct EngineHandle {
    config: Arc<RwLock<AppConfig>>,
    snapshot: Arc<RwLock<EngineSnapshot>>,
    cmd_tx: mpsc::Sender<EngineCommand>,
    event_tx: broadcast::Sender<EngineEvent>,
}

impl EngineHandle {
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.event_tx.subscribe()
    }

    pub async fn send_command(&self, cmd: EngineCommand) -> Result<()> {
        self.cmd_tx
            .send(cmd)
            .await
            .map_err(|_| anyhow::anyhow!("engine stopped"))
    }

    pub fn config(&self) -> AppConfig {
        self.config.read().unwrap().clone()
    }

    /// Return a complete point-in-time state snapshot for immediate UI hydration.
    pub fn snapshot(&self) -> EngineSnapshot {
        self.snapshot.read().unwrap().clone()
    }

    /// Persist a new configuration to disk and live-reload it into the running engine.
    pub async fn save_and_reload_config(&self, path: &Path, new_cfg: AppConfig) -> Result<()> {
        new_cfg.save(path)?;
        self.send_command(EngineCommand::ReloadConfig(new_cfg)).await
    }
}

pub struct EngineRuntimeInputs {
    pub config: AppConfig,
    pub virtual_mic_name: Option<String>,
    pub key_emitter: Arc<dyn KeyEmitter>,
    pub audio_pipeline: AudioPipeline,
    pub mic_control: Option<Arc<dyn MicTransportControl>>,
    pub input_rx: mpsc::Receiver<InputTransportMessage>,
    pub voice_rx: mpsc::Receiver<VoiceTransportMessage>,
}

/// Spawn the platform-agnostic core engine loop on the current Tokio runtime.
pub fn spawn_engine(inputs: EngineRuntimeInputs) -> EngineHandle {
    let EngineRuntimeInputs {
        config: initial_config,
        virtual_mic_name,
        key_emitter,
        audio_pipeline,
        mic_control,
        mut input_rx,
        mut voice_rx,
    } = inputs;

    let initial_snapshot = EngineSnapshot {
        active_profile: initial_config.active_profile.clone(),
        remote: None,
        input_connected: false,
        input_device_name: None,
        virtual_mic_name,
        mic_active: false,
        last_audio_level: AudioLevel::default(),
    };

    let config = Arc::new(RwLock::new(initial_config));
    let snapshot = Arc::new(RwLock::new(initial_snapshot));
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<EngineCommand>(32);
    let (event_tx, _) = broadcast::channel::<EngineEvent>(256);

    let handle = EngineHandle {
        config: config.clone(),
        snapshot: snapshot.clone(),
        cmd_tx,
        event_tx: event_tx.clone(),
    };

    tokio::spawn(async move {
        let initial_lp = config.read().unwrap().device.long_press_ms;
        let mut remapper = ButtonRemapper::new(Duration::from_millis(initial_lp));
        let mut mic_active = false;
        let mut tick_interval = tokio::time::interval(Duration::from_millis(30));

        loop {
            tokio::select! {
                Some(in_msg) = input_rx.recv() => {
                    match in_msg {
                        InputTransportMessage::Connected { name, path } => {
                            {
                                let mut s = snapshot.write().unwrap();
                                s.input_connected = true;
                                s.input_device_name = Some(name.clone());
                            }
                            let _ = event_tx.send(EngineEvent::InputConnected { name, path });
                        }
                        InputTransportMessage::Disconnected => {
                            release_held_effects(
                                &mut remapper,
                                &key_emitter,
                                &mic_control,
                                &mut mic_active,
                            ).await;
                            {
                                let mut s = snapshot.write().unwrap();
                                s.input_connected = false;
                                s.input_device_name = None;
                            }
                            let _ = event_tx.send(EngineEvent::InputDisconnected);
                        }
                        InputTransportMessage::Button(btn_ev) => {
                            let now = Instant::now();
                            let (button, pressed) = match btn_ev {
                                ButtonInputEvent::Pressed(b) => (b, true),
                                ButtonInputEvent::Released(b) => (b, false),
                            };
                            let _ = event_tx.send(EngineEvent::ButtonActivity { button, pressed });

                            let profile = config.read().unwrap().current_profile().cloned();
                            if let Some(profile) = profile {
                                let effects = if pressed {
                                    remapper.on_press(button, &profile, now)
                                } else {
                                    remapper.on_release(button, &profile, now)
                                };
                                for eff in effects {
                                    execute_effect(
                                        button,
                                        eff,
                                        &key_emitter,
                                        &mic_control,
                                        &mut mic_active,
                                        &mut remapper,
                                        &config,
                                        &snapshot,
                                        &event_tx,
                                    ).await;
                                }
                            }
                        }
                    }
                }
                _ = tick_interval.tick() => {
                    let now = Instant::now();
                    let profile = config.read().unwrap().current_profile().cloned();
                    if let Some(profile) = profile {
                        for (button, eff) in remapper.tick(&profile, now) {
                            execute_effect(
                                button,
                                eff,
                                &key_emitter,
                                &mic_control,
                                &mut mic_active,
                                &mut remapper,
                                &config,
                                &snapshot,
                                &event_tx,
                            ).await;
                        }
                    }
                }
                Some(voice_msg) = voice_rx.recv() => {
                    match voice_msg {
                        VoiceTransportMessage::Connected(info) => {
                            snapshot.write().unwrap().remote = Some(info.clone());
                            let _ = event_tx.send(EngineEvent::RemoteConnected(info));
                        }
                        VoiceTransportMessage::Disconnected => {
                            if mic_active {
                                mic_active = false;
                                audio_pipeline.on_stream_stop();
                                let _ = event_tx.send(EngineEvent::MicStateChanged { active: false });
                            }
                            {
                                let mut s = snapshot.write().unwrap();
                                s.remote = None;
                                s.mic_active = false;
                                s.last_audio_level = AudioLevel::default();
                            }
                            let _ = event_tx.send(EngineEvent::RemoteDisconnected);
                        }
                        VoiceTransportMessage::Battery(level) => {
                            if let Some(ref mut r) = snapshot.write().unwrap().remote {
                                r.battery = Some(level);
                            }
                            let _ = event_tx.send(EngineEvent::BatteryUpdated(level));
                        }
                        VoiceTransportMessage::Atvv(voice_ev) => {
                            match voice_ev {
                                AtvvEvent::StartSearch => {
                                    let _ = event_tx.send(EngineEvent::ButtonActivity {
                                        button: RemoteButton::Voice,
                                        pressed: true,
                                    });
                                }
                                AtvvEvent::AudioStart { sample_rate, .. } => {
                                    mic_active = true;
                                    snapshot.write().unwrap().mic_active = true;
                                    audio_pipeline.on_stream_start(sample_rate);
                                    let _ = event_tx.send(EngineEvent::MicStateChanged { active: true });
                                }
                                AtvvEvent::AudioFrame { samples, .. } => {
                                    let level = audio_pipeline.on_audio_frame(&samples);
                                    snapshot.write().unwrap().last_audio_level = level;
                                    let _ = event_tx.send(EngineEvent::AudioLevelUpdated(level));
                                }
                                AtvvEvent::AudioStop { .. } => {
                                    mic_active = false;
                                    {
                                        let mut s = snapshot.write().unwrap();
                                        s.mic_active = false;
                                        s.last_audio_level = AudioLevel::default();
                                    }
                                    audio_pipeline.on_stream_stop();
                                    let _ = event_tx.send(EngineEvent::MicStateChanged { active: false });
                                    let _ = event_tx.send(EngineEvent::ButtonActivity {
                                        button: RemoteButton::Voice,
                                        pressed: false,
                                    });
                                }
                                AtvvEvent::MicOpenError { error_code } => {
                                    let _ = event_tx.send(EngineEvent::Error(
                                        format!("ATVV mic open error: {error_code:?}")
                                    ));
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Some(cmd) = cmd_rx.recv() => {
                    match cmd {
                        EngineCommand::ReloadConfig(new_cfg) => {
                            release_held_effects(
                                &mut remapper,
                                &key_emitter,
                                &mic_control,
                                &mut mic_active,
                            ).await;
                            remapper.set_long_press_threshold(Duration::from_millis(new_cfg.device.long_press_ms));
                            let active = new_cfg.active_profile.clone();
                            *config.write().unwrap() = new_cfg;
                            snapshot.write().unwrap().active_profile = active.clone();
                            let _ = event_tx.send(EngineEvent::ConfigUpdated);
                            let _ = event_tx.send(EngineEvent::ProfileChanged(active));
                        }
                        EngineCommand::SwitchProfile(name) => {
                            release_held_effects(
                                &mut remapper,
                                &key_emitter,
                                &mic_control,
                                &mut mic_active,
                            ).await;
                            config.write().unwrap().active_profile = name.clone();
                            snapshot.write().unwrap().active_profile = name.clone();
                            let _ = event_tx.send(EngineEvent::ProfileChanged(name));
                        }
                        EngineCommand::SetMicActive(want) => {
                            if let Some(ctrl) = &mic_control {
                                let res = if want {
                                    ctrl.open_mic().await
                                } else {
                                    ctrl.close_mic().await
                                };
                                if let Err(e) = res {
                                    warn!("SetMicActive({want}) failed: {e}");
                                }
                            }
                        }
                        EngineCommand::Shutdown => {
                            info!("SolaKey engine shutting down");
                            release_held_effects(
                                &mut remapper,
                                &key_emitter,
                                &mic_control,
                                &mut mic_active,
                            ).await;
                            break;
                        }
                    }
                }
            }
        }
    });

    handle
}

async fn release_held_effects(
    remapper: &mut ButtonRemapper,
    key_emitter: &Arc<dyn KeyEmitter>,
    mic_control: &Option<Arc<dyn MicTransportControl>>,
    mic_active: &mut bool,
) {
    for eff in remapper.release_all() {
        match eff {
            RemapEffect::ReleaseKey(combo) => {
                if let Err(e) = key_emitter.release_combo(&combo) {
                    warn!("release_combo during cleanup failed: {e}");
                }
            }
            RemapEffect::CloseMic => {
                if let Some(ctrl) = mic_control {
                    let _ = ctrl.close_mic().await;
                }
                *mic_active = false;
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_effect(
    button: RemoteButton,
    effect: RemapEffect,
    key_emitter: &Arc<dyn KeyEmitter>,
    mic_control: &Option<Arc<dyn MicTransportControl>>,
    mic_active: &mut bool,
    remapper: &mut ButtonRemapper,
    config: &Arc<RwLock<AppConfig>>,
    snapshot: &Arc<RwLock<EngineSnapshot>>,
    event_tx: &broadcast::Sender<EngineEvent>,
) {
    let desc = match &effect {
        RemapEffect::TapKey(c) => format!("Tap {c}"),
        RemapEffect::PressKey(c) => format!("Hold {c}"),
        RemapEffect::ReleaseKey(c) => format!("Release {c}"),
        RemapEffect::OpenMic => "Open Mic".into(),
        RemapEffect::CloseMic => "Close Mic".into(),
        RemapEffect::ToggleMic => "Toggle Mic".into(),
        RemapEffect::SwitchProfile => "Switch Profile".into(),
        RemapEffect::RunCommand { program, .. } => format!("Run {program}"),
    };
    debug!("Button {button} -> {desc}");
    let _ = event_tx.send(EngineEvent::ActionTriggered {
        button,
        description: desc,
    });

    match effect {
        RemapEffect::TapKey(combo) => {
            if let Err(e) = key_emitter.tap_combo(&combo) {
                warn!("tap_combo failed: {e}");
            }
        }
        RemapEffect::PressKey(combo) => {
            if let Err(e) = key_emitter.press_combo(&combo) {
                warn!("press_combo failed: {e}");
            }
        }
        RemapEffect::ReleaseKey(combo) => {
            if let Err(e) = key_emitter.release_combo(&combo) {
                warn!("release_combo failed: {e}");
            }
        }
        RemapEffect::OpenMic => {
            if let Some(ctrl) = mic_control {
                if let Err(e) = ctrl.open_mic().await {
                    warn!("open_mic failed: {e}");
                }
            }
        }
        RemapEffect::CloseMic => {
            if let Some(ctrl) = mic_control {
                if let Err(e) = ctrl.close_mic().await {
                    warn!("close_mic failed: {e}");
                }
            }
        }
        RemapEffect::ToggleMic => {
            if let Some(ctrl) = mic_control {
                let res = if *mic_active {
                    ctrl.close_mic().await
                } else {
                    ctrl.open_mic().await
                };
                if let Err(e) = res {
                    warn!("toggle_mic failed: {e}");
                }
            }
        }
        RemapEffect::SwitchProfile => {
            release_held_effects(remapper, key_emitter, mic_control, mic_active).await;
            let next = config.write().unwrap().cycle_profile().map(ToString::to_string);
            if let Some(name) = next {
                snapshot.write().unwrap().active_profile = name.clone();
                info!("Switched profile -> {name}");
                let _ = event_tx.send(EngineEvent::ProfileChanged(name));
            }
        }
        RemapEffect::RunCommand { program, args } => {
            tokio::spawn(async move {
                match tokio::process::Command::new(&program).args(&args).spawn() {
                    Ok(mut child) => {
                        let _ = child.wait().await;
                    }
                    Err(e) => warn!("failed to spawn command '{program}': {e}"),
                }
            });
        }
    }
}
