//! Linux BlueZ BLE client for Google ATVV voice remotes.

use anyhow::{Context, Result, anyhow};
use bluer::gatt::remote::Characteristic;
use bluer::{Address, Device, Session};
use futures::StreamExt;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::audio::adpcm::ImaAdpcmDecoder;
use crate::audio::atvv_protocol::{
    ATVV_CTL_UUID, ATVV_RX_UUID, ATVV_SERVICE_UUID, ATVV_TX_UUID, AtvvCaps, AtvvControlMsg,
    AtvvEvent, BATTERY_LEVEL_UUID, BATTERY_SERVICE_UUID, build_get_caps_v1, build_mic_close,
    build_mic_open, parse_control_msg,
};
use crate::domain::RemoteDeviceInfo;

/// Discover all paired/known Bluetooth devices advertising the ATVV service UUID.
pub async fn discover_atvv_devices() -> Result<Vec<RemoteDeviceInfo>> {
    let session = Session::new().await.context("failed to connect to BlueZ D-Bus")?;
    let adapter = session
        .default_adapter()
        .await
        .context("no default Bluetooth adapter found")?;

    let mut result = Vec::new();
    for addr in adapter.device_addresses().await? {
        let dev = adapter.device(addr)?;
        let uuids = dev.uuids().await?.unwrap_or_default();
        if !uuids.contains(&ATVV_SERVICE_UUID) {
            continue;
        }
        let name = dev.alias().await.unwrap_or_else(|_| addr.to_string());
        let connected = dev.is_connected().await.unwrap_or(false);
        let battery = read_battery_level(&dev).await;
        result.push(RemoteDeviceInfo {
            name,
            id: addr.to_string(),
            connected,
            battery,
        });
    }
    Ok(result)
}

async fn read_battery_level(dev: &Device) -> Option<u8> {
    if !dev.is_connected().await.unwrap_or(false) {
        return None;
    }
    let services = dev.services().await.ok()?;
    for svc in services {
        if svc.uuid().await.ok() == Some(BATTERY_SERVICE_UUID) {
            for ch in svc.characteristics().await.ok()? {
                if ch.uuid().await.ok() == Some(BATTERY_LEVEL_UUID)
                    && let Ok(val) = ch.read().await {
                        return val.first().copied();
                    }
            }
        }
    }
    None
}

/// Live BlueZ ATVV BLE connection.
pub struct BluezAtvvClient {
    _session: Session,
    device: Device,
    pub info: RemoteDeviceInfo,
    tx_char: Characteristic,
    rx_char: Characteristic,
    ctl_char: Characteristic,
}

impl BluezAtvvClient {
    pub async fn write_raw_tx(&self, data: &[u8]) -> Result<()> {
        self.tx_char.write(data).await.context("raw TX write failed")
    }

    pub async fn is_connected(&self) -> bool {
        self.device.is_connected().await.unwrap_or(false)
    }

    pub async fn read_battery(&self) -> Option<u8> {
        read_battery_level(&self.device).await
    }

    pub async fn connect(target_mac: Option<Address>) -> Result<Self> {
        let session = Session::new().await.context("failed to connect to BlueZ D-Bus")?;
        let adapter = session
            .default_adapter()
            .await
            .context("no default Bluetooth adapter found")?;

        let mut selected: Option<Device> = None;
        for addr in adapter.device_addresses().await? {
            if let Some(want) = target_mac
                && addr != want {
                    continue;
                }
            let dev = adapter.device(addr)?;
            let uuids = dev.uuids().await?.unwrap_or_default();
            if !uuids.contains(&ATVV_SERVICE_UUID) {
                continue;
            }
            if dev.is_connected().await.unwrap_or(false) {
                selected = Some(dev);
                break;
            }
        }

        let dev = selected.ok_or_else(|| {
            anyhow!("no connected ATVV Bluetooth remote found (wake your remote and ensure Bluetooth is connected)")
        })?;

        let address = dev.address();
        let name = dev.alias().await.unwrap_or_else(|_| address.to_string());
        let battery = read_battery_level(&dev).await;

        let mut tx_char = None;
        let mut rx_char = None;
        let mut ctl_char = None;

        for svc in dev.services().await.context("failed to list GATT services")? {
            if svc.uuid().await? == ATVV_SERVICE_UUID {
                for ch in svc.characteristics().await? {
                    match ch.uuid().await? {
                        u if u == ATVV_TX_UUID => tx_char = Some(ch),
                        u if u == ATVV_RX_UUID => rx_char = Some(ch),
                        u if u == ATVV_CTL_UUID => ctl_char = Some(ch),
                        _ => {}
                    }
                }
            }
        }

        let tx_char = tx_char.ok_or_else(|| anyhow!("ATVV TX characteristic not found"))?;
        let rx_char = rx_char.ok_or_else(|| anyhow!("ATVV RX characteristic not found"))?;
        let ctl_char = ctl_char.ok_or_else(|| anyhow!("ATVV CTL characteristic not found"))?;

        Ok(Self {
            _session: session,
            device: dev,
            info: RemoteDeviceInfo {
                name,
                id: address.to_string(),
                connected: true,
                battery,
            },
            tx_char,
            rx_char,
            ctl_char,
        })
    }

