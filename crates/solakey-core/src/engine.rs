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
    Action, AppConfig, AudioLevel, ButtonInputEvent, EngineCommand, EngineEvent, EngineSnapshot,
    KeyCombo, RemoteButton, RemoteDeviceInfo,
};
use crate::remap::{ButtonRemapper, RemapEffect};
use crate::traits::{KeyEmitter, SpeechRecognizer, TextInjector};

/// Trait abstracting host-side microphone open/close/extend commands (e.g. BLE ATVV TX).
pub trait MicTransportControl: Send + Sync {
    fn open_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>>;
    fn close_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>>;
    fn extend_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
        Box::pin(async { Ok(()) })
    }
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
    pub recognizer: Option<Arc<dyn SpeechRecognizer>>,
    pub text_injector: Option<Arc<dyn TextInjector>>,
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
        recognizer,
        text_injector,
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
        let mut mic_toggled_on = false;
        let mut toggle_reopen_budget: u8 = 0;
        let mut expecting_host_audio_start: Option<Instant> = None;
        let mut dictating = false;
        let mut dictation_pcm: Vec<i16> = Vec::new();
        let mut dictation_sr: u32 = 16_000;
        let mut voice_companion_hold: Option<KeyCombo> = None;
        let mut tick_interval = tokio::time::interval(Duration::from_millis(30));
        let mut keepalive_interval = tokio::time::interval(Duration::from_secs(12));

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
                                        &audio_pipeline,
                                        &recognizer,
                                        &text_injector,
                                        &mut mic_active,
                                        &mut mic_toggled_on,
                                        &mut expecting_host_audio_start,
                                        &mut dictating,
                                        &mut dictation_pcm,
                                        dictation_sr,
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
                                &audio_pipeline,
                                &recognizer,
                                &text_injector,
                                &mut mic_active,
                                &mut mic_toggled_on,
                                &mut expecting_host_audio_start,
                                &mut dictating,
                                &mut dictation_pcm,
                                dictation_sr,
                                &mut remapper,
                                &config,
                                &snapshot,
                                &event_tx,
                            ).await;
                        }
                    }
                }
                _ = keepalive_interval.tick() => {
                    if mic_toggled_on && mic_active {
                        if let Some(ctrl) = &mic_control {
                            let _ = ctrl.extend_mic().await;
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
                            mic_toggled_on = false;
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
                                    let voice_action = config
                                        .read()
                                        .unwrap()
                                        .current_profile()
                                        .and_then(|p| p.get_binding(RemoteButton::Voice))
                                        .map(|b| b.click.clone())
                                        .unwrap_or(Action::VoiceHold { also_hold: None });

                                    match voice_action {
                                        Action::VoiceHold { also_hold } => {
                                            if let Some(ctrl) = &mic_control {
                                                if let Err(e) = ctrl.open_mic().await {
                                                    warn!("open_mic on START_SEARCH failed: {e}");
                                                }
                                            }
                                            if let Some(combo) = also_hold {
                                                if let Err(e) = key_emitter.press_combo(&combo) {
                                                    warn!("voice companion press_combo failed: {e}");
                                                }
                                                voice_companion_hold = Some(combo);
                                            }
                                        }
                                        other => {
                                            // Non-VoiceHold binding on the ATVV voice button:
                                            // execute as a single tap and immediately clear visual press.
                                            let eff = match other {
                                                Action::None => None,
                                                Action::TapKey { combo } | Action::HoldKey { combo } => {
                                                    Some(RemapEffect::TapKey(combo))
                                                }
                                                Action::VoiceToggle => Some(RemapEffect::ToggleMic),
                                                Action::VoiceDictate => Some(RemapEffect::StartDictation),
                                                Action::SwitchProfile => Some(RemapEffect::SwitchProfile),
                                                Action::LaunchApp { app_id, display_name } => {
                                                    Some(RemapEffect::LaunchApp { app_id, display_name })
                                                }
                                                Action::RunCommand { program, args } => {
                                                    Some(RemapEffect::RunCommand { program, args })
                                                }
                                                Action::VoiceHold { .. } => unreachable!(),
                                            };
                                            if let Some(eff) = eff {
                                                if matches!(eff, RemapEffect::ToggleMic) && !mic_toggled_on {
                                                    toggle_reopen_budget = 1;
                                                }
                                                execute_effect(
                                                    RemoteButton::Voice,
                                                    eff,
                                                    &key_emitter,
                                                    &mic_control,
                                                    &audio_pipeline,
                                                    &recognizer,
                                                    &text_injector,
                                                    &mut mic_active,
                                                    &mut mic_toggled_on,
                                                    &mut expecting_host_audio_start,
                                                    &mut dictating,
                                                    &mut dictation_pcm,
                                                    dictation_sr,
                                                    &mut remapper,
                                                    &config,
                                                    &snapshot,
                                                    &event_tx,
                                                ).await;
                                            }
                                            let _ = event_tx.send(EngineEvent::ButtonActivity {
                                                button: RemoteButton::Voice,
                                                pressed: false,
                                            });
                                        }
                                    }
                                }
                                AtvvEvent::AudioStart { sample_rate, .. } => {
                                    // G9N9N returns reason=3 for BOTH physical Voice button HTT and host MIC_OPEN.
                                    // Distinguish them reliably by whether we just sent a host `MIC_OPEN` within 1.5s.
                                    let is_host_initiated = expecting_host_audio_start
                                        .take()
                                        .map(|t| t.elapsed() < Duration::from_millis(1500))
                                        .unwrap_or(false);

                                    if !is_host_initiated {
                                        let _ = event_tx.send(EngineEvent::ButtonActivity {
                                            button: RemoteButton::Voice,
                                            pressed: true,
                                        });
                                        let voice_action = config
                                            .read()
                                            .unwrap()
                                            .current_profile()
                                            .and_then(|p| p.get_binding(RemoteButton::Voice))
                                            .map(|b| b.click.clone())
                                            .unwrap_or(Action::VoiceHold { also_hold: None });

                                        match voice_action {
                                            Action::VoiceHold { also_hold } => {
                                                mic_toggled_on = false;
                                                toggle_reopen_budget = 0;
                                                mic_active = true;
                                                snapshot.write().unwrap().mic_active = true;
                                                audio_pipeline.on_stream_start(sample_rate);
                                                let _ = event_tx.send(EngineEvent::MicStateChanged { active: true });
                                                if let Some(combo) = also_hold {
                                                    if let Err(e) = key_emitter.press_combo(&combo) {
                                                        warn!("voice companion press_combo failed: {e}");
                                                    }
                                                    voice_companion_hold = Some(combo);
                                                }
                                            }
                                            Action::VoiceToggle => {
                                                if mic_toggled_on {
                                                    // Second press -> turn toggle-mic OFF immediately
                                                    mic_toggled_on = false;
                                                    toggle_reopen_budget = 0;
                                                    set_mic_state(
                                                        false,
                                                        &mic_control,
                                                        &audio_pipeline,
                                                        &mut mic_active,
                                                        &mut expecting_host_audio_start,
                                                        &snapshot,
                                                        &event_tx,
                                                    ).await;
                                                } else {
                                                    // First press -> turn toggle-mic ON and arm 1 reopen for key-release stop
                                                    mic_toggled_on = true;
                                                    toggle_reopen_budget = 1;
                                                    mic_active = true;
                                                    snapshot.write().unwrap().mic_active = true;
                                                    audio_pipeline.on_stream_start(sample_rate);
                                                    let _ = event_tx.send(EngineEvent::MicStateChanged { active: true });
                                                }
                                            }
                                            Action::VoiceDictate => {
                                                mic_toggled_on = false;
                                                toggle_reopen_budget = 0;
                                                mic_active = true;
                                                dictating = true;
                                                dictation_sr = sample_rate;
                                                dictation_pcm.clear();
                                                snapshot.write().unwrap().mic_active = true;
                                                audio_pipeline.on_stream_start(sample_rate);
                                                let _ = event_tx.send(EngineEvent::MicStateChanged { active: true });
                                            }
                                            other => {
                                                // Voice button remapped to a non-mic action:
                                                // immediately close the hardware mic and execute the remapped action!
                                                if let Some(ctrl) = &mic_control {
                                                    let _ = ctrl.close_mic().await;
                                                }
                                                let eff = match other {
                                                    Action::None => None,
                                                    Action::TapKey { combo } | Action::HoldKey { combo } => {
                                                        Some(RemapEffect::TapKey(combo))
                                                    }
                                                    Action::SwitchProfile => Some(RemapEffect::SwitchProfile),
                                                    Action::LaunchApp { app_id, display_name } => {
                                                        Some(RemapEffect::LaunchApp { app_id, display_name })
                                                    }
                                                    Action::RunCommand { program, args } => {
                                                        Some(RemapEffect::RunCommand { program, args })
                                                    }
                                                    Action::VoiceHold { .. }
                                                    | Action::VoiceToggle
                                                    | Action::VoiceDictate => unreachable!(),
                                                };
                                                if let Some(eff) = eff {
                                                    execute_effect(
                                                        RemoteButton::Voice,
                                                        eff,
                                                        &key_emitter,
                                                        &mic_control,
                                                        &audio_pipeline,
                                                        &recognizer,
                                                        &text_injector,
                                                        &mut mic_active,
                                                        &mut mic_toggled_on,
                                                        &mut expecting_host_audio_start,
                                                        &mut dictating,
                                                        &mut dictation_pcm,
                                                        dictation_sr,
                                                        &mut remapper,
                                                        &config,
                                                        &snapshot,
                                                        &event_tx,
                                                    ).await;
                                                }
                                            }
                                        }
                                    } else {
                                        // Host-initiated MIC_OPEN (from ToggleMic reopen, Dictation button, Mute button, or UI Test Mic)
                                        mic_active = true;
                                        if dictating {
                                            dictation_sr = sample_rate;
                                        }
                                        snapshot.write().unwrap().mic_active = true;
                                        audio_pipeline.on_stream_start(sample_rate);
                                        let _ = event_tx.send(EngineEvent::MicStateChanged { active: true });
                                    }
                                }
                                AtvvEvent::AudioFrame { samples, .. } => {
                                    if mic_active {
                                        if dictating {
                                            dictation_pcm.extend_from_slice(&samples);
                                        }
                                        let level = audio_pipeline.on_audio_frame(&samples);
                                        snapshot.write().unwrap().last_audio_level = level;
                                        let _ = event_tx.send(EngineEvent::AudioLevelUpdated(level));
                                    }
                                }
                                AtvvEvent::AudioStop { .. } => {
                                    if let Some(combo) = voice_companion_hold.take() {
                                        let _ = key_emitter.release_combo(&combo);
                                    }
                                    let _ = event_tx.send(EngineEvent::ButtonActivity {
                                        button: RemoteButton::Voice,
                                        pressed: false,
                                    });
                                    if dictating {
                                        dictating = false;
                                        let pcm = std::mem::take(&mut dictation_pcm);
                                        spawn_transcription_and_commit(
                                            pcm,
                                            dictation_sr,
                                            recognizer.clone(),
                                            text_injector.clone(),
                                            event_tx.clone(),
                                        );
                                    }
                                    // At most 1 automatic reopen when Voice button release cuts off a newly toggled-on stream.
                                    if mic_toggled_on && toggle_reopen_budget > 0 {
                                        toggle_reopen_budget -= 1;
                                        expecting_host_audio_start = Some(Instant::now());
                                        info!("Toggle-mic active: reopening remote mic via host MIC_OPEN");
                                        if let Some(ctrl) = &mic_control {
                                            let ctrl_clone = ctrl.clone();
                                            tokio::spawn(async move {
                                                tokio::time::sleep(Duration::from_millis(120)).await;
                                                let _ = ctrl_clone.open_mic().await;
                                            });
                                        }
                                    } else {
                                        mic_toggled_on = false;
                                        toggle_reopen_budget = 0;
                                        if mic_active {
                                            mic_active = false;
                                            {
                                                let mut s = snapshot.write().unwrap();
                                                s.mic_active = false;
                                                s.last_audio_level = AudioLevel::default();
                                            }
                                            audio_pipeline.on_stream_stop();
                                            let _ = event_tx.send(EngineEvent::MicStateChanged { active: false });
                                        }
                                    }
                                }
                                AtvvEvent::MicOpenError { error_code } => {
                                    warn!("ATVV mic open error ({error_code:?}); attempting reset close_mic");
                                    if let Some(ctrl) = &mic_control {
                                        let _ = ctrl.close_mic().await;
                                    }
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
                            mic_toggled_on = want;
                            toggle_reopen_budget = 0;
                            set_mic_state(
                                want,
                                &mic_control,
                                &audio_pipeline,
                                &mut mic_active,
                                &mut expecting_host_audio_start,
                                &snapshot,
                                &event_tx,
                            ).await;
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

async fn set_mic_state(
    want: bool,
    mic_control: &Option<Arc<dyn MicTransportControl>>,
    audio_pipeline: &AudioPipeline,
    mic_active: &mut bool,
    expecting_host_audio_start: &mut Option<Instant>,
    snapshot: &Arc<RwLock<EngineSnapshot>>,
    event_tx: &broadcast::Sender<EngineEvent>,
) {
    if want {
        *expecting_host_audio_start = Some(Instant::now());
        if let Some(ctrl) = mic_control {
            if let Err(e) = ctrl.open_mic().await {
                *expecting_host_audio_start = None;
                warn!("open_mic failed: {e}");
            }
        }
    } else {
        *expecting_host_audio_start = None;
        // Immediately stop local audio pipeline & update UI even if remote delays AUDIO_STOP.
        if *mic_active {
            *mic_active = false;
            {
                let mut s = snapshot.write().unwrap();
                s.mic_active = false;
                s.last_audio_level = AudioLevel::default();
            }
            audio_pipeline.on_stream_stop();
            let _ = event_tx.send(EngineEvent::MicStateChanged { active: false });
        }
        if let Some(ctrl) = mic_control {
            if let Err(e) = ctrl.close_mic().await {
                warn!("close_mic failed: {e}");
            }
        }
    }
}

fn spawn_transcription_and_commit(
    pcm: Vec<i16>,
    sample_rate: u32,
    recognizer: Option<Arc<dyn SpeechRecognizer>>,
    text_injector: Option<Arc<dyn TextInjector>>,
    event_tx: broadcast::Sender<EngineEvent>,
) {
    // Ignore very short accidental clicks (< 150ms)
    if pcm.len() < (sample_rate as usize / 7) {
        debug!("Dictation clip too short ({} samples), skipping ASR", pcm.len());
        return;
    }
    let Some(rec) = recognizer else {
        warn!("VoiceDictate triggered but no local SpeechRecognizer is loaded");
        let _ = event_tx.send(EngineEvent::Error(
            "本地语音模型未加载，请先下载 SenseVoice 模型".into(),
        ));
        return;
    };
    tokio::task::spawn_blocking(move || {
        match rec.transcribe(sample_rate, &pcm) {
            Ok(text) if !text.is_empty() => {
                if let Some(inj) = text_injector {
                    if let Err(e) = inj.commit_text(&text) {
                        warn!("TextInjector::commit_text failed: {e}");
                        let _ = event_tx.send(EngineEvent::Error(format!("输入法上屏失败: {e}")));
                    }
                }
                let _ = event_tx.send(EngineEvent::TranscriptionCompleted(text));
            }
            Ok(_) => debug!("ASR returned empty transcription"),
            Err(e) => {
                warn!("ASR transcription failed: {e}");
                let _ = event_tx.send(EngineEvent::Error(format!("语音识别失败: {e}")));
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
async fn execute_effect(
    button: RemoteButton,
    effect: RemapEffect,
    key_emitter: &Arc<dyn KeyEmitter>,
    mic_control: &Option<Arc<dyn MicTransportControl>>,
    audio_pipeline: &AudioPipeline,
    recognizer: &Option<Arc<dyn SpeechRecognizer>>,
    text_injector: &Option<Arc<dyn TextInjector>>,
    mic_active: &mut bool,
    mic_toggled_on: &mut bool,
    expecting_host_audio_start: &mut Option<Instant>,
    dictating: &mut bool,
    dictation_pcm: &mut Vec<i16>,
    dictation_sr: u32,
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
        RemapEffect::StartDictation => "Start Voice Dictation".into(),
        RemapEffect::StopDictation => "Stop Voice Dictation".into(),
        RemapEffect::SwitchProfile => "Switch Profile".into(),
        RemapEffect::LaunchApp {
            app_id,
            display_name,
        } => {
            if display_name.is_empty() {
                format!("Launch {app_id}")
            } else {
                format!("Launch {display_name}")
            }
        }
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
            set_mic_state(
                true,
                mic_control,
                audio_pipeline,
                mic_active,
                expecting_host_audio_start,
                snapshot,
                event_tx,
            ).await;
        }
        RemapEffect::CloseMic => {
            *mic_toggled_on = false;
            set_mic_state(
                false,
                mic_control,
                audio_pipeline,
                mic_active,
                expecting_host_audio_start,
                snapshot,
                event_tx,
            ).await;
        }
        RemapEffect::ToggleMic => {
            let next = !(*mic_active || *mic_toggled_on);
            *mic_toggled_on = next;
            set_mic_state(
                next,
                mic_control,
                audio_pipeline,
                mic_active,
                expecting_host_audio_start,
                snapshot,
                event_tx,
            ).await;
        }
        RemapEffect::StartDictation => {
            *dictating = true;
            dictation_pcm.clear();
            set_mic_state(
                true,
                mic_control,
                audio_pipeline,
                mic_active,
                expecting_host_audio_start,
                snapshot,
                event_tx,
            ).await;
        }
        RemapEffect::StopDictation => {
            let was_dictating = *dictating;
            *dictating = false;
            set_mic_state(
                false,
                mic_control,
                audio_pipeline,
                mic_active,
                expecting_host_audio_start,
                snapshot,
                event_tx,
            ).await;
            if was_dictating {
                let pcm = std::mem::take(dictation_pcm);
                spawn_transcription_and_commit(
                    pcm,
                    dictation_sr,
                    recognizer.clone(),
                    text_injector.clone(),
                    event_tx.clone(),
                );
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
        RemapEffect::LaunchApp { app_id, .. } => {
            tokio::spawn(async move {
                info!("Launching desktop app: {app_id}");
                match tokio::process::Command::new("gtk-launch")
                    .arg(&app_id)
                    .spawn()
                {
                    Ok(mut child) => {
                        let _ = child.wait().await;
                    }
                    Err(e) => warn!("failed to launch app '{app_id}' via gtk-launch: {e}"),
                }
            });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ButtonBinding, LogicalKey, Profile};
    use crate::traits::NullVirtualMicSink;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockMicControl {
        opens: Mutex<usize>,
        closes: Mutex<usize>,
    }

    impl MicTransportControl for MockMicControl {
        fn open_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
            *self.opens.lock().unwrap() += 1;
            Box::pin(async { Ok(()) })
        }
        fn close_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
            *self.closes.lock().unwrap() += 1;
            Box::pin(async { Ok(()) })
        }
    }

    #[derive(Default)]
    struct MockKeyEmitter {
        tapped: Mutex<Vec<KeyCombo>>,
    }

    impl KeyEmitter for MockKeyEmitter {
        fn tap_combo(&self, combo: &KeyCombo) -> Result<()> {
            self.tapped.lock().unwrap().push(combo.clone());
            Ok(())
        }
        fn press_combo(&self, _combo: &KeyCombo) -> Result<()> {
            Ok(())
        }
        fn release_combo(&self, _combo: &KeyCombo) -> Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn voice_button_toggle_reopens_once_and_stops_on_second_press() {
        let mut prof = Profile {
            name: "Test".into(),
            bindings: Default::default(),
        };
        prof.set_binding(
            RemoteButton::Voice,
            ButtonBinding::click_only(Action::VoiceToggle),
        );
        let cfg = AppConfig {
            active_profile: "Test".into(),
            profiles: vec![prof],
            ..AppConfig::default()
        };

        let mock_mic = Arc::new(MockMicControl::default());
        let (_in_tx, in_rx) = mpsc::channel(16);
        let (voice_tx, voice_rx) = mpsc::channel(16);

        let handle = spawn_engine(EngineRuntimeInputs {
            config: cfg,
            virtual_mic_name: Some("Test Mic".into()),
            key_emitter: Arc::new(MockKeyEmitter::default()),
            audio_pipeline: AudioPipeline::new(Arc::new(NullVirtualMicSink { sample_rate: 16000 })),
            mic_control: Some(mock_mic.clone()),
            recognizer: None,
            text_injector: None,
            input_rx: in_rx,
            voice_rx,
        });

        // 1. User presses physical Voice button (G9N9N emits AUDIO_START reason=3!)
        voice_tx
            .send(VoiceTransportMessage::Atvv(AtvvEvent::AudioStart {
                sample_rate: 16000,
                stream_id: 1,
                reason: Some(3),
            }))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(handle.snapshot().mic_active);

        // 2. User releases physical Voice button (G9N9N emits AUDIO_STOP reason=2)
        // Engine should keep mic_active=true and call open_mic() once after 120ms
        voice_tx
            .send(VoiceTransportMessage::Atvv(AtvvEvent::AudioStop {
                reason: Some(2),
            }))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(180)).await;
        assert_eq!(*mock_mic.opens.lock().unwrap(), 1);
        assert!(handle.snapshot().mic_active);

        // Host reopen succeeds (AUDIO_START reason=3)
        voice_tx
            .send(VoiceTransportMessage::Atvv(AtvvEvent::AudioStart {
                sample_rate: 16000,
                stream_id: 2,
                reason: Some(3),
            }))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(handle.snapshot().mic_active);

        // 3. User presses physical Voice button a second time (also reason=3!) -> immediately turns mic OFF
        voice_tx
            .send(VoiceTransportMessage::Atvv(AtvvEvent::AudioStart {
                sample_rate: 16000,
                stream_id: 3,
                reason: Some(3),
            }))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!handle.snapshot().mic_active);
        assert_eq!(*mock_mic.closes.lock().unwrap(), 1);

        let _ = handle.send_command(EngineCommand::Shutdown).await;
    }

    #[tokio::test]
    async fn voice_button_remapped_to_key_closes_mic_and_taps_key() {
        let mut prof = Profile {
            name: "Test".into(),
            bindings: Default::default(),
        };
        prof.set_binding(
            RemoteButton::Voice,
            ButtonBinding::click_only(Action::TapKey {
                combo: KeyCombo::single(LogicalKey::Enter),
            }),
        );
        let cfg = AppConfig {
            active_profile: "Test".into(),
            profiles: vec![prof],
            ..AppConfig::default()
        };

        let mock_mic = Arc::new(MockMicControl::default());
        let mock_keys = Arc::new(MockKeyEmitter::default());
        let (_in_tx, in_rx) = mpsc::channel(16);
        let (voice_tx, voice_rx) = mpsc::channel(16);

        let handle = spawn_engine(EngineRuntimeInputs {
            config: cfg,
            virtual_mic_name: Some("Test Mic".into()),
            key_emitter: mock_keys.clone(),
            audio_pipeline: AudioPipeline::new(Arc::new(NullVirtualMicSink { sample_rate: 16000 })),
            mic_control: Some(mock_mic.clone()),
            recognizer: None,
            text_injector: None,
            input_rx: in_rx,
            voice_rx,
        });

        // User presses Voice button -> remote emits AUDIO_START reason=3
        voice_tx
            .send(VoiceTransportMessage::Atvv(AtvvEvent::AudioStart {
                sample_rate: 16000,
                stream_id: 1,
                reason: Some(3),
            }))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;

        // Mic stays inactive, hardware mic is closed, and Enter key was tapped!
        assert!(!handle.snapshot().mic_active);
        assert_eq!(*mock_mic.closes.lock().unwrap(), 1);
        assert_eq!(
            *mock_keys.tapped.lock().unwrap(),
            vec![KeyCombo::single(LogicalKey::Enter)]
        );

        let _ = handle.send_command(EngineCommand::Shutdown).await;
    }
}
