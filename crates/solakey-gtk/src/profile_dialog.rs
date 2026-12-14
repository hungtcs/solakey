//! Custom Profile manager dialog with live in-place refresh:
//! create, duplicate, rename, switch, and delete profiles smoothly.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Entry, Label, Orientation, ScrolledWindow};
use libadwaita as adw;
use libadwaita::prelude::*;
use solakey_core::domain::{AppConfig, Profile};

/// Open an Adwaita dialog to manage mapping profiles with in-place live updates.
pub fn open_profile_manager<F: Fn(AppConfig, String) + 'static>(
    parent: &impl IsA<gtk4::Widget>,
    initial_config: AppConfig,
    on_save: F,
) {
    let dialog = adw::Dialog::builder()
        .title("管理映射方案 (Profiles)")
        .content_width(480)
        .content_height(520)
        .build();

    let header = adw::HeaderBar::new();

    let scroll = ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);

    let outer = GtkBox::new(Orientation::Vertical, 18);
    outer.set_margin_top(16);
    outer.set_margin_bottom(22);
    outer.set_margin_start(18);
    outer.set_margin_end(18);

    let cfg_state = Rc::new(RefCell::new(initial_config));
    let on_save = Rc::new(on_save);

    // === Create new profile group ===
    let create_group = adw::PreferencesGroup::builder()
        .title("新建方案")
        .description("输入新方案名称，可创建空白方案或复制当前方案")
        .build();

    let name_entry = adw::EntryRow::builder().title("新方案名称").build();
    create_group.add(&name_entry);

    let create_btn_row = adw::ActionRow::builder().title("创建操作").build();
    let btn_box = GtkBox::new(Orientation::Horizontal, 8);
    btn_box.set_valign(Align::Center);
    let blank_btn = Button::with_label("新建空白");
    let dup_btn = Button::with_label("复制当前");
    dup_btn.add_css_class("suggested-action");
    btn_box.append(&blank_btn);
    btn_box.append(&dup_btn);
    create_btn_row.add_suffix(&btn_box);
    create_group.add(&create_btn_row);

    let error_label = Label::new(None);
    error_label.set_halign(Align::Start);
    error_label.add_css_class("error");
    error_label.add_css_class("caption");
    error_label.set_visible(false);

    outer.append(&create_group);
    outer.append(&error_label);

    // === Dynamic container for existing profiles list ===
    let list_container = GtkBox::new(Orientation::Vertical, 0);
    outer.append(&list_container);

    // === Restore built-in default profiles ===
    let reset_group = adw::PreferencesGroup::new();
    let reset_row = adw::ActionRow::builder()
        .title("恢复内置默认方案")
        .subtitle("重新导入内置的 Vibe Coding / Media 方案（会覆盖同名方案，其他自定义方案不受影响）")
        .build();
    let reset_btn = Button::with_label("恢复默认");
    reset_btn.set_valign(Align::Center);
    reset_btn.add_css_class("destructive-action");
    reset_row.add_suffix(&reset_btn);
    reset_group.add(&reset_row);
    outer.append(&reset_group);

    scroll.set_child(Some(&outer));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    dialog.set_child(Some(&toolbar));

    // In-place rebuild function for the profiles list
    let rebuild_list: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let cfg_state = cfg_state.clone();
        let on_save = on_save.clone();
        let list_container = list_container.clone();
        let error_label = error_label.clone();
        let dialog_ref = dialog.clone();
        let rebuild_holder = rebuild_list.clone();

        let func: Rc<dyn Fn()> = Rc::new(move || {
            while let Some(child) = list_container.first_child() {
                list_container.remove(&child);
            }

            let cfg = cfg_state.borrow().clone();
            let list_group = adw::PreferencesGroup::builder()
                .title(format!("已有方案（{}）", cfg.profiles.len()))
                .build();

            let can_delete = cfg.profiles.len() > 1;
            for prof in &cfg.profiles {
                let is_active = prof.name == cfg.active_profile;
                let row = adw::ActionRow::builder()
                    .title(&prof.name)
                    .subtitle(if is_active {
                        format!("当前使用中 · 已配置 {} 个按键", prof.bindings.len())
                    } else {
                        format!("已配置 {} 个按键", prof.bindings.len())
                    })
                    .build();

                let actions = GtkBox::new(Orientation::Horizontal, 4);
                actions.set_valign(Align::Center);

                // 1. Switch / Active indicator
                if is_active {
                    let badge = Label::new(Some("当前"));
                    badge.add_css_class("success");
                    badge.add_css_class("caption-heading");
                    badge.set_margin_end(6);
                    actions.append(&badge);
                } else {
                    let use_btn = Button::with_label("切换");
                    let cfg_st = cfg_state.clone();
                    let save_cb = on_save.clone();
                    let target = prof.name.clone();
                    let rebuild = rebuild_holder.clone();
                    let err_lbl = error_label.clone();
                    use_btn.connect_clicked(move |_| {
                        err_lbl.set_visible(false);
                        let updated = {
                            let mut c = cfg_st.borrow_mut();
                            c.active_profile = target.clone();
                            c.clone()
                        };
                        save_cb(updated, format!("已切换到方案「{target}」"));
                        if let Some(f) = rebuild.borrow().as_ref() {
                            f();
                        }
                    });
                    actions.append(&use_btn);
                }

                // 2. Rename button
                let rename_btn = Button::from_icon_name("document-edit-symbolic");
                rename_btn.add_css_class("flat");
                rename_btn.set_tooltip_text(Some("重命名方案"));
                {
                    let cfg_st = cfg_state.clone();
                    let save_cb = on_save.clone();
                    let old_name = prof.name.clone();
                    let dlg_parent = dialog_ref.clone();
                    let rebuild = rebuild_holder.clone();
                    let err_lbl = error_label.clone();
                    rename_btn.connect_clicked(move |_| {
                        err_lbl.set_visible(false);
                        open_rename_dialog(
                            &dlg_parent,
                            &old_name,
                            cfg_st.clone(),
                            save_cb.clone(),
                            rebuild.clone(),
                        );
                    });
                }
                actions.append(&rename_btn);

                // 3. Duplicate button
                let copy_btn = Button::from_icon_name("edit-copy-symbolic");
                copy_btn.add_css_class("flat");
                copy_btn.set_tooltip_text(Some("复制此方案"));
                {
                    let cfg_st = cfg_state.clone();
                    let save_cb = on_save.clone();
                    let src_name = prof.name.clone();
                    let rebuild = rebuild_holder.clone();
                    let err_lbl = error_label.clone();
                    copy_btn.connect_clicked(move |_| {
                        err_lbl.set_visible(false);
                        let (updated, new_name) = {
                            let mut c = cfg_st.borrow_mut();
                            let bindings = c
                                .profiles
                                .iter()
                                .find(|p| p.name == src_name)
                                .map(|p| p.bindings.clone())
                                .unwrap_or_default();
                            let mut candidate = format!("{src_name} 副本");
                            let mut n = 2;
                            while c.profiles.iter().any(|p| p.name == candidate) {
                                candidate = format!("{src_name} 副本 {n}");
                                n += 1;
                            }
                            c.profiles.push(Profile {
                                name: candidate.clone(),
                                bindings,
                            });
                            c.active_profile = candidate.clone();
                            (c.clone(), candidate)
                        };
                        save_cb(updated, format!("已复制创建方案「{new_name}」"));
                        if let Some(f) = rebuild.borrow().as_ref() {
                            f();
                        }
                    });
                }
                actions.append(&copy_btn);

                // 4. Delete button
                let del_btn = Button::from_icon_name("user-trash-symbolic");
                del_btn.add_css_class("flat");
                del_btn.add_css_class("destructive-action");
                del_btn.set_tooltip_text(Some("删除此方案"));
                del_btn.set_sensitive(can_delete);
                if can_delete {
                    let cfg_st = cfg_state.clone();
                    let save_cb = on_save.clone();
                    let target = prof.name.clone();
                    let rebuild = rebuild_holder.clone();
                    let err_lbl = error_label.clone();
                    del_btn.connect_clicked(move |_| {
                        err_lbl.set_visible(false);
                        let updated = {
                            let mut c = cfg_st.borrow_mut();
                            c.profiles.retain(|p| p.name != target);
                            if c.active_profile == target {
                                if let Some(first) = c.profiles.first() {
                                    c.active_profile = first.name.clone();
                                }
                            }
                            c.clone()
                        };
                        save_cb(updated, format!("已删除方案「{target}」"));
                        if let Some(f) = rebuild.borrow().as_ref() {
                            f();
                        }
                    });
                }
                actions.append(&del_btn);

                row.add_suffix(&actions);
                list_group.add(&row);
            }

            list_container.append(&list_group);
        });

        *rebuild_list.borrow_mut() = Some(func);
    }

    // Wire Create Blank & Duplicate Current buttons
    let handle_create = {
        let entry = name_entry.clone();
        let cfg_st = cfg_state.clone();
        let save_cb = on_save.clone();
        let rebuild = rebuild_list.clone();
        let err_lbl = error_label.clone();
        Rc::new(move |duplicate_current: bool| {
            let name = entry.text().trim().to_string();
            if name.is_empty() {
                err_lbl.set_text("请输入方案名称");
                err_lbl.set_visible(true);
                return;
            }
            if cfg_st.borrow().profiles.iter().any(|p| p.name == name) {
                err_lbl.set_text(&format!("已存在名为「{name}」的方案"));
                err_lbl.set_visible(true);
                return;
            }
            err_lbl.set_visible(false);
            let updated = {
                let mut c = cfg_st.borrow_mut();
                let bindings = if duplicate_current {
                    c.current_profile()
                        .map(|p| p.bindings.clone())
                        .unwrap_or_default()
                } else {
                    BTreeMap::new()
                };
                c.profiles.push(Profile {
                    name: name.clone(),
                    bindings,
                });
                c.active_profile = name.clone();
                c.clone()
            };
            entry.set_text("");
            save_cb(
                updated,
                if duplicate_current {
                    format!("已复制创建方案「{name}」")
                } else {
                    format!("已新建方案「{name}」")
                },
            );
            if let Some(f) = rebuild.borrow().as_ref() {
                f();
            }
        })
    };

    {
        let hc = handle_create.clone();
        blank_btn.connect_clicked(move |_| hc(false));
    }
    {
        let hc = handle_create.clone();
        dup_btn.connect_clicked(move |_| hc(true));
    }

    // Wire Restore Defaults with confirmation AlertDialog
    {
        let dlg_ref = dialog.clone();
        let cfg_st = cfg_state.clone();
        let save_cb = on_save.clone();
        let rebuild = rebuild_list.clone();
        let err_lbl = error_label.clone();
        reset_btn.connect_clicked(move |_| {
            let alert = adw::AlertDialog::builder()
                .heading("恢复内置默认方案？")
                .body("将恢复内置的「Vibe Coding」与「Media」方案（同名方案会被重置，其他自定义方案保持不变）。")
                .build();
            alert.add_responses(&[("cancel", "取消"), ("restore", "确认恢复")]);
            alert.set_response_appearance("restore", adw::ResponseAppearance::Destructive);
            alert.set_default_response(Some("cancel"));
            alert.set_close_response("cancel");

            let cfg_st = cfg_st.clone();
            let save_cb = save_cb.clone();
            let rebuild = rebuild.clone();
            let err_lbl = err_lbl.clone();
            alert.connect_response(None, move |_, resp| {
                if resp != "restore" {
                    return;
                }
                err_lbl.set_visible(false);
                let defaults = AppConfig::default().profiles;
                let updated = {
                    let mut c = cfg_st.borrow_mut();
                    for def_prof in defaults {
                        if let Some(existing) =
                            c.profiles.iter_mut().find(|p| p.name == def_prof.name)
                        {
                            existing.bindings = def_prof.bindings;
                        } else {
                            c.profiles.push(def_prof);
                        }
                    }
                    c.clone()
                };
                save_cb(updated, "已恢复内置默认方案".into());
                if let Some(f) = rebuild.borrow().as_ref() {
                    f();
                }
            });
            alert.present(Some(&dlg_ref));
        });
    }

    if let Some(f) = rebuild_list.borrow().as_ref() {
        f();
    }
    dialog.present(Some(parent));
}

