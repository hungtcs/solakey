//! Custom Profile manager dialog (create, duplicate, rename, delete profiles).

use std::collections::BTreeMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Orientation, ScrolledWindow};
use libadwaita as adw;
use libadwaita::prelude::*;
use solakey_core::domain::{AppConfig, Profile};

/// Open an Adwaita dialog to create, duplicate, switch, or delete mapping profiles.
pub fn open_profile_manager<F: Fn(AppConfig, String) + 'static>(
    parent: &impl IsA<gtk4::Widget>,
    current_config: AppConfig,
    on_save: F,
) {
    let dialog = adw::Dialog::builder()
        .title("管理映射方案 (Profiles)")
        .content_width(440)
        .content_height(460)
        .build();

    let header = adw::HeaderBar::new();

    let scroll = ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);

    let outer = GtkBox::new(Orientation::Vertical, 18);
    outer.set_margin_top(16);
    outer.set_margin_bottom(20);
    outer.set_margin_start(16);
    outer.set_margin_end(16);

    let on_save = Rc::new(on_save);

    // === Create new profile group ===
    let create_group = adw::PreferencesGroup::builder()
        .title("新建方案")
        .description("可创建空白方案，或复制当前方案的按键配置再微调")
        .build();

    let name_entry = adw::EntryRow::builder().title("方案名称").build();
    create_group.add(&name_entry);

    let create_btn_row = adw::ActionRow::builder().title("创建方式").build();
    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_valign(Align::Center);
    let blank_btn = Button::with_label("新建空白");
    let dup_btn = Button::with_label("复制当前方案");
    dup_btn.add_css_class("suggested-action");
    btn_box.append(&blank_btn);
    btn_box.append(&dup_btn);
    create_btn_row.add_suffix(&btn_box);
    create_group.add(&create_btn_row);

    {
        let entry = name_entry.clone();
        let cfg_base = current_config.clone();
        let save_cb = on_save.clone();
        let dlg = dialog.clone();
        blank_btn.connect_clicked(move |_| {
            let name = entry.text().trim().to_string();
            if name.is_empty() || cfg_base.profiles.iter().any(|p| p.name == name) {
                return;
            }
            let mut cfg = cfg_base.clone();
            cfg.profiles.push(Profile {
                name: name.clone(),
                bindings: BTreeMap::new(),
            });
            cfg.active_profile = name.clone();
            save_cb(cfg, format!("已新建方案「{name}」"));
            dlg.close();
        });
    }

    {
        let entry = name_entry.clone();
        let cfg_base = current_config.clone();
        let save_cb = on_save.clone();
        let dlg = dialog.clone();
        dup_btn.connect_clicked(move |_| {
            let name = entry.text().trim().to_string();
            if name.is_empty() || cfg_base.profiles.iter().any(|p| p.name == name) {
                return;
            }
            let mut cfg = cfg_base.clone();
            let bindings = cfg
                .current_profile()
                .map(|p| p.bindings.clone())
                .unwrap_or_default();
            cfg.profiles.push(Profile {
                name: name.clone(),
                bindings,
            });
            cfg.active_profile = name.clone();
            save_cb(cfg, format!("已复制创建方案「{name}」"));
            dlg.close();
        });
    }

    outer.append(&create_group);

    // === Existing profiles list ===
    let list_group = adw::PreferencesGroup::builder()
        .title("已有方案")
        .build();

    let can_delete = current_config.profiles.len() > 1;
    for prof in &current_config.profiles {
        let is_active = prof.name == current_config.active_profile;
        let row = adw::ActionRow::builder()
            .title(&prof.name)
            .subtitle(if is_active {
                format!("当前使用中 · 已配置 {} 个按键", prof.bindings.len())
            } else {
                format!("已配置 {} 个按键", prof.bindings.len())
            })
            .build();

        let actions = GtkBox::new(Orientation::Horizontal, 6);
        actions.set_valign(Align::Center);

        if !is_active {
            let use_btn = Button::with_label("切换");
            let cfg_base = current_config.clone();
            let target = prof.name.clone();
            let save_cb = on_save.clone();
            let dlg = dialog.clone();
            use_btn.connect_clicked(move |_| {
                let mut cfg = cfg_base.clone();
                cfg.active_profile = target.clone();
                save_cb(cfg, format!("已切换到方案「{target}」"));
                dlg.close();
            });
            actions.append(&use_btn);
        }

        if can_delete {
            let del_btn = Button::from_icon_name("user-trash-symbolic");
            del_btn.add_css_class("flat");
            del_btn.add_css_class("destructive-action");
            del_btn.set_tooltip_text(Some("删除此方案"));
            let cfg_base = current_config.clone();
            let target = prof.name.clone();
            let save_cb = on_save.clone();
            let dlg = dialog.clone();
            del_btn.connect_clicked(move |_| {
                let mut cfg = cfg_base.clone();
                cfg.profiles.retain(|p| p.name != target);
                if cfg.active_profile == target {
                    if let Some(first) = cfg.profiles.first() {
                        cfg.active_profile = first.name.clone();
                    }
                }
                save_cb(cfg, format!("已删除方案「{target}」"));
                dlg.close();
            });
            actions.append(&del_btn);
        }

        row.add_suffix(&actions);
        list_group.add(&row);
    }

    outer.append(&list_group);

    scroll.set_child(Some(&outer));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    dialog.set_child(Some(&toolbar));

    dialog.present(Some(parent));
}
