//! SNI (StatusNotifierItem) system tray icon for GNOME AppIndicator & other Linux desktops.

use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::{Icon, MenuItem, ToolTip, Tray, TrayService};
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
        String::new()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![
            render_remote_tray_icon(32, self.state.connected, self.state.mic_active),
            render_remote_tray_icon(64, self.state.connected, self.state.mic_active),
        ]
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
            icon_name: "io.github.hungtcs.SolaKey".into(),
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

/// Signed distance to an axis-aligned rounded box centered at `(cx, cy)` with half-extents `(hx, hy)` and corner radius `r`.
fn sd_rounded_box(x: f32, y: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - (hx - r);
    let qy = (y - cy).abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

/// Render a bold, full-sized pure-white GNOME symbolic remote icon (ARGB32).
/// Sized to match standard GNOME top-bar symbolic icons (~94% height, ~68% width).
fn render_remote_tray_icon(size: i32, connected: bool, mic_active: bool) -> Icon {
    let w = size as usize;
    let h = size as usize;
    let s = size as f32;
    let aa = 1.0 / s;
    let mut data = vec![0u8; w * h * 4];

    let base_alpha: f32 = if connected || mic_active { 1.0 } else { 0.48 };
    let (cx, hx, corner_r) = if mic_active {
        (0.35f32, 0.27f32, 0.14f32)
    } else {
        (0.50f32, 0.34f32, 0.20f32)
    };
    let cy = 0.50f32;
    let hy = 0.47f32;

    for py in 0..h {
        for px in 0..w {
            let x = (px as f32 + 0.5) / s;
            let y = (py as f32 + 0.5) / s;

            // Bold rounded-rectangle remote body filling almost the full height & substantial width
            let d_body = sd_rounded_box(x, y, cx, cy, hx, hy, corner_r);
            let mut cov = (0.5 - d_body / aa).clamp(0.0, 1.0);

            // Cut out top D-pad ring groove (leaves a crisp solid center OK dot)
            let dpad_y = 0.31f32;
            let ring_r = if mic_active { 0.135 } else { 0.165 };
            let ring_half_w = if mic_active { 0.036 } else { 0.044 };
            let d_dpad = ((x - cx).powi(2) + (y - dpad_y).powi(2)).sqrt();
            let d_ring = (d_dpad - ring_r).abs() - ring_half_w;
            let ring_cut = (0.5 - d_ring / aa).clamp(0.0, 1.0);
            cov *= 1.0 - ring_cut;

            // Cut out 2x2 bold circular button holes below D-pad
            let bx_off = if mic_active { 0.105 } else { 0.13 };
            let hole_r = if mic_active { 0.056 } else { 0.068 };
            let holes = [
                (cx - bx_off, 0.60, hole_r),
                (cx + bx_off, 0.60, hole_r),
                (cx - bx_off, 0.78, hole_r),
                (cx + bx_off, 0.78, hole_r),
            ];
            for (hx_p, hy_p, hr) in holes {
                let dh = ((x - hx_p).powi(2) + (y - hy_p).powi(2)).sqrt() - hr;
                let cut = (0.5 - dh / aa).clamp(0.0, 1.0);
                cov *= 1.0 - cut;
            }

            // When mic is actively streaming, draw two bold pure-white sound wave arcs on the right
            if mic_active && x > cx + hx + 0.03 {
                let wx = x - (cx + 0.16);
                let wy = y - 0.50;
                let dw = (wx * wx + wy * wy).sqrt();
                if wy.abs() <= dw * 0.74 {
                    let w1 = (0.5 - ((dw - 0.25).abs() - 0.042) / aa).clamp(0.0, 1.0);
                    let w2 = (0.5 - ((dw - 0.40).abs() - 0.042) / aa).clamp(0.0, 1.0);
                    cov = cov.max(w1).max(w2);
                }
            }

            if cov > 0.02 {
                let idx = (py * w + px) * 4;
                let a = (cov * base_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                data[idx] = a;
                data[idx + 1] = 255;
                data[idx + 2] = 255;
                data[idx + 3] = 255;
            }
        }
    }

    Icon {
        width: size,
        height: size,
        data,
    }
}