    pub async fn start_listening(
        &self,
        auto_open_on_search: bool,
    ) -> Result<(mpsc::Receiver<AtvvEvent>, AtvvController)> {
        let ctl_notify = self
            .ctl_char
            .notify()
            .await
            .context("failed to subscribe to ATVV CTL notifications")?;
        let rx_notify = self
            .rx_char
            .notify()
            .await
            .context("failed to subscribe to ATVV RX notifications")?;

        let (event_tx, event_rx) = mpsc::channel(256);
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<ControlCmd>(32);

        let tx_char = self.tx_char.clone();

        let get_caps = build_get_caps_v1();
        debug!("Sending initial GET_CAPS: {:02x?}", get_caps);
        tx_char
            .write(&get_caps)
            .await
            .context("failed to send ATVV GET_CAPS")?;

        tokio::spawn(async move {
            futures::pin_mut!(ctl_notify, rx_notify);
            let mut caps: Option<AtvvCaps> = None;
            let mut is_v1 = true;
            let mut frame_size: usize = 134;
            let mut stream_id: u8 = 0;
            let mut active_stream_id: Option<u8> = None;
            let mut last_rx_chunk: Vec<u8> = Vec::new();
            let mut v1_chunk_seq: u16 = 0;
            let mut rx_buf: Vec<u8> = Vec::with_capacity(256);
            let mut decoder = ImaAdpcmDecoder::new();

            loop {
                tokio::select! {
                    Some(ctl_bytes) = ctl_notify.next() => {
                        debug!("ATVV CTL <- {:02x?}", ctl_bytes);
                        match parse_control_msg(&ctl_bytes) {
                            AtvvControlMsg::CapsResp(c) => {
                                info!(
                                    "ATVV CAPS_RESP: v{}.{}, codecs=0x{:04x}, frame={}B",
                                    c.version_major, c.version_minor, c.codecs_supported, c.bytes_per_frame
                                );
                                is_v1 = c.is_v1();
                                frame_size = c.bytes_per_frame;
                                caps = Some(c.clone());
                                let _ = event_tx.send(AtvvEvent::Capabilities(c)).await;
                            }
                            AtvvControlMsg::StartSearch => {
                                info!("ATVV START_SEARCH received");
                                let _ = event_tx.send(AtvvEvent::StartSearch).await;
                                if auto_open_on_search {
                                    let open = build_mic_open(caps.as_ref());
                                    if let Err(e) = tx_char.write(&open).await {
                                        warn!("Failed to send MIC_OPEN: {e}");
                                    }
                                }
                            }
                            AtvvControlMsg::AudioStart { reason, codec, stream_id: sid } => {
                                // Deduplicate repeated BlueZ PropertiesChanged notifications for the same stream
                                if sid.is_some() && active_stream_id == sid {
                                    debug!("Ignoring duplicate AUDIO_START for stream_id={:?}", sid);
                                    continue;
                                }
                                active_stream_id = sid;
                                last_rx_chunk.clear();
                                rx_buf.clear();
                                decoder.reset(0, 0);
                                v1_chunk_seq = 0;
                                if sid.is_some() {
                                    is_v1 = true;
                                }
                                stream_id = sid.unwrap_or(0);
                                let sample_rate = match codec {
                                    Some(1) => 8_000,
                                    Some(2) => 16_000,
                                    _ => caps.as_ref().map(|c| c.preferred_sample_rate()).unwrap_or(16_000),
                                };
                                info!(
                                    "ATVV AUDIO_START: v1={}, sample_rate={}Hz, stream_id={}",
                                    is_v1, sample_rate, stream_id
                                );
                                let _ = event_tx.send(AtvvEvent::AudioStart {
                                    sample_rate,
                                    stream_id,
                                    reason,
                                }).await;
                            }
                            AtvvControlMsg::AudioStop { reason } => {
                                active_stream_id = None;
                                last_rx_chunk.clear();
                                rx_buf.clear();
                                info!("ATVV AUDIO_STOP: reason={:?}", reason);
                                let _ = event_tx.send(AtvvEvent::AudioStop { reason }).await;
                            }
                            AtvvControlMsg::AudioSync { frame_num, predictor, step_index } => {
                                debug!("ATVV AUDIO_SYNC: frame={}, pred={}, step={}", frame_num, predictor, step_index);
                                decoder.reset(predictor, step_index);
                            }
                            AtvvControlMsg::MicOpenError { error_code } => {
                                warn!("ATVV MIC_OPEN_ERROR: {:?}", error_code);
                                let _ = event_tx.send(AtvvEvent::MicOpenError { error_code }).await;
                            }
                            AtvvControlMsg::Unknown(raw) => {
                                debug!("ATVV CTL unknown: {:02x?}", raw);
                                let _ = event_tx.send(AtvvEvent::UnknownControl(raw)).await;
                            }
                        }
                    }
                    Some(rx_chunk) = rx_notify.next() => {
                        // Deduplicate identical consecutive BLE notifications (can happen if BlueZ fans out PropertiesChanged)
                        if !rx_chunk.is_empty() && rx_chunk == last_rx_chunk {
                            continue;
                        }
                        last_rx_chunk.clear();
                        last_rx_chunk.extend_from_slice(&rx_chunk);

                        if is_v1 {
                            let samples = decoder.decode_raw_stream(&rx_chunk);
                            let seq_num = v1_chunk_seq;
                            v1_chunk_seq = v1_chunk_seq.wrapping_add(1);
                            let _ = event_tx.send(AtvvEvent::AudioFrame {
                                seq_num,
                                samples,
                            }).await;
                        } else {
                            rx_buf.extend_from_slice(&rx_chunk);
                            while rx_buf.len() >= frame_size {
                                let frame: Vec<u8> = rx_buf.drain(..frame_size).collect();
                                if let Some(decoded) = decoder.decode_atvv_frame(&frame) {
                                    let _ = event_tx.send(AtvvEvent::AudioFrame {
                                        seq_num: decoded.seq_num,
                                        samples: decoded.samples,
                                    }).await;
                                }
                            }
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            ControlCmd::OpenMic => {
                                active_stream_id = None;
                                last_rx_chunk.clear();
                                rx_buf.clear();
                                let open = build_mic_open(caps.as_ref());
                                debug!("Sending MIC_OPEN: {:02x?}", open);
                                if let Err(e) = tx_char.write(&open).await {
                                    warn!("Failed to send MIC_OPEN: {e}");
                                }
                            }
                            ControlCmd::CloseMic => {
                                active_stream_id = None;
                                last_rx_chunk.clear();
                                let close = build_mic_close(is_v1, stream_id);
                                debug!("Sending MIC_CLOSE: {:02x?}", close);
                                if let Err(e) = tx_char.write(&close).await {
                                    warn!("Failed to send MIC_CLOSE: {e}");
                                }
                            }
                            ControlCmd::ExtendMic => {
                                let ext: &[u8] = if is_v1 { &[0x0E, 0x00] } else { &[0x0E] };
                                debug!("Sending MIC_EXTEND: {:02x?}", ext);
                                let _ = tx_char.write(ext).await;
                            }
                        }
                    }
                    else => {
                        info!("ATVV notification stream ended");
                        break;
                    }
                }
            }
        });

        Ok((event_rx, AtvvController { cmd_tx }))
    }
}

#[allow(clippy::enum_variant_names)]
enum ControlCmd {
    OpenMic,
    CloseMic,
    ExtendMic,
}

#[derive(Clone)]
pub struct AtvvController {
    cmd_tx: mpsc::Sender<ControlCmd>,
}

impl AtvvController {
    pub async fn open_mic(&self) -> Result<()> {
        self.cmd_tx
            .send(ControlCmd::OpenMic)
            .await
            .map_err(|_| anyhow!("ATVV loop closed"))
    }

    pub async fn close_mic(&self) -> Result<()> {
        self.cmd_tx
            .send(ControlCmd::CloseMic)
            .await
            .map_err(|_| anyhow!("ATVV loop closed"))
    }

    pub async fn extend_mic(&self) -> Result<()> {
        self.cmd_tx
            .send(ControlCmd::ExtendMic)
            .await
            .map_err(|_| anyhow!("ATVV loop closed"))
    }
}
