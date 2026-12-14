//! Lightweight transient GNOME desktop notifications (in-place replacement, no history clutter).

use std::sync::atomic::{AtomicU32, Ordering};

use notify_rust::{Hint, Notification, Timeout};
use tracing::debug;

/// Reusable notification ID so rapid profile switches update in place instead of stacking.
static PROFILE_NOTIF_ID: AtomicU32 = AtomicU32::new(0);

/// Show a brief, transient desktop HUD notification when the active profile changes.
pub fn notify_profile_switched(profile_name: &str) {
    let body = format!("当前按键方案：{profile_name}");
    std::thread::spawn(move || {
        let prev_id = PROFILE_NOTIF_ID.load(Ordering::Relaxed);
        let mut notif = Notification::new();
        notif
            .appname("SolaKey")
            .summary("SolaKey · 切换方案")
            .body(&body)
            .icon("input-gaming-symbolic")
            .hint(Hint::Transient(true))
            .hint(Hint::Category("device".into()))
            .timeout(Timeout::Milliseconds(1800));
        if prev_id != 0 {
            notif.id(prev_id);
        }
        match notif.show() {
            Ok(handle) => {
                PROFILE_NOTIF_ID.store(handle.id(), Ordering::Relaxed);
            }
            Err(e) => {
                debug!("Desktop notification unavailable: {e}");
            }
        }
    });
}

/// Show a brief transient notification when the app hides to the background for the first time.
pub fn notify_minimized_to_background() {
    std::thread::spawn(|| {
        let _ = Notification::new()
            .appname("SolaKey")
            .summary("SolaKey 已转入后台运行")
            .body("按键映射与虚拟麦克风持续生效，可通过托盘图标或重新打开应用唤起窗口。")
            .icon("audio-input-microphone-symbolic")
            .hint(Hint::Transient(true))
            .timeout(Timeout::Milliseconds(2500))
            .show();
    });
}
