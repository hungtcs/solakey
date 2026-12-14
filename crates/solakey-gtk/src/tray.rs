//! SNI (StatusNotifierItem) system tray icon for GNOME AppIndicator & other Linux desktops.

use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::{MenuItem, ToolTip, Tray, TrayService};
use solakey_core::domain::EngineSnapshot;
use tokio::sync::mpsc;

/// User actions triggered from the SNI tray icon / context menu.
#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowWindow,
    SwitchProfile(String),
    ToggleMic,
    Quit,
}

#[derive(Debug, Clone)]
pub struct TrayState {
    pub active_profile: String,
    pub profiles: Vec<String>,
    pub remote_name: Option<String>,
    pub battery: Option<u8>,
    pub connected: bool,
    pub mic_active: bool,
}

impl TrayState {
    pub fn from_snapshot(snap: &EngineSnapshot, profiles: Vec<String>) -> Self {
        let connected = snap.remote.is_some() || snap.input_connected;
        let (remote_name, battery) = match &snap.remote {
            Some(r) => (Some(r.name.clone()), r.battery),
            None => (snap.input_device_name.clone(), None),
        };
        Self {
            active_profile: snap.active_profile.clone(),
            profiles,
            remote_name,
            battery,
            connected,
            mic_active: snap.mic_active,
        }
    }
}

struct SolaKeyTray {
    state: TrayState,
    action_tx: mpsc::UnboundedSender<TrayAction>,
}

impl Tray for SolaKeyTray {
    fn id(&self) -> String {
        "solakey".into()
    }

    fn title(&self) -> String {
        "SolaKey".into()
    }

    fn icon_name(&self) -> String {
        if self.state.mic_active {
            "microphone-sensitivity-high-symbolic".into()
        } else if self.state.connected {
            "audio-input-microphone-symbolic".into()
        } else {
            "microphone-sensitivity-muted-symbolic".into()
        }
    }

    fn tool_tip(&self) -> ToolTip {
        let status = if self.state.mic_active {
            "正在收音"
        } else if self.state.connected {
            "已连接"
        } else {
            "休眠 / 等待唤醒"
        };
        let bat = self
            .state
            .battery
            .map(|b| format!(" · 电量 {b}%"))
            .unwrap_or_default();
        ToolTip {
            icon_name: self.icon_name(),
            icon_pixmap: Vec::new(),
            title: format!("SolaKey ({status}{bat})"),
            description: format!("当前方案：{}", self.state.active_profile),
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.action_tx.send(TrayAction::ShowWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> = Vec::new();

        // Status header (disabled info item)
        let status_label = match (&self.state.remote_name, self.state.battery) {
            (Some(name), Some(bat)) if self.state.connected => format!("{name} · 电量 {bat}%"),
            (Some(name), None) if self.state.connected => format!("{name} · 已连接"),
            _ => "遥控器休眠 / 等待连接".into(),
        };
        items.push(
            StandardItem {
                label: status_label,
                enabled: false,
                ..Default::default()
            }
            .into(),
        );

        items.push(
            StandardItem {
                label: "打开 SolaKey 主窗口".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.action_tx.send(TrayAction::ShowWindow);
                }),
                ..Default::default()
            }
            .into(),
        );

        items.push(MenuItem::Separator);

        // Profile selector items
        for prof in &self.state.profiles {
            let p_name = prof.clone();
            let checked = *prof == self.state.active_profile;
            items.push(
                CheckmarkItem {
                    label: format!("方案：{prof}"),
                    checked,
                    activate: Box::new(move |this: &mut Self| {
                        let _ = this.action_tx.send(TrayAction::SwitchProfile(p_name.clone()));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }

        items.push(MenuItem::Separator);

        // Quick mic toggle
        items.push(
            StandardItem {
                label: if self.state.mic_active {
                    "停止虚拟麦克风收音".into()
                } else {
                    "开启虚拟麦克风收音".into()
                },
                activate: Box::new(|this: &mut Self| {
                    let _ = this.action_tx.send(TrayAction::ToggleMic);
                }),
                ..Default::default()
            }
            .into(),
        );

        items.push(MenuItem::Separator);

        // Quit
        items.push(
            StandardItem {
                label: "退出 SolaKey".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.action_tx.send(TrayAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        );

        items
    }
}

/// Handle to update the running SNI tray icon from the GTK main loop.
pub struct TrayController {
    handle: ksni::Handle<SolaKeyTray>,
}

impl TrayController {
    pub fn spawn(
        initial_state: TrayState,
    ) -> (Self, mpsc::UnboundedReceiver<TrayAction>) {
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        let tray = SolaKeyTray {
            state: initial_state,
            action_tx,
        };
        let service = TrayService::new(tray);
        let handle = service.handle();
        service.spawn();
        (Self { handle }, action_rx)
    }

    pub fn update(&self, new_state: TrayState) {
        self.handle.update(move |tray| {
            tray.state = new_state;
        });
    }

    pub fn shutdown(&self) {
        self.handle.shutdown();
    }
}
