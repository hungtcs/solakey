//! Modal Adwaita dialog for editing a single remote button's click & long-press bindings.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation, ScrolledWindow, StringList};
use libadwaita as adw;
use libadwaita::prelude::*;
use solakey_core::domain::{
    Action, AppConfig, ButtonBinding, DictationSubmitMode, KeyCombo, LogicalKey, RemoteButton,
};

use crate::app_picker::open_app_picker;
use crate::key_recorder::open_key_recorder;

pub const ACTION_KIND_LABELS: &[&str] = &[
    "无动作",
    "点击快捷键 (Tap)",
    "按住快捷键 (Hold)",
    "按住开麦 (Voice Hold)",
    "切换开麦 (Voice Toggle)",
    "本地语音输入 (Voice Dictate)",
    "切换方案 (Switch Profile)",
    "启动应用 (Launch App)",
    "运行命令 (Shell)",
];

const SUBMIT_MODE_LABELS: &[&str] = &[
    "仅上屏（手动按 OK 发送）",
    "自动发送（上屏后自动按快捷键）",
    "句尾口令触发发送（如说「发送」）",
];

fn submit_mode_to_index(mode: &DictationSubmitMode) -> u32 {
    match mode {
        DictationSubmitMode::Manual => 0,
        DictationSubmitMode::Always { .. } => 1,
        DictationSubmitMode::Keyword { .. } => 2,
    }
}

pub fn action_to_kind_index(action: &Action) -> u32 {
    match action {
        Action::None => 0,
        Action::TapKey { .. } => 1,
        Action::HoldKey { .. } => 2,
        Action::VoiceHold { .. } => 3,
        Action::VoiceToggle => 4,
        Action::VoiceDictate { .. } => 5,
        Action::SwitchProfile => 6,
        Action::LaunchApp { .. } => 7,
        Action::RunCommand { .. } => 8,
    }
}

pub fn default_action_for_kind(idx: u32) -> Action {
    match idx {
        1 => Action::TapKey {
            combo: KeyCombo::single(LogicalKey::Enter),
        },
        2 => Action::HoldKey {
            combo: KeyCombo::single(LogicalKey::RightAlt),
        },
        3 => Action::VoiceHold { also_hold: None },
        4 => Action::VoiceToggle,
        5 => Action::VoiceDictate {
            submit: DictationSubmitMode::Manual,
        },
        6 => Action::SwitchProfile,
        7 => Action::LaunchApp {
            app_id: String::new(),
            display_name: String::new(),
        },
        8 => Action::RunCommand {
            program: "notify-send".into(),
            args: vec!["SolaKey".into(), "Triggered".into()],
        },
        _ => Action::None,
    }
}

pub fn format_action_summary(action: &Action) -> String {
    match action {
        Action::None => "无动作".into(),
        Action::TapKey { combo } => format!("{combo}"),
        Action::HoldKey { combo } => format!("按住 {combo}"),
        Action::VoiceHold { also_hold: None } => "按住开麦".into(),
        Action::VoiceHold {
            also_hold: Some(combo),
        } => format!("开麦 + {combo}"),
        Action::VoiceToggle => "切换开麦".into(),
        Action::VoiceDictate { submit } => match submit {
            DictationSubmitMode::Manual => "本地语音输入".into(),
            DictationSubmitMode::Always { combo } => format!("语音输入 · 自动 {combo}"),
            DictationSubmitMode::Keyword { combo, .. } => format!("语音输入 · 口令 {combo}"),
        },
        Action::SwitchProfile => "切换方案".into(),
        Action::LaunchApp {
            app_id,
            display_name,
        } => {
            if !display_name.is_empty() {
                format!("启动 {display_name}")
            } else if !app_id.is_empty() {
                format!("启动 {app_id}")
            } else {
                "启动应用（未选择）".into()
            }
        }
        Action::RunCommand { program, .. } => format!("命令: {program}"),
    }
}

pub fn format_binding_summary(binding: Option<&ButtonBinding>) -> String {
    let Some(b) = binding else {
        return "未绑定".into();
    };
    let click = format_action_summary(&b.click);
    match &b.long_press {
        Some(lp) => format!("{click} · 长按 {}", format_action_summary(lp)),
        None => click,
    }
}

struct EditorState {
    config: AppConfig,
    updating: bool,
}

