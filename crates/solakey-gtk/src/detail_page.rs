//! Page 2: Device Detail — Logi Options+ style centered vector remote with
//! surrounding callout button cards and modal `AdwDialog` binding editor.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use std::f64::consts::PI;

use gtk4::cairo;
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, DrawingArea, EventControllerMotion, Image, Label, LevelBar,
    MenuButton, Orientation, Overlay, Popover, ScrolledWindow, Separator,
};
use libadwaita as adw;
use solakey_core::domain::{AppConfig, AudioLevel, EngineCommand, EngineSnapshot, RemoteButton};
use solakey_core::engine::EngineHandle;

use crate::button_editor::{format_binding_summary, open_button_editor};
use crate::profile_dialog::open_profile_manager;
use crate::remote_canvas::RemoteCanvas;

const LEFT_BUTTONS: &[RemoteButton] = &[
    RemoteButton::Up,
    RemoteButton::Left,
    RemoteButton::Select,
    RemoteButton::Back,
    RemoteButton::Home,
    RemoteButton::App1,
    RemoteButton::Power,
];

const RIGHT_BUTTONS: &[RemoteButton] = &[
    RemoteButton::Right,
    RemoteButton::Down,
    RemoteButton::Voice,
    RemoteButton::VolumeUp,
    RemoteButton::VolumeDown,
    RemoteButton::Mute,
    RemoteButton::App2,
    RemoteButton::Input,
];

#[derive(Clone)]
struct CalloutCard {
    button: Button,
    summary_label: Label,
}

struct DetailState {
    mic_active: bool,
}

#[derive(Clone)]
pub struct DetailPage {
    pub nav_page: adw::NavigationPage,
    pub remote_canvas: RemoteCanvas,
    stage_box: GtkBox,
    lines_overlay: DrawingArea,
    left_col: GtkBox,
    right_col: GtkBox,
    window_title: adw::WindowTitle,
    profile_menu_btn: MenuButton,
    profile_popover: Popover,
    profile_popover_box: GtkBox,
    mic_status_label: Label,
    mic_level_bar: LevelBar,
    mic_test_btn: Button,
    toast_overlay: adw::ToastOverlay,
    cards: Rc<HashMap<RemoteButton, CalloutCard>>,
    state: Rc<RefCell<DetailState>>,
    engine: EngineHandle,
    config_path: PathBuf,
    rt_handle: tokio::runtime::Handle,
}

