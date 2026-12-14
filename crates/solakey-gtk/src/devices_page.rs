//! Page 1: Device Card List (GNOME / libadwaita card grid).

use gtk4::gio;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, FlowBox, Image, Label, MenuButton, Orientation, ScrolledWindow,
    SelectionMode,
};
use libadwaita as adw;
use solakey_core::domain::EngineSnapshot;

use crate::ibus_setup::{IbusSetupStatus, check_ibus_setup, enable_gnome_ibus_source};
use crate::remote_canvas::RemoteCanvas;

#[derive(Clone)]
pub struct DevicesPage {
    pub nav_page: adw::NavigationPage,
    model_banner: adw::Banner,
    ibus_banner: adw::Banner,
    thumb_canvas: RemoteCanvas,
    device_name_label: Label,
    status_badge: Label,
    battery_label: Label,
    profile_label: Label,
    mic_label: Label,
}

impl DevicesPage {
    pub fn new<F: Fn() + 'static, M: Fn() + 'static>(
        on_open_device: F,
        on_open_models: M,
    ) -> Self {
        let header = adw::HeaderBar::new();
        let title = adw::WindowTitle::new("SolaKey", "蓝牙语音遥控器控制台");
        header.set_title_widget(Some(&title));

        // Primary GNOME menu (Preferences + Model Manager + Autostart + About + Quit)
        let menu = gio::Menu::new();
        let sec_tools = gio::Menu::new();
        sec_tools.append(Some("偏好设置…"), Some("app.open-preferences"));
        sec_tools.append(Some("本地语音模型管理…"), Some("app.open-models"));
        sec_tools.append(Some("开机自动启动（后台运行）"), Some("app.toggle-autostart"));
        menu.append_section(None, &sec_tools);

        let sec_app = gio::Menu::new();
        sec_app.append(Some("关于 SolaKey"), Some("app.about"));
        sec_app.append(Some("退出 SolaKey"), Some("app.quit"));
        menu.append_section(None, &sec_app);

        let menu_btn = MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu)
            .tooltip_text("主菜单")
            .build();
        header.pack_end(&menu_btn);

        // First-run guidance banner shown only when no local SenseVoice model is installed
        let model_banner = adw::Banner::builder()
            .title("尚未下载本地离线语音模型（SenseVoice-Small），下载后可开启实时语音输入")
            .button_label("立即下载")
            .revealed(solakey_core::asr::SenseVoiceRecognizer::discover_default_model_dir().is_none())
            .build();
        model_banner.connect_button_clicked(move |_| on_open_models());

        // GNOME IBus input-source banner (shown if component is installed but not yet added to GNOME sources)
        let ibus_banner = adw::Banner::builder()
            .title("尚未将 SolaKey 语音输入法加入 GNOME 输入源，启用后语音听写即可自动上屏")
            .button_label("一键启用")
            .revealed(check_ibus_setup() == IbusSetupStatus::NeedsGnomeSource)
            .build();
        {
            let banner_ref = ibus_banner.clone();
            ibus_banner.connect_button_clicked(move |_| match enable_gnome_ibus_source() {
                Ok(()) => banner_ref.set_revealed(false),
                Err(e) => {
                    tracing::warn!("Failed to enable GNOME IBus source: {e}");
                    banner_ref.set_title(&format!("启用失败：{e}"));
                }
            });
        }

        // Scrolled container with centered AdwClamp
        let scroll = ScrolledWindow::new();
        scroll.set_vexpand(true);
        scroll.set_hexpand(true);

        let clamp = adw::Clamp::builder()
            .maximum_size(920)
            .tightening_threshold(600)
            .build();

        let outer = GtkBox::new(Orientation::Vertical, 20);
        outer.set_margin_top(28);
        outer.set_margin_bottom(28);
        outer.set_margin_start(24);
        outer.set_margin_end(24);

        let section_title = Label::new(Some("我的设备"));
        section_title.set_halign(Align::Start);
        section_title.add_css_class("title-2");
        outer.append(&section_title);

        let flow = FlowBox::new();
        flow.set_selection_mode(SelectionMode::None);
        flow.set_max_children_per_line(2);
        flow.set_min_children_per_line(1);
        flow.set_column_spacing(18);
        flow.set_row_spacing(18);
        flow.set_homogeneous(false);

        // Build primary Chromecast Remote card
        let card_btn = Button::new();
        card_btn.add_css_class("card");
        card_btn.set_hexpand(false);
        card_btn.set_cursor_from_name(Some("pointer"));
        card_btn.connect_clicked(move |_| on_open_device());

        let card_inner = GtkBox::new(Orientation::Horizontal, 20);
        card_inner.set_margin_top(18);
        card_inner.set_margin_bottom(18);
        card_inner.set_margin_start(18);
        card_inner.set_margin_end(22);

        // Left: vector G9N9N remote preview thumbnail
        let thumb_canvas = RemoteCanvas::new(false);
        thumb_canvas.widget.set_valign(Align::Center);
        card_inner.append(&thumb_canvas.widget);

        // Right: device info stack
        let info_box = GtkBox::new(Orientation::Vertical, 10);
        info_box.set_valign(Align::Center);
        info_box.set_hexpand(true);
        info_box.set_width_request(230);

        let device_name_label = Label::new(Some("Chromecast Remote"));
        device_name_label.set_halign(Align::Start);
        device_name_label.add_css_class("title-2");
        info_box.append(&device_name_label);