/// Present a clean Adwaita dialog to edit click & long-press bindings for `button`.
pub fn open_button_editor<F: Fn(AppConfig, String) + 'static>(
    parent: &impl IsA<gtk4::Widget>,
    button: RemoteButton,
    initial_config: AppConfig,
    on_save: F,
) {
    let dialog = adw::Dialog::builder()
        .title(format!("配置按键 · {}", button.display_name()))
        .content_width(460)
        .content_height(if button == RemoteButton::Voice {
            340
        } else {
            520
        })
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

    // === Click action group ===
    let click_desc = if button == RemoteButton::Voice {
        "ATVV 语音键：默认按住开麦，也可重绑为快捷键、启动应用或切换开麦"
    } else {
        "短按遥控器按键时执行的动作"
    };
    let click_group = adw::PreferencesGroup::builder()
        .title("单击 / 按住动作")
        .description(click_desc)
        .build();

    let click_kind_row = adw::ComboRow::builder()
        .title("动作类型")
        .model(&StringList::new(ACTION_KIND_LABELS))
        .build();
    click_group.add(&click_kind_row);

    let click_key_row = adw::ActionRow::builder()
        .title("目标快捷键")
        .subtitle("点击右侧按钮后直接按下键盘组合键")
        .build();
    let click_key_box = GtkBox::new(Orientation::Horizontal, 8);
    click_key_box.set_valign(Align::Center);
    let click_key_label = Label::new(Some("未设置"));
    click_key_label.add_css_class("dim-label");
    let click_record_btn = Button::with_label("录制快捷键");
    click_key_box.append(&click_key_label);
    click_key_box.append(&click_record_btn);
    click_key_row.add_suffix(&click_key_box);
    click_group.add(&click_key_row);

    let click_app_row = adw::ActionRow::builder()
        .title("目标应用")
        .subtitle("从已安装的桌面应用中选择")
        .build();
    let click_app_box = GtkBox::new(Orientation::Horizontal, 8);
    click_app_box.set_valign(Align::Center);
    let click_app_label = Label::new(Some("未选择"));
    click_app_label.add_css_class("dim-label");
    let click_app_btn = Button::with_label("选择应用");
    click_app_box.append(&click_app_label);
    click_app_box.append(&click_app_btn);
    click_app_row.add_suffix(&click_app_box);
    click_group.add(&click_app_row);

    let click_cmd_row = adw::EntryRow::builder()
        .title("Shell 命令（例如：notify-send Hello）")
        .show_apply_button(true)
        .build();
    click_group.add(&click_cmd_row);

    // VoiceDictate auto-submit controls
    let dictate_submit_row = adw::ComboRow::builder()
        .title("上屏后发送方式")
        .model(&StringList::new(SUBMIT_MODE_LABELS))
        .build();
    click_group.add(&dictate_submit_row);

    let dictate_kw_row = adw::EntryRow::builder()
        .title("触发口令（逗号分隔，例如：发送, 回车）")
        .show_apply_button(true)
        .build();
    click_group.add(&dictate_kw_row);

    outer.append(&click_group);

    // === Long press action group ===
    let lp_group = adw::PreferencesGroup::builder()
        .title("长按动作")
        .description("按住超过阈值时触发（与按住类动作互斥）")
        .build();
    lp_group.set_visible(button != RemoteButton::Voice);

    let lp_enable_row = adw::SwitchRow::builder().title("启用长按动作").build();
    lp_group.add(&lp_enable_row);

    let lp_kind_row = adw::ComboRow::builder()
        .title("长按动作类型")
        .model(&StringList::new(ACTION_KIND_LABELS))
        .build();
    lp_group.add(&lp_kind_row);

    let lp_key_row = adw::ActionRow::builder().title("长按目标快捷键").build();
    let lp_key_box = GtkBox::new(Orientation::Horizontal, 8);
    lp_key_box.set_valign(Align::Center);
    let lp_key_label = Label::new(Some("未设置"));
    lp_key_label.add_css_class("dim-label");
    let lp_record_btn = Button::with_label("录制快捷键");
    lp_key_box.append(&lp_key_label);
    lp_key_box.append(&lp_record_btn);
    lp_key_row.add_suffix(&lp_key_box);
    lp_group.add(&lp_key_row);

    let lp_app_row = adw::ActionRow::builder().title("长按启动应用").build();
    let lp_app_box = GtkBox::new(Orientation::Horizontal, 8);
    lp_app_box.set_valign(Align::Center);
    let lp_app_label = Label::new(Some("未选择"));
    lp_app_label.add_css_class("dim-label");
    let lp_app_btn = Button::with_label("选择应用");
    lp_app_box.append(&lp_app_label);
    lp_app_box.append(&lp_app_btn);
    lp_app_row.add_suffix(&lp_app_box);
    lp_group.add(&lp_app_row);

    let lp_cmd_row = adw::EntryRow::builder()
        .title("长按 Shell 命令")
        .show_apply_button(true)
        .build();
    lp_group.add(&lp_cmd_row);

    outer.append(&lp_group);

    scroll.set_child(Some(&outer));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroll));
    dialog.set_child(Some(&toolbar));

    let state = Rc::new(RefCell::new(EditorState {
        config: initial_config,
        updating: false,
    }));
    let on_save = Rc::new(on_save);

    let sync_ui: Rc<dyn Fn()> = {
        let state = state.clone();
        let click_kind_row = click_kind_row.clone();
        let click_key_row = click_key_row.clone();
        let click_key_label = click_key_label.clone();
        let click_app_row = click_app_row.clone();
        let click_app_label = click_app_label.clone();
        let click_cmd_row = click_cmd_row.clone();
        let dictate_submit_row = dictate_submit_row.clone();
        let dictate_kw_row = dictate_kw_row.clone();
        let lp_enable_row = lp_enable_row.clone();
        let lp_kind_row = lp_kind_row.clone();
        let lp_key_row = lp_key_row.clone();
        let lp_key_label = lp_key_label.clone();
        let lp_app_row = lp_app_row.clone();
        let lp_app_label = lp_app_label.clone();
        let lp_cmd_row = lp_cmd_row.clone();

        Rc::new(move || {
            state.borrow_mut().updating = true;
            let binding = state
                .borrow()
                .config
                .current_profile()
                .and_then(|p| p.get_binding(button))
                .cloned()
                .unwrap_or_else(|| ButtonBinding::click_only(Action::None));

            click_kind_row.set_selected(action_to_kind_index(&binding.click));
            dictate_submit_row.set_visible(false);
            dictate_kw_row.set_visible(false);
            match &binding.click {
                Action::TapKey { combo } | Action::HoldKey { combo } => {
                    click_key_row.set_visible(true);
                    click_key_row.set_title("目标快捷键");
                    click_key_label.set_text(&combo.to_string());
                    click_app_row.set_visible(false);
                    click_cmd_row.set_visible(false);
                }
                Action::VoiceHold { also_hold } => {
                    click_key_row.set_visible(true);
                    click_key_row.set_title("伴随快捷键（可选）");
                    click_key_label.set_text(
                        &also_hold
                            .as_ref()
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "无".into()),
                    );
                    click_app_row.set_visible(false);
                    click_cmd_row.set_visible(false);
                }
                Action::VoiceDictate { submit } => {
                    click_app_row.set_visible(false);
                    click_cmd_row.set_visible(false);
                    dictate_submit_row.set_visible(true);
                    dictate_submit_row.set_selected(submit_mode_to_index(submit));
                    match submit {
                        DictationSubmitMode::Manual => {
                            click_key_row.set_visible(false);
                            dictate_kw_row.set_visible(false);
                        }
                        DictationSubmitMode::Always { combo } => {
                            click_key_row.set_visible(true);
                            click_key_row.set_title("自动发送按键");
                            click_key_label.set_text(&combo.to_string());
                            dictate_kw_row.set_visible(false);
                        }
                        DictationSubmitMode::Keyword { keywords, combo } => {
                            click_key_row.set_visible(true);
                            click_key_row.set_title("口令触发发送按键");
                            click_key_label.set_text(&combo.to_string());
                            dictate_kw_row.set_visible(true);
                            dictate_kw_row.set_text(&keywords.join(", "));
                        }
                    }
                }
                Action::LaunchApp {
                    app_id,
                    display_name,
                } => {
                    click_key_row.set_visible(false);
                    click_app_row.set_visible(true);
                    let lbl = if !display_name.is_empty() {
                        display_name.as_str()
                    } else if !app_id.is_empty() {
                        app_id.as_str()
                    } else {
                        "未选择"
                    };
                    click_app_label.set_text(lbl);
                    click_cmd_row.set_visible(false);
                }
                Action::RunCommand { program, args } => {
                    click_key_row.set_visible(false);
                    click_app_row.set_visible(false);
                    click_cmd_row.set_visible(true);
                    let full = if args.is_empty() {
                        program.clone()
                    } else {
                        format!("{program} {}", args.join(" "))
                    };
                    click_cmd_row.set_text(&full);
                }
                _ => {
                    click_key_row.set_visible(false);
                    click_app_row.set_visible(false);
                    click_cmd_row.set_visible(false);
                }
            }

            let lp_enabled = binding.long_press.is_some();
            lp_enable_row.set_active(lp_enabled);
            lp_kind_row.set_visible(lp_enabled);
            if let Some(lp) = &binding.long_press {
                lp_kind_row.set_selected(action_to_kind_index(lp));
                match lp {
                    Action::TapKey { combo } | Action::HoldKey { combo } => {
                        lp_key_row.set_visible(true);
                        lp_key_label.set_text(&combo.to_string());
                        lp_app_row.set_visible(false);
                        lp_cmd_row.set_visible(false);
                    }
                    Action::LaunchApp {
                        app_id,
                        display_name,
                    } => {
                        lp_key_row.set_visible(false);
                        lp_app_row.set_visible(true);
                        let lbl = if !display_name.is_empty() {
                            display_name.as_str()
                        } else if !app_id.is_empty() {
                            app_id.as_str()
                        } else {
                            "未选择"
                        };
                        lp_app_label.set_text(lbl);
                        lp_cmd_row.set_visible(false);
                    }
                    Action::RunCommand { program, args } => {
                        lp_key_row.set_visible(false);
                        lp_app_row.set_visible(false);
                        lp_cmd_row.set_visible(true);
                        let full = if args.is_empty() {
                            program.clone()
                        } else {
                            format!("{program} {}", args.join(" "))
                        };
                        lp_cmd_row.set_text(&full);
                    }
                    _ => {
                        lp_key_row.set_visible(false);
                        lp_app_row.set_visible(false);
                        lp_cmd_row.set_visible(false);
                    }
                }
            } else {
                lp_key_row.set_visible(false);
                lp_app_row.set_visible(false);
                lp_cmd_row.set_visible(false);
            }

            state.borrow_mut().updating = false;
        })
    };

    let apply_mutation = {
        let state = state.clone();
        let on_save = on_save.clone();
        let sync_ui = sync_ui.clone();
        Rc::new(move |mutator: Box<dyn FnOnce(&mut ButtonBinding)>| {
            let new_cfg = {
                let mut st = state.borrow_mut();
                let active = st.config.active_profile.clone();
                if let Some(prof) = st.config.profiles.iter_mut().find(|p| p.name == active) {
                    let mut b = prof
                        .get_binding(button)
                        .cloned()
                        .unwrap_or_else(|| ButtonBinding::click_only(Action::None));
                    mutator(&mut b);
                    prof.set_binding(button, b);
                }
                st.config.clone()
            };
            sync_ui();
            on_save(new_cfg, format!("已保存 {} 映射", button.display_name()));
        })
    };

    // Wire Click controls
    {
        let state = state.clone();
        let apply = apply_mutation.clone();
        click_kind_row.connect_selected_notify(move |r| {
            if state.borrow().updating {
                return;
            }
            let act = default_action_for_kind(r.selected());
            apply(Box::new(move |b| b.click = act));
        });
    }
    {
        let apply = apply_mutation.clone();
        click_record_btn.connect_clicked(move |btn_w| {
            let apply_cb = apply.clone();
            open_key_recorder(btn_w, "录制快捷键", move |combo| {
                apply_cb(Box::new(move |b| match &mut b.click {
                    Action::HoldKey { combo: c } => *c = combo,
                    Action::VoiceHold { also_hold } => *also_hold = Some(combo),
                    Action::VoiceDictate { submit } => match submit {
                        DictationSubmitMode::Always { combo: c } => *c = combo,
                        DictationSubmitMode::Keyword { combo: c, .. } => *c = combo,
                        DictationSubmitMode::Manual => {}
                    },
                    _ => b.click = Action::TapKey { combo },
                }));
            });
        });
    }
    {
        let state = state.clone();
        let apply = apply_mutation.clone();
        dictate_submit_row.connect_selected_notify(move |r| {
            if state.borrow().updating {
                return;
            }
            let mode = match r.selected() {
                1 => DictationSubmitMode::Always {
                    combo: KeyCombo::single(LogicalKey::Enter),
                },
                2 => DictationSubmitMode::Keyword {
                    keywords: vec!["发送".into(), "回车".into()],
                    combo: KeyCombo::single(LogicalKey::Enter),
                },
                _ => DictationSubmitMode::Manual,
            };
            apply(Box::new(move |b| {
                b.click = Action::VoiceDictate { submit: mode };
            }));
        });
    }
    {
        let apply = apply_mutation.clone();
        dictate_kw_row.connect_apply(move |r| {
            let kws: Vec<String> = r
                .text()
                .split(|c| c == ',' || c == '，')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            apply(Box::new(move |b| {
                if let Action::VoiceDictate {
                    submit: DictationSubmitMode::Keyword { keywords, .. },
                } = &mut b.click
                {
                    *keywords = if kws.is_empty() {
                        vec!["发送".into(), "回车".into()]
                    } else {
                        kws
                    };
                }
            }));
        });
    }
    {
        let apply = apply_mutation.clone();
        click_app_btn.connect_clicked(move |btn_w| {
            let apply_cb = apply.clone();
            open_app_picker(btn_w, move |app_id, display_name| {
                apply_cb(Box::new(move |b| {
                    b.click = Action::LaunchApp {
                        app_id,
                        display_name,
                    };
                }));
            });
        });
    }
    {
        let apply = apply_mutation.clone();
        click_cmd_row.connect_apply(move |r| {
            let text = r.text().to_string();
            let mut parts = text.split_whitespace();
            if let Some(prog) = parts.next() {
                let program = prog.to_string();
                let args: Vec<String> = parts.map(ToString::to_string).collect();
                apply(Box::new(move |b| {
                    b.click = Action::RunCommand { program, args };
                }));
            }
        });
    }

    // Wire Long Press controls
    {
        let state = state.clone();
        let apply = apply_mutation.clone();
        lp_enable_row.connect_active_notify(move |r| {
            if state.borrow().updating {
                return;
            }
            let active = r.is_active();
            apply(Box::new(move |b| {
                if active {
                    if b.long_press.is_none() {
                        b.long_press = Some(Action::TapKey {
                            combo: KeyCombo::new(vec![LogicalKey::LeftCtrl, LogicalKey::C]),
                        });
                    }
                } else {
                    b.long_press = None;
                }
            }));
        });
    }
    {
        let state = state.clone();
        let apply = apply_mutation.clone();
        lp_kind_row.connect_selected_notify(move |r| {
            if state.borrow().updating {
                return;
            }
            let act = default_action_for_kind(r.selected());
            apply(Box::new(move |b| b.long_press = Some(act)));
        });
    }
    {
        let apply = apply_mutation.clone();
        lp_record_btn.connect_clicked(move |btn_w| {
            let apply_cb = apply.clone();
            open_key_recorder(btn_w, "录制长按快捷键", move |combo| {
                apply_cb(Box::new(move |b| {
                    b.long_press = Some(Action::TapKey { combo });
                }));
            });
        });
    }
    {
        let apply = apply_mutation.clone();
        lp_app_btn.connect_clicked(move |btn_w| {
            let apply_cb = apply.clone();
            open_app_picker(btn_w, move |app_id, display_name| {
                apply_cb(Box::new(move |b| {
                    b.long_press = Some(Action::LaunchApp {
                        app_id,
                        display_name,
                    });
                }));
            });
        });
    }
    {
        let apply = apply_mutation.clone();
        lp_cmd_row.connect_apply(move |r| {
            let text = r.text().to_string();
            let mut parts = text.split_whitespace();
            if let Some(prog) = parts.next() {
                let program = prog.to_string();
                let args: Vec<String> = parts.map(ToString::to_string).collect();
                apply(Box::new(move |b| {
                    b.long_press = Some(Action::RunCommand { program, args });
                }));
            }
        });
    }

    sync_ui();
    dialog.present(Some(parent));
}
