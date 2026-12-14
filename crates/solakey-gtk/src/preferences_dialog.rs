//! Application Preferences dialog (`AdwPreferencesDialog`):
//! - Local ASR settings (enable, recognition language, CPU threads)
//! - Remote & button feel (exclusive grab, long-press threshold)
//! - System integration (autostart, GNOME IBus input-source health & one-click enable)

use std::path::PathBuf;

use gtk4::prelude::*;
use gtk4::{Adjustment, Align, Button, Label, StringList};
use libadwaita as adw;
use libadwaita::prelude::*;
use solakey_core::domain::{AppConfig, EngineCommand};
use solakey_core::engine::EngineHandle;

use crate::ibus_setup::{IbusSetupStatus, check_ibus_setup, enable_gnome_ibus_source};

const LANG_CODES: &[&str] = &["auto", "zh", "en", "ja", "ko", "yue"];
const LANG_LABELS: &[&str] = &[
    "自动检测（中/英/日/韩/粤）",
    "简体中文 (zh)",
    "English (en)",
    "日本語 (ja)",
    "한국어 (ko)",
    "粤语 (yue)",
];

pub fn open_preferences_dialog<F: Fn() + 'static>(
    parent: &impl IsA<gtk4::Widget>,
    engine: EngineHandle,
    config_path: PathBuf,
    rt_handle: tokio::runtime::Handle,
    autostart_enabled: bool,
    on_toggle_autostart: impl Fn(bool) -> anyhow::Result<()> + 'static,
    on_status_changed: F,
) {
    let dialog = adw::PreferencesDialog::builder()
        .title("偏好设置")
        .content_width(520)
        .content_height(560)
        .build();

    let page = adw::PreferencesPage::new();
    let cfg = engine.config();

    let save_and_reload = {
        let eng = engine.clone();
        let path = config_path.clone();
        let rt = rt_handle.clone();
        move |new_cfg: AppConfig, reload_asr: bool| {
            let eng = eng.clone();
            let path = path.clone();
            rt.spawn(async move {
                let _ = eng.save_and_reload_config(&path, new_cfg).await;
                if reload_asr {
                    let _ = eng.send_command(EngineCommand::ReloadAsr).await;
                }
            });
        }
    };

    // === Group 1: Local Speech Recognition (ASR) ===
    let asr_group = adw::PreferencesGroup::builder()
        .title("本地离线语音识别 (ASR)")
        .description("修改识别语言或线程数后会自动热重载本地 SenseVoice 模型")
        .build();

    let asr_enable_row = adw::SwitchRow::builder()
        .title("启用本地语音输入")
        .subtitle("关闭后语音输入动作不会调用本地识别模型")
        .active(cfg.asr.enabled)
        .build();
    {
        let eng = engine.clone();
        let save = save_and_reload.clone();
        asr_enable_row.connect_active_notify(move |row| {
            let mut c = eng.config();
            if c.asr.enabled != row.is_active() {
                c.asr.enabled = row.is_active();
                save(c, true);
            }
        });
    }
    asr_group.add(&asr_enable_row);

    let lang_row = adw::ComboRow::builder()
        .title("识别语言")
        .subtitle("默认自动检测中英混输")
        .model(&StringList::new(LANG_LABELS))
        .build();
    let lang_idx = LANG_CODES
        .iter()
        .position(|&code| code == cfg.asr.language)
        .unwrap_or(0);
    lang_row.set_selected(lang_idx as u32);
    {
        let eng = engine.clone();
        let save = save_and_reload.clone();
        lang_row.connect_selected_notify(move |row| {
            let idx = row.selected() as usize;
            if let Some(&code) = LANG_CODES.get(idx) {
                let mut c = eng.config();
                if c.asr.language != code {
                    c.asr.language = code.to_string();
                    save(c, true);
                }
            }
        });
    }
    asr_group.add(&lang_row);

    let threads_adj = Adjustment::new(
        cfg.asr.num_threads.clamp(1, 16) as f64,
        1.0,
        16.0,
        1.0,
        2.0,
        0.0,
    );
    let threads_row = adw::SpinRow::builder()
        .title("ONNX 推理线程数")
        .subtitle("建议设为 4（高核心 CPU 可适当调大）")
        .adjustment(&threads_adj)
        .build();
    {
        let eng = engine.clone();
        let save = save_and_reload.clone();
        threads_row.connect_value_notify(move |row| {
            let v = row.value().round() as usize;
            let mut c = eng.config();
            if c.asr.num_threads != v {
                c.asr.num_threads = v;
                save(c, true);
            }
        });
    }
    asr_group.add(&threads_row);
    page.add(&asr_group);

    // === Group 2: Remote & Button Feel ===
    let device_group = adw::PreferencesGroup::builder()
        .title("遥控器与按键手感")
        .build();

    let lp_adj = Adjustment::new(
        cfg.device.long_press_ms.clamp(200, 1200) as f64,
        200.0,
        1200.0,
        50.0,
        100.0,
        0.0,
    );
    let lp_row = adw::SpinRow::builder()
        .title("长按判定时间（毫秒）")
        .subtitle("仅对同时配置了「长按」动作的按键生效；未配长按时短按立即触发并支持按住连发")
        .adjustment(&lp_adj)
        .build();
    {
        let eng = engine.clone();
        let save = save_and_reload.clone();
        lp_row.connect_value_notify(move |row| {
            let ms = row.value().round() as u64;
            let mut c = eng.config();
            if c.device.long_press_ms != ms {
                c.device.long_press_ms = ms;
                save(c, false);
            }
        });
    }
    device_group.add(&lp_row);

    let grab_row = adw::SwitchRow::builder()
        .title("独占拦截遥控器原始按键")
        .subtitle("避免系统同时响应遥控器自带的音量 / 返回键（重连或重启后生效）")
        .active(cfg.device.grab_input)
        .build();
    {
        let eng = engine.clone();
        let save = save_and_reload.clone();
        grab_row.connect_active_notify(move |row| {
            let mut c = eng.config();
            if c.device.grab_input != row.is_active() {
                c.device.grab_input = row.is_active();
                save(c, false);
            }
        });
    }
    device_group.add(&grab_row);
    page.add(&device_group);

    // === Group 3: System Integration ===
    let sys_group = adw::PreferencesGroup::builder()
        .title("系统集成")
        .build();

    let autostart_row = adw::SwitchRow::builder()
        .title("开机自动启动")
        .subtitle("登录后自动在后台静默运行（可通过顶部托盘图标唤起）")
        .active(autostart_enabled)
        .build();
    autostart_row.connect_active_notify(move |row| {
        if let Err(e) = on_toggle_autostart(row.is_active()) {
            tracing::error!("Failed to toggle autostart from preferences: {e}");
        }
    });
    sys_group.add(&autostart_row);

    // IBus input-source health row
    let ibus_status = check_ibus_setup();
    let ibus_row = adw::ActionRow::builder()
        .title("GNOME IBus 语音输入源")
        .build();

    let status_lbl = Label::new(None);
    status_lbl.set_valign(Align::Center);
    status_lbl.add_css_class("caption-heading");

    let fix_btn = Button::with_label("一键启用");
    fix_btn.set_valign(Align::Center);
    fix_btn.add_css_class("suggested-action");

    match ibus_status {
        IbusSetupStatus::Ready => {
            ibus_row.set_subtitle("已注册到 GNOME 输入源，可直接用于实时语音上屏");
            status_lbl.set_text("已就绪");
            status_lbl.add_css_class("success");
            ibus_row.add_suffix(&status_lbl);
        }
        IbusSetupStatus::NeedsGnomeSource => {
            ibus_row.set_subtitle("已安装组件，但尚未加入当前用户的 GNOME 输入源");
            ibus_row.add_suffix(&status_lbl);
            ibus_row.add_suffix(&fix_btn);
            status_lbl.set_visible(false);

            let row_ref = ibus_row.clone();
            let lbl_ref = status_lbl.clone();
            let btn_ref = fix_btn.clone();
            fix_btn.connect_clicked(move |_| match enable_gnome_ibus_source() {
                Ok(()) => {
                    btn_ref.set_visible(false);
                    lbl_ref.set_text("已就绪");
                    lbl_ref.add_css_class("success");
                    lbl_ref.set_visible(true);
                    row_ref.set_subtitle("已成功加入 GNOME 输入源，可直接使用语音输入");
                    on_status_changed();
                }
                Err(e) => {
                    row_ref.set_subtitle(&format!("启用失败：{e}"));
                }
            });
        }
        IbusSetupStatus::ComponentMissing => {
            ibus_row.set_subtitle("未检测到 /usr/share/ibus/component/solakey.xml，请先通过安装包或 install-local.sh 安装");
            status_lbl.set_text("未安装");
            status_lbl.add_css_class("warning");
            ibus_row.add_suffix(&status_lbl);
        }
        IbusSetupStatus::NotApplicable => {
            ibus_row.set_subtitle("当前桌面环境未使用 GNOME gsettings 输入源");
            status_lbl.set_text("不适用");
            status_lbl.add_css_class("dim-label");
            ibus_row.add_suffix(&status_lbl);
        }
    }
    sys_group.add(&ibus_row);
    page.add(&sys_group);

    dialog.add(&page);
    dialog.present(Some(parent));
}
