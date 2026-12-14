//! Linux evdev input discovery and button translation.

use std::path::PathBuf;

use anyhow::{Context, Result};
use evdev::{BusType, Device, EventSummary, KeyCode};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::domain::{ButtonInputEvent, RemoteButton};

#[derive(Debug, Clone)]
pub struct InputDeviceInfo {
    pub path: PathBuf,
    pub name: String,
    pub uniq: Option<String>,
    pub bus_type: BusType,
}

/// List readable Bluetooth evdev input devices.
pub fn discover_bluetooth_inputs() -> Vec<InputDeviceInfo> {
    let mut devices = Vec::new();
    for (path, dev) in evdev::enumerate() {
        if dev.input_id().bus_type() == BusType::BUS_BLUETOOTH {
            devices.push(InputDeviceInfo {
                path,
                name: dev.name().unwrap_or("Unknown").to_string(),
                uniq: dev.unique_name().map(ToString::to_string),
                bus_type: dev.input_id().bus_type(),
            });
        }
    }
    devices
}

/// Map a Linux evdev `KeyCode` to our platform-agnostic `RemoteButton`.
pub fn map_evdev_key(key: KeyCode) -> RemoteButton {
    match key.code() {
        353 | 28 => RemoteButton::Select, // KEY_SELECT / KEY_ENTER
        103 => RemoteButton::Up,          // KEY_UP
        108 => RemoteButton::Down,        // KEY_DOWN
        105 => RemoteButton::Left,        // KEY_LEFT
        106 => RemoteButton::Right,       // KEY_RIGHT
        158 | 1 => RemoteButton::Back,    // KEY_BACK / KEY_ESC
        172 => RemoteButton::Home,        // KEY_HOMEPAGE
        583 | 217 => RemoteButton::Voice, // KEY_ASSISTANT / KEY_SEARCH
        113 => RemoteButton::Mute,        // KEY_MUTE
        115 => RemoteButton::VolumeUp,    // KEY_VOLUMEUP
        114 => RemoteButton::VolumeDown,  // KEY_VOLUMEDOWN
        152 | 116 => RemoteButton::Power, // KEY_COFFEE / KEY_POWER
        377 => RemoteButton::Input,       // KEY_TV
        588 => RemoteButton::App1,        // Chromecast Remote YouTube
        589 => RemoteButton::App2,        // Chromecast Remote Netflix
        other => RemoteButton::Custom(other),
    }
}

pub fn open_device(path: &PathBuf, grab: bool) -> Result<Device> {
    let mut dev = Device::open(path).with_context(|| {
        format!(
            "failed to open {} (check 70-solakey.rules udev permissions)",
            path.display()
        )
    })?;
    if grab {
        dev.grab()
            .with_context(|| format!("failed to exclusively grab {}", path.display()))?;
    }
    Ok(dev)
}

/// Spawn a blocking OS thread reading `ButtonInputEvent`s from an evdev device.
pub fn spawn_evdev_reader(
    path: PathBuf,
    grab: bool,
    tx: mpsc::Sender<ButtonInputEvent>,
) -> Result<std::thread::JoinHandle<()>> {
    let mut dev = open_device(&path, grab)?;
    let dev_name = dev.name().unwrap_or("Unknown").to_string();
    info!("evdev reader started on '{}' ({}, grab={})", dev_name, path.display(), grab);

    let handle = std::thread::Builder::new()
        .name("solakey-evdev".into())
        .spawn(move || {
            loop {
                match dev.fetch_events() {
                    Ok(events) => {
                        for ev in events {
                            if let EventSummary::Key(_, key, value) = ev.destructure() {
                                let btn = map_evdev_key(key);
                                let msg = match value {
                                    1 => Some(ButtonInputEvent::Pressed(btn)),
                                    0 => Some(ButtonInputEvent::Released(btn)),
                                    _ => None, // ignore kernel repeat (2); remapper handles hold/long-press
                                };
                                if let Some(m) = msg {
                                    if tx.blocking_send(m).is_err() {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        warn!("evdev read ended on {}: {e}", path.display());
                        break;
                    }
                }
            }
        })?;

    Ok(handle)
}
