pub mod atvv_bluez;
pub mod evdev_input;
pub mod ibus_injector;
pub mod pipewire_mic;
pub mod uinput_emitter;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use bluer::Address;
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};

use crate::asr::SenseVoiceRecognizer;
use crate::audio::AudioPipeline;
use crate::domain::{AppConfig, ButtonInputEvent};
use crate::engine::{
    EngineHandle, EngineRuntimeInputs, InputTransportMessage, MicTransportControl,
    VoiceTransportMessage, spawn_engine,
};
use crate::traits::{
    KeyEmitter, NullKeyEmitter, NullVirtualMicSink, SpeechRecognizer, TextInjector, VirtualMicSink,
};

use self::atvv_bluez::{AtvvController, BluezAtvvClient};
use self::evdev_input::{discover_bluetooth_inputs, map_evdev_key, open_device};
use self::ibus_injector::IbusTextInjector;
use self::pipewire_mic::PipeWireVirtualMic;
use self::uinput_emitter::UinputKeyEmitter;

/// Thread-safe swappable handle to the current ATVV mic controller across reconnects.
#[derive(Default)]
struct SharedMicControl {
    inner: RwLock<Option<AtvvController>>,
}

impl SharedMicControl {
    fn set(&self, ctrl: Option<AtvvController>) {
        *self.inner.write().unwrap() = ctrl;
    }
}

impl MicTransportControl for SharedMicControl {
    fn open_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
        let ctrl = self.inner.read().unwrap().clone();
        Box::pin(async move {
            match ctrl {
                Some(c) => c.open_mic().await,
                None => Err(anyhow!("ATVV remote not currently connected")),
            }
        })
    }

    fn close_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
        let ctrl = self.inner.read().unwrap().clone();
        Box::pin(async move {
            match ctrl {
                Some(c) => c.close_mic().await,
                None => Ok(()),
            }
        })
    }

    fn extend_mic(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
        let ctrl = self.inner.read().unwrap().clone();
        Box::pin(async move {
            match ctrl {
                Some(c) => c.extend_mic().await,
                None => Ok(()),
            }
        })
    }
}

/// Keeps Linux platform supervisors alive while the engine runs.
/// Dropping or calling `shutdown()` gracefully stops background reconnect loops.
pub struct LinuxEngineSession {
    pub handle: EngineHandle,
    shutdown_tx: watch::Sender<bool>,
}

impl LinuxEngineSession {
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self
            .handle
            .send_command(crate::domain::EngineCommand::Shutdown)
            .await;
    }
}