fn open_rename_dialog(
    parent: &impl IsA<gtk4::Widget>,
    old_name: &str,
    cfg_state: Rc<RefCell<AppConfig>>,
    on_save: Rc<dyn Fn(AppConfig, String)>,
    rebuild_list: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
) {
    let dlg = adw::Dialog::builder()
        .title(format!("重命名「{old_name}」"))
        .content_width(360)
        .build();

    let box_v = GtkBox::new(Orientation::Vertical, 12);
    box_v.set_margin_top(18);
    box_v.set_margin_bottom(18);
    box_v.set_margin_start(18);
    box_v.set_margin_end(18);

    let entry = Entry::new();
    entry.set_text(old_name);
    entry.set_activates_default(true);
    box_v.append(&entry);

    let err_lbl = Label::new(None);
    err_lbl.set_halign(Align::Start);
    err_lbl.add_css_class("error");
    err_lbl.add_css_class("caption");
    err_lbl.set_visible(false);
    box_v.append(&err_lbl);

    let btns = GtkBox::new(Orientation::Horizontal, 8);
    btns.set_halign(Align::End);
    let cancel = Button::with_label("取消");
    let confirm = Button::with_label("保存名称");
    confirm.add_css_class("suggested-action");
    btns.append(&cancel);
    btns.append(&confirm);
    box_v.append(&btns);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&box_v));
    dlg.set_child(Some(&toolbar));

    {
        let d = dlg.clone();
        cancel.connect_clicked(move |_| {
            d.close();
        });
    }

    let do_rename = {
        let old = old_name.to_string();
        let entry = entry.clone();
        let err_lbl = err_lbl.clone();
        let dlg = dlg.clone();
        Rc::new(move || {
            let new_name = entry.text().trim().to_string();
            if new_name.is_empty() {
                err_lbl.set_text("方案名称不能为空");
                err_lbl.set_visible(true);
                return;
            }
            if new_name == old {
                dlg.close();
                return;
            }
            if cfg_state.borrow().profiles.iter().any(|p| p.name == new_name) {
                err_lbl.set_text(&format!("已存在名为「{new_name}」的方案"));
                err_lbl.set_visible(true);
                return;
            }
            let updated = {
                let mut c = cfg_state.borrow_mut();
                if let Some(p) = c.profiles.iter_mut().find(|p| p.name == old) {
                    p.name = new_name.clone();
                }
                if c.active_profile == old {
                    c.active_profile = new_name.clone();
                }
                c.clone()
            };
            on_save(updated, format!("已重命名为「{new_name}」"));
            if let Some(f) = rebuild_list.borrow().as_ref() {
                f();
            }
            dlg.close();
        })
    };

    {
        let f = do_rename.clone();
        confirm.connect_clicked(move |_| f());
    }
    {
        let f = do_rename.clone();
        entry.connect_activate(move |_| f());
    }

    dlg.present(Some(parent));
    entry.grab_focus();
    entry.select_region(0, -1);
}