impl DetailPage {
    pub fn new(
        engine: EngineHandle,
        config_path: PathBuf,
        rt_handle: tokio::runtime::Handle,
    ) -> Self {
        let header = adw::HeaderBar::new();
        let window_title = adw::WindowTitle::new("Chromecast Remote", "等待连接…");
        header.set_title_widget(Some(&window_title));

        // Header right: Unified Profile switcher & manager MenuButton
        let cfg = engine.config();
        let profile_popover_box = GtkBox::new(Orientation::Vertical, 2);
        profile_popover_box.set_margin_top(6);
        profile_popover_box.set_margin_bottom(6);
        profile_popover_box.set_margin_start(6);
        profile_popover_box.set_margin_end(6);
        profile_popover_box.set_width_request(210);

        let profile_popover = Popover::new();
        profile_popover.set_child(Some(&profile_popover_box));

        let profile_menu_btn = MenuButton::new();
        profile_menu_btn.set_label(&cfg.active_profile);
        profile_menu_btn.set_popover(Some(&profile_popover));
        profile_menu_btn.set_tooltip_text(Some("切换或管理按键映射方案"));
        header.pack_end(&profile_menu_btn);

        // Scrollable centered canvas stage
        let scroll = ScrolledWindow::new();
        scroll.set_hexpand(true);
        scroll.set_vexpand(true);

        let clamp = adw::Clamp::builder()
            .maximum_size(1160)
            .tightening_threshold(820)
            .build();

        let outer = GtkBox::new(Orientation::Vertical, 18);
        outer.set_margin_top(18);
        outer.set_margin_bottom(22);
        outer.set_margin_start(28);
        outer.set_margin_end(28);
        outer.set_valign(Align::Fill);
        outer.set_vexpand(true);
        outer.set_hexpand(true);

        // 3-column stage: Left Callouts | Center Vector Remote | Right Callouts
        // Expands both horizontally and vertically so cards spread evenly around the remote.
        let stage_box = GtkBox::new(Orientation::Horizontal, 24);
        stage_box.set_halign(Align::Fill);
        stage_box.set_hexpand(true);
        stage_box.set_valign(Align::Fill);
        stage_box.set_vexpand(true);

        let left_col = GtkBox::new(Orientation::Vertical, 8);
        left_col.set_valign(Align::Fill);
        left_col.set_vexpand(true);
        left_col.set_halign(Align::Start);
        left_col.set_width_request(210);

        let center_col = GtkBox::new(Orientation::Vertical, 12);
        center_col.set_valign(Align::Fill);
        center_col.set_vexpand(true);
        center_col.set_halign(Align::Center);
        center_col.set_hexpand(true);

        let remote_canvas = RemoteCanvas::new(true);
        remote_canvas.widget.set_content_width(235);
        remote_canvas.widget.set_content_height(500);
        remote_canvas.widget.set_vexpand(true);
        center_col.append(&remote_canvas.widget);

        let right_col = GtkBox::new(Orientation::Vertical, 8);
        right_col.set_valign(Align::Fill);
        right_col.set_vexpand(true);
        right_col.set_halign(Align::End);
        right_col.set_width_request(210);

        // Build callout cards for left & right columns
        let mut cards_map = HashMap::new();
        for &btn in LEFT_BUTTONS {
            let card = build_callout_card(btn, true);
            left_col.append(&card.button);
            cards_map.insert(btn, card);
        }
        for &btn in RIGHT_BUTTONS {
            let card = build_callout_card(btn, false);
            right_col.append(&card.button);
            cards_map.insert(btn, card);
        }

        stage_box.append(&left_col);
        stage_box.append(&center_col);
        stage_box.append(&right_col);

        let cards_rc = Rc::new(cards_map);

        let lines_overlay = DrawingArea::new();
        lines_overlay.set_can_target(false);
        lines_overlay.set_hexpand(true);
        lines_overlay.set_vexpand(true);
        {
            let stage_ref = stage_box.clone();
            let canvas_ref = remote_canvas.clone();
            let cards_ref = cards_rc.clone();
            lines_overlay.set_draw_func(move |_area, cr, _w, _h| {
                draw_connector_lines(cr, &stage_ref, &canvas_ref, &cards_ref);
            });
        }

        let stage_overlay = Overlay::new();
        stage_overlay.set_halign(Align::Fill);
        stage_overlay.set_hexpand(true);
        stage_overlay.set_valign(Align::Fill);
        stage_overlay.set_vexpand(true);
        stage_overlay.set_child(Some(&stage_box));
        stage_overlay.add_overlay(&lines_overlay);
        stage_overlay.set_measure_overlay(&lines_overlay, false);

        outer.append(&stage_overlay);

        // Bottom Virtual Mic bar (centered, sleek card)
        let mic_clamp = adw::Clamp::builder().maximum_size(520).build();
        let mic_card = GtkBox::new(Orientation::Vertical, 8);
        mic_card.add_css_class("card");

        let mic_inner = GtkBox::new(Orientation::Vertical, 8);
        mic_inner.set_margin_top(12);
        mic_inner.set_margin_bottom(12);
        mic_inner.set_margin_start(16);
        mic_inner.set_margin_end(16);

        let mic_top = GtkBox::new(Orientation::Horizontal, 10);
        let mic_status_label = Label::new(Some("SolaKey Remote Mic · 待机"));
        mic_status_label.set_halign(Align::Start);
        mic_status_label.set_hexpand(true);
        mic_status_label.add_css_class("caption");

        let mic_test_btn = Button::with_label("测试开麦");
        mic_test_btn.add_css_class("flat");
        mic_top.append(&mic_status_label);
        mic_top.append(&mic_test_btn);
        mic_inner.append(&mic_top);

        let mic_level_bar = LevelBar::for_interval(0.0, 1.0);
        mic_level_bar.set_value(0.0);
        mic_inner.append(&mic_level_bar);

        mic_card.append(&mic_inner);
        mic_clamp.set_child(Some(&mic_card));
        outer.append(&mic_clamp);

        clamp.set_child(Some(&outer));
        scroll.set_child(Some(&clamp));

        let toast_overlay = adw::ToastOverlay::new();
        toast_overlay.set_child(Some(&scroll));

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&toast_overlay));

        let nav_page = adw::NavigationPage::builder()
            .title("设备详情")
            .tag("detail")
            .child(&toolbar)
            .build();

        let page = Self {
            nav_page,
            remote_canvas,
            stage_box,
            lines_overlay,
            left_col,
            right_col,
            window_title,
            profile_menu_btn,
            profile_popover,
            profile_popover_box,
            mic_status_label,
            mic_level_bar,
            mic_test_btn,
            toast_overlay,
            cards: cards_rc,
            state: Rc::new(RefCell::new(DetailState {
                mic_active: false,
            })),
            engine,
            config_path,
            rt_handle,
        };

        page.wire_signals();
        page.refresh_overview();
        page
    }

    /// Compact sizing when window is narrower (<= 820px).
    pub fn set_narrow(&self, narrow: bool) {
        if narrow {
            self.stage_box.set_spacing(14);
            self.left_col.set_width_request(165);
            self.right_col.set_width_request(165);
            self.remote_canvas.widget.set_content_width(185);
            self.remote_canvas.widget.set_content_height(430);
        } else {
            self.stage_box.set_spacing(24);
            self.left_col.set_width_request(210);
            self.right_col.set_width_request(210);
            self.remote_canvas.widget.set_content_width(235);
            self.remote_canvas.widget.set_content_height(530);
        }
        self.lines_overlay.queue_draw();
    }

    fn wire_signals(&self) {
        // 1. Clicking any button on the vector remote opens the modal editor dialog
        {
            let this = self.clone();
            self.remote_canvas.connect_button_selected(move |btn| {
                this.lines_overlay.queue_draw();
                this.open_editor_for(btn);
            });
        }

        // Redraw connector lines whenever hover state on the remote changes
        {
            let lines = self.lines_overlay.clone();
            self.remote_canvas.connect_visual_change(move || {
                lines.queue_draw();
            });
        }

        // Redraw connector lines on light/dark theme change
        {
            let lines = self.lines_overlay.clone();
            adw::StyleManager::default().connect_dark_notify(move |_| {
                lines.queue_draw();
            });
        }

        // 2. Wire all surrounding callout cards (hover highlights remote + line, click opens editor)
        for (&btn, card) in self.cards.iter() {
            let motion = EventControllerMotion::new();
            {
                let canvas = self.remote_canvas.clone();
                let lines = self.lines_overlay.clone();
                motion.connect_enter(move |_, _, _| {
                    canvas.set_selected(Some(btn));
                    lines.queue_draw();
                });
            }
            {
                let canvas = self.remote_canvas.clone();
                let lines = self.lines_overlay.clone();
                motion.connect_leave(move |_| {
                    canvas.set_selected(None);
                    lines.queue_draw();
                });
            }
            card.button.add_controller(motion);

            {
                let this = self.clone();
                card.button.connect_clicked(move |_| {
                    this.remote_canvas.set_selected(Some(btn));
                    this.lines_overlay.queue_draw();
                    this.open_editor_for(btn);
                });
            }
        }

        // 3. Test Mic button
        {
            let this = self.clone();
            self.mic_test_btn.connect_clicked(move |_| {
                let want = !this.state.borrow().mic_active;
                let eng = this.engine.clone();
                this.rt_handle.spawn(async move {
                    let _ = eng.send_command(EngineCommand::SetMicActive(want)).await;
                });
            });
        }
    }

    fn open_editor_for(&self, btn: RemoteButton) {
        let cfg = self.engine.config();
        let this_cb = self.clone();
        open_button_editor(&self.toast_overlay, btn, cfg, move |new_cfg, msg| {
            this_cb.save_config(new_cfg, &msg);
        });
    }

    fn save_config(&self, cfg: AppConfig, toast_msg: &str) {
        let eng = self.engine.clone();
        let path = self.config_path.clone();
        self.rt_handle.spawn(async move {
            let _ = eng.save_and_reload_config(&path, cfg).await;
        });
        let toast = adw::Toast::builder().title(toast_msg).timeout(2).build();
        self.toast_overlay.add_toast(toast);
    }

    pub fn set_button_pressed(&self, button: RemoteButton, pressed: bool) {
        self.remote_canvas.set_button_pressed(button, pressed);
        if let Some(card) = self.cards.get(&button) {
            if pressed {
                card.button.add_css_class("suggested-action");
            } else {
                card.button.remove_css_class("suggested-action");
            }
        }
        self.lines_overlay.queue_draw();
    }

    pub fn refresh_overview(&self) {
        let cfg = self.engine.config();
        let prof = cfg.current_profile();

        for (&btn, card) in self.cards.iter() {
            let binding = prof.and_then(|p| p.get_binding(btn));
            let summary = format_binding_summary(binding);
            card.summary_label.set_text(&summary);
            if binding.is_some() && summary != "无动作" {
                card.summary_label.remove_css_class("dim-label");
                card.summary_label.add_css_class("accent");
            } else {
                card.summary_label.remove_css_class("accent");
                card.summary_label.add_css_class("dim-label");
            }
        }

        self.profile_menu_btn.set_label(&cfg.active_profile);
        self.rebuild_profile_popover(&cfg);
    }

    fn rebuild_profile_popover(&self, cfg: &AppConfig) {
        while let Some(child) = self.profile_popover_box.first_child() {
            self.profile_popover_box.remove(&child);
        }

        for prof in &cfg.profiles {
            let is_active = prof.name == cfg.active_profile;
            let row_btn = Button::new();
            row_btn.add_css_class("flat");

            let row_box = GtkBox::new(Orientation::Horizontal, 8);
            let lbl = Label::new(Some(&prof.name));
            lbl.set_halign(Align::Start);
            lbl.set_hexpand(true);
            if is_active {
                lbl.add_css_class("heading");
            }
            row_box.append(&lbl);

            let check = Image::from_icon_name("object-select-symbolic");
            check.set_opacity(if is_active { 1.0 } else { 0.0 });
            row_box.append(&check);

            row_btn.set_child(Some(&row_box));

            let this = self.clone();
            let target_name = prof.name.clone();
            row_btn.connect_clicked(move |_| {
                this.profile_popover.popdown();
                let mut cur = this.engine.config();
                if cur.active_profile != target_name {
                    cur.active_profile = target_name.clone();
                    this.save_config(cur, &format!("已切换到方案「{target_name}」"));
                }
            });

            self.profile_popover_box.append(&row_btn);
        }

        let sep = Separator::new(Orientation::Horizontal);
        sep.set_margin_top(4);
        sep.set_margin_bottom(4);
        self.profile_popover_box.append(&sep);

        let manage_btn = Button::new();
        manage_btn.add_css_class("flat");
        let manage_box = GtkBox::new(Orientation::Horizontal, 8);
        let manage_icon = Image::from_icon_name("document-edit-symbolic");
        let manage_lbl = Label::new(Some("管理方案…"));
        manage_lbl.set_halign(Align::Start);
        manage_lbl.set_hexpand(true);
        manage_box.append(&manage_icon);
        manage_box.append(&manage_lbl);
        manage_btn.set_child(Some(&manage_box));

        {
            let this = self.clone();
            manage_btn.connect_clicked(move |_| {
                this.profile_popover.popdown();
                let cur = this.engine.config();
                let this_cb = this.clone();
                open_profile_manager(&this.toast_overlay, cur, move |new_cfg, msg| {
                    this_cb.save_config(new_cfg, &msg);
                });
            });
        }
        self.profile_popover_box.append(&manage_btn);
    }

    pub fn update_from_snapshot(&self, snap: &EngineSnapshot) {
        let connected = snap.remote.is_some() || snap.input_connected;
        self.remote_canvas.set_connected(connected);
        self.remote_canvas.set_mic_active(snap.mic_active);
        self.state.borrow_mut().mic_active = snap.mic_active;

        if let Some(ref remote) = snap.remote {
            self.window_title.set_title(&remote.name);
            let bat = remote
                .battery
                .map(|b| format!("电量 {b}%"))
                .unwrap_or_else(|| "电量 --".into());
            self.window_title
                .set_subtitle(&format!("已连接 · {bat} · {}", remote.id));
        } else if snap.input_connected {
            self.window_title.set_subtitle("按键已连接 · 语音待机");
        } else {
            self.window_title.set_subtitle("休眠 / 等待遥控器唤醒…");
        }

        let mic_name = snap
            .virtual_mic_name
            .as_deref()
            .unwrap_or("SolaKey Remote Mic");
        if snap.mic_active {
            self.mic_status_label
                .set_text(&format!("{mic_name} · 正在收音"));
            self.mic_test_btn.set_label("停止收音");
        } else {
            self.mic_status_label
                .set_text(&format!("{mic_name} · 待机"));
            self.mic_test_btn.set_label("测试开麦");
            self.mic_level_bar.set_value(0.0);
        }
    }

    pub fn update_audio_level(&self, level: AudioLevel) {
        // Natural logarithmic dB scale (-50 dB .. -3 dB -> 0.0 .. 1.0)
        let visual = if level.rms <= 1e-4 {
            0.0
        } else {
            let db = 20.0 * (level.rms as f64).log10();
            ((db + 50.0) / 47.0).clamp(0.0, 1.0)
        };
        self.mic_level_bar.set_value(visual);
    }
}