        let model_label = Label::new(Some("Google TV · G9N9N (ATVV)"));
        model_label.set_halign(Align::Start);
        model_label.add_css_class("dim-label");
        model_label.add_css_class("caption");
        info_box.append(&model_label);

        // Status + Battery row
        let badges_row = GtkBox::new(Orientation::Horizontal, 10);
        badges_row.set_margin_top(4);

        let status_badge = Label::new(Some("等待连接"));
        status_badge.add_css_class("caption");
        status_badge.add_css_class("dim-label");
        badges_row.append(&status_badge);

        let sep = Label::new(Some("·"));
        sep.add_css_class("dim-label");
        badges_row.append(&sep);

        let battery_label = Label::new(Some("电量 --"));
        battery_label.add_css_class("caption");
        battery_label.add_css_class("dim-label");
        badges_row.append(&battery_label);

        info_box.append(&badges_row);

        // Profile + Mic info rows
        let meta_box = GtkBox::new(Orientation::Vertical, 4);
        meta_box.set_margin_top(8);

        let profile_label = Label::new(Some("方案：Vibe Coding"));
        profile_label.set_halign(Align::Start);
        profile_label.add_css_class("caption");
        meta_box.append(&profile_label);

        let mic_label = Label::new(Some("虚拟麦克风：SolaKey Remote Mic"));
        mic_label.set_halign(Align::Start);
        mic_label.add_css_class("caption");
        mic_label.add_css_class("dim-label");
        meta_box.append(&mic_label);

        info_box.append(&meta_box);

        // Enter hint row
        let action_hint = GtkBox::new(Orientation::Horizontal, 6);
        action_hint.set_margin_top(10);
        let hint_lbl = Label::new(Some("配置按键与麦克风"));
        hint_lbl.add_css_class("accent");
        hint_lbl.add_css_class("caption");
        let chevron = Image::from_icon_name("go-next-symbolic");
        chevron.add_css_class("accent");
        action_hint.append(&hint_lbl);
        action_hint.append(&chevron);
        info_box.append(&action_hint);

        card_inner.append(&info_box);
        card_btn.set_child(Some(&card_inner));
        flow.insert(&card_btn, -1);

        outer.append(&flow);

        // Footer tip
        let tip = Label::new(Some(
            "提示：点击设备卡片进入可视化按键映射与虚拟麦克风控制台；蓝牙遥控器休眠后会自动重连。",
        ));
        tip.set_halign(Align::Start);
        tip.set_wrap(true);
        tip.add_css_class("dim-label");
        tip.add_css_class("caption");
        tip.set_margin_top(8);
        outer.append(&tip);

        clamp.set_child(Some(&outer));
        scroll.set_child(Some(&clamp));

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.add_top_bar(&model_banner);
        toolbar.add_top_bar(&ibus_banner);
        toolbar.set_content(Some(&scroll));

        let nav_page = adw::NavigationPage::builder()
            .title("设备")
            .tag("devices")
            .child(&toolbar)
            .build();

        Self {
            nav_page,
            model_banner,
            ibus_banner,
            thumb_canvas,
            device_name_label,
            status_badge,
            battery_label,
            profile_label,
            mic_label,
        }
    }

    pub fn refresh_model_banner(&self) {
        let missing =
            solakey_core::asr::SenseVoiceRecognizer::discover_default_model_dir().is_none();
        self.model_banner.set_revealed(missing);
        self.ibus_banner
            .set_revealed(check_ibus_setup() == IbusSetupStatus::NeedsGnomeSource);
    }

    pub fn update_from_snapshot(&self, snap: &EngineSnapshot) {
        let connected = snap.remote.is_some() || snap.input_connected;
        self.thumb_canvas.set_connected(connected);
        self.thumb_canvas.set_mic_active(snap.mic_active);

        if let Some(ref remote) = snap.remote {
            self.device_name_label.set_text(&remote.name);
            self.status_badge.set_text("● 已连接");
            self.status_badge.remove_css_class("dim-label");
            self.status_badge.add_css_class("success");
            if let Some(bat) = remote.battery {
                self.battery_label.set_text(&format!("电量 {bat}%"));
            } else {
                self.battery_label.set_text("电量 --");
            }
        } else if snap.input_connected {
            if let Some(ref name) = snap.input_device_name {
                self.device_name_label.set_text(name);
            }
            self.status_badge.set_text("● 按键已连接");
            self.status_badge.remove_css_class("dim-label");
            self.status_badge.add_css_class("success");
            self.battery_label.set_text("语音待机");
        } else {
            self.status_badge.set_text("○ 休眠 / 等待唤醒");
            self.status_badge.remove_css_class("success");
            self.status_badge.add_css_class("dim-label");
            self.battery_label.set_text("电量 --");
        }

        self.profile_label
            .set_text(&format!("当前方案：{}", snap.active_profile));

        match &snap.virtual_mic_name {
            Some(mic) if snap.mic_active => {
                self.mic_label
                    .set_text(&format!("虚拟麦克风：{mic}（正在收音）"));
            }
            Some(mic) => {
                self.mic_label.set_text(&format!("虚拟麦克风：{mic}"));
            }
            None => {
                self.mic_label.set_text("虚拟麦克风：已关闭");
            }
        }
    }
}