impl Drop for LinuxEngineSession {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// Assemble and start the SolaKey core engine on Linux with auto-reconnecting
/// BlueZ ATVV and evdev supervisors, uinput virtual keyboard, and PipeWire virtual mic.
pub async fn start_linux_engine(config: AppConfig) -> Result<LinuxEngineSession> {
    let target_mac: Option<Address> = config
        .device
        .preferred_mac
        .as_deref()
        .map(|s| s.parse().context("invalid preferred_mac in config"))
        .transpose()?;

    // 1. Virtual microphone sink (PipeWire Audio/Source)
    let (virtual_mic, virtual_mic_name): (Arc<dyn VirtualMicSink>, Option<String>) =
        if config.audio.enable_virtual_mic {
            let mic = PipeWireVirtualMic::start(
                &config.audio.virtual_mic_name,
                config.audio.sample_rate,
            )?;
            let name = mic.name().to_string();
            (Arc::new(mic), Some(name))
        } else {
            (
                Arc::new(NullVirtualMicSink {
                    sample_rate: config.audio.sample_rate,
                }),
                None,
            )
        };
    let audio_pipeline = AudioPipeline::new(virtual_mic);

    // 2. Virtual keyboard emitter (uinput)
    let key_emitter: Arc<dyn KeyEmitter> = match UinputKeyEmitter::new() {
        Ok(u) => Arc::new(u),
        Err(e) => {
            warn!("uinput unavailable ({e}); falling back to dry-run NullKeyEmitter");
            Arc::new(NullKeyEmitter)
        }
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let shared_mic = Arc::new(SharedMicControl::default());

    // 3. Auto-reconnecting BlueZ ATVV voice supervisor
    let (voice_tx, voice_rx) = mpsc::channel::<VoiceTransportMessage>(256);
    spawn_atvv_supervisor(
        target_mac,
        shared_mic.clone(),
        voice_tx,
        shutdown_rx.clone(),
    );

    // 4. Auto-reconnecting Bluetooth evdev input supervisor
    let (input_tx, input_rx) = mpsc::channel::<InputTransportMessage>(128);
    spawn_evdev_supervisor(
        config.device.preferred_mac.clone(),
        config.device.grab_input,
        input_tx,
        shutdown_rx,
    );

    // 5. Local offline SenseVoice ASR recognizer (optional, auto-discovered if installed)
    let recognizer: Option<Arc<dyn SpeechRecognizer>> = if config.asr.enabled {
        let model_dir = config
            .asr
            .model_dir
            .as_deref()
            .map(std::path::PathBuf::from)
            .or_else(SenseVoiceRecognizer::discover_default_model_dir);
        match model_dir {
            Some(dir) => match SenseVoiceRecognizer::load(
                &dir,
                &config.asr.language,
                config.asr.num_threads,
            ) {
                Ok(r) => Some(Arc::new(r)),
                Err(e) => {
                    warn!("Failed to load SenseVoice model from {}: {e}", dir.display());
                    None
                }
            },
            None => {
                info!("No local SenseVoice model found under ~/.local/share/solakey/models; VoiceDictate disabled until downloaded");
                None
            }
        }
    } else {
        None
    };

    // 6. Native IBus text injector for VoiceDictate (ready even if model is downloaded later)
    let text_injector: Option<Arc<dyn TextInjector>> = if config.asr.enabled {
        match IbusTextInjector::start_or_connect() {
            Ok(inj) => Some(Arc::new(inj)),
            Err(e) => {
                warn!("IBus text injector unavailable ({e}); VoiceDictate will not commit text");
                None
            }
        }
    } else {
        None
    };

    let mic_control: Arc<dyn MicTransportControl> = shared_mic;
    let handle = spawn_engine(EngineRuntimeInputs {
        config,
        virtual_mic_name,
        key_emitter,
        audio_pipeline,
        mic_control: Some(mic_control),
        recognizer,
        text_injector,
        input_rx,
        voice_rx,
    });

    Ok(LinuxEngineSession {
        handle,
        shutdown_tx,
    })
}

fn spawn_atvv_supervisor(
    target_mac: Option<Address>,
    shared_mic: Arc<SharedMicControl>,
    voice_tx: mpsc::Sender<VoiceTransportMessage>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut logged_waiting = false;
        loop {
            if *shutdown_rx.borrow() {
                break;
            }

            match BluezAtvvClient::connect(target_mac).await {
                Ok(client) => {
                    logged_waiting = false;
                    let info = client.info.clone();
                    let mut last_battery = info.battery;
                    match client.start_listening(false).await {
                        Ok((mut atvv_rx, ctrl)) => {
                            shared_mic.set(Some(ctrl));
                            info!(
                                "ATVV supervisor connected: {} ({})",
                                info.name, info.id
                            );
                            let _ = voice_tx.send(VoiceTransportMessage::Connected(info)).await;

                            let mut health_tick = tokio::time::interval(Duration::from_secs(5));
                            let mut battery_counter: u32 = 0;

                            loop {
                                tokio::select! {
                                    _ = shutdown_rx.changed() => {
                                        if *shutdown_rx.borrow() {
                                            shared_mic.set(None);
                                            return;
                                        }
                                    }
                                    ev = atvv_rx.recv() => {
                                        match ev {
                                            Some(e) => {
                                                if voice_tx.send(VoiceTransportMessage::Atvv(e)).await.is_err() {
                                                    shared_mic.set(None);
                                                    return;
                                                }
                                            }
                                            None => {
                                                info!("ATVV stream closed (remote disconnected/asleep)");
                                                break;
                                            }
                                        }
                                    }
                                    _ = health_tick.tick() => {
                                        if !client.is_connected().await {
                                            info!("ATVV remote link dropped");
                                            break;
                                        }
                                        battery_counter += 1;
                                        if battery_counter % 12 == 0 {
                                            if let Some(bat) = client.read_battery().await {
                                                if last_battery != Some(bat) {
                                                    last_battery = Some(bat);
                                                    let _ = voice_tx.send(VoiceTransportMessage::Battery(bat)).await;
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            shared_mic.set(None);
                            let _ = voice_tx.send(VoiceTransportMessage::Disconnected).await;
                        }
                        Err(e) => {
                            warn!("ATVV start_listening failed: {e}");
                        }
                    }
                }
                Err(e) => {
                    if !logged_waiting {
                        info!("Waiting for ATVV Bluetooth remote to connect... ({e})");
                        logged_waiting = true;
                    } else {
                        debug!("ATVV reconnect poll: {e}");
                    }
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}

fn spawn_evdev_supervisor(
    preferred_mac: Option<String>,
    grab: bool,
    input_tx: mpsc::Sender<InputTransportMessage>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut logged_waiting = false;
        loop {
            if *shutdown_rx.borrow() {
                break;
            }

            let candidate = {
                let inputs = discover_bluetooth_inputs();
                if let Some(ref want_mac) = preferred_mac {
                    let want_lower = want_mac.to_ascii_lowercase();
                    inputs
                        .into_iter()
                        .find(|d| {
                            d.uniq
                                .as_deref()
                                .map(|u| u.to_ascii_lowercase() == want_lower)
                                .unwrap_or(false)
                        })
                } else {
                    inputs.into_iter().next()
                }
            };

            if let Some(dev_info) = candidate {
                logged_waiting = false;
                let path = dev_info.path.clone();
                let name = dev_info.name.clone();
                let path_str = path.display().to_string();

                match open_device(&path, grab).and_then(|d| {
                    d.into_event_stream()
                        .context("failed to wrap evdev in tokio EventStream")
                }) {
                    Ok(mut stream) => {
                        info!("evdev connected: '{}' ({}, grab={})", name, path_str, grab);
                        if input_tx
                            .send(InputTransportMessage::Connected {
                                name: name.clone(),
                                path: path_str.clone(),
                            })
                            .await
                            .is_err()
                        {
                            return;
                        }

                        loop {
                            tokio::select! {
                                _ = shutdown_rx.changed() => {
                                    if *shutdown_rx.borrow() {
                                        return;
                                    }
                                }
                                ev = stream.next_event() => {
                                    match ev {
                                        Ok(ev) => {
                                            if let evdev::EventSummary::Key(_, key, value) = ev.destructure() {
                                                let btn = map_evdev_key(key);
                                                let msg = match value {
                                                    1 => Some(ButtonInputEvent::Pressed(btn)),
                                                    0 => Some(ButtonInputEvent::Released(btn)),
                                                    _ => None,
                                                };
                                                if let Some(m) = msg {
                                                    if input_tx.send(InputTransportMessage::Button(m)).await.is_err() {
                                                        return;
                                                    }
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            info!("evdev device '{}' disconnected: {e}", name);
                                            break;
                                        }
                                    }
                                }
                            }
                        }

                        let _ = input_tx.send(InputTransportMessage::Disconnected).await;
                    }
                    Err(e) => {
                        warn!("evdev open failed on {}: {e}", path.display());
                    }
                }
            } else if !logged_waiting {
                info!("Waiting for Bluetooth remote evdev input device...");
                logged_waiting = true;
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });
}