fn draw_connector_lines(
    cr: &cairo::Context,
    stage: &GtkBox,
    remote_canvas: &RemoteCanvas,
    cards: &HashMap<RemoteButton, CalloutCard>,
) {
    let Some(remote_bounds) = remote_canvas.widget.compute_bounds(stage) else {
        return;
    };
    let rx0 = remote_bounds.x() as f64;
    let ry0 = remote_bounds.y() as f64;

    let is_dark = adw::StyleManager::default().is_dark();
    let idle_rgba = if is_dark {
        (0.75, 0.78, 0.84, 0.22)
    } else {
        (0.25, 0.28, 0.34, 0.22)
    };
    let active_rgba = (0.21, 0.52, 0.89, 0.92); // GNOME Adwaita Blue

    // Draw inactive lines first, then highlighted lines on top so active lines stay crisp
    for pass_active in [false, true] {
        for (&btn, card) in cards {
            let is_active = remote_canvas.is_highlighted(btn);
            if is_active != pass_active {
                continue;
            }
            let Some(cb) = card.button.compute_bounds(stage) else {
                continue;
            };
            let is_left = LEFT_BUTTONS.contains(&btn);
            let start_x = if is_left {
                (cb.x() + cb.width()) as f64
            } else {
                cb.x() as f64
            };
            let start_y = (cb.y() + cb.height() / 2.0) as f64;

            let (ax, ay) = remote_canvas.button_anchor_in_widget(btn);
            let end_x = rx0 + ax;
            let end_y = ry0 + ay;

            // Directional technical callout path: short horizontal stub from card -> smooth diagonal -> anchor
            let stub = ((end_x - start_x).abs() * 0.28).clamp(16.0, 48.0);
            let elbow_x = if is_left {
                start_x + stub
            } else {
                start_x - stub
            };
            let ctrl2_x = (elbow_x + end_x) * 0.5;

            let (r, g, b, a) = if is_active { active_rgba } else { idle_rgba };
            cr.set_source_rgba(r, g, b, a);
            cr.set_line_width(if is_active { 2.2 } else { 1.15 });
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_join(cairo::LineJoin::Round);

            cr.new_sub_path();
            cr.move_to(start_x, start_y);
            cr.line_to(elbow_x, start_y);
            cr.curve_to(ctrl2_x, start_y, ctrl2_x, end_y, end_x, end_y);
            let _ = cr.stroke();

            // Small endpoint anchor dots
            let dot_r = if is_active { 3.2 } else { 2.0 };
            cr.new_sub_path();
            cr.arc(start_x, start_y, dot_r, 0.0, 2.0 * PI);
            let _ = cr.fill();

            cr.new_sub_path();
            cr.arc(end_x, end_y, dot_r, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
    }
}

fn build_callout_card(btn: RemoteButton, align_right: bool) -> CalloutCard {
    let button = Button::new();
    button.add_css_class("card");
    button.set_cursor_from_name(Some("pointer"));
    button.set_vexpand(true);
    button.set_valign(Align::Center);

    let inner = GtkBox::new(Orientation::Vertical, 2);
    inner.set_margin_top(7);
    inner.set_margin_bottom(7);
    inner.set_margin_start(12);
    inner.set_margin_end(12);

    let align = if align_right {
        Align::End
    } else {
        Align::Start
    };

    let title = Label::new(Some(&btn.display_name()));
    title.set_halign(align);
    title.add_css_class("caption-heading");
    inner.append(&title);

    let summary_label = Label::new(Some("未绑定"));
    summary_label.set_halign(align);
    summary_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    summary_label.add_css_class("caption");
    summary_label.add_css_class("dim-label");
    inner.append(&summary_label);

    button.set_child(Some(&inner));
    CalloutCard {
        button,
        summary_label,
    }
}
