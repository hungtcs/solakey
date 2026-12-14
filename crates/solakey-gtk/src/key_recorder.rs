//! GTK4 shortcut recorder dialog converting GDK key events into `KeyCombo`.

use std::rc::Rc;

use gtk4::gdk;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, EventControllerKey, Label, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;
use solakey_core::domain::{KeyCombo, LogicalKey};

/// Open a modal Adwaita dialog that listens for the next keyboard shortcut
/// and invokes `on_recorded` with the resulting `KeyCombo`.
pub fn open_key_recorder<F: Fn(KeyCombo) + 'static>(
    parent: &impl IsA<gtk4::Widget>,
    title: &str,
    on_recorded: F,
) {
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(360)
        .build();

    let content = GtkBox::new(Orientation::Vertical, 16);
    content.set_margin_top(24);
    content.set_margin_bottom(24);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_halign(Align::Fill);

    let hint = Label::new(Some("请直接按下目标快捷键组合"));
    hint.add_css_class("title-3");
    content.append(&hint);

    let sub = Label::new(Some("支持单键或 Ctrl / Shift / Alt / Super 组合键；按 Esc 取消"));
    sub.add_css_class("dim-label");
    sub.set_wrap(true);
    sub.set_justify(gtk4::Justification::Center);
    content.append(&sub);

    let preview = Label::new(Some("等待按键…"));
    preview.add_css_class("title-2");
    preview.add_css_class("accent");
    preview.set_margin_top(8);
    preview.set_margin_bottom(8);
    content.append(&preview);

    let cancel_btn = Button::with_label("取消");
    cancel_btn.set_halign(Align::Center);
    cancel_btn.set_focusable(false);
    {
        let dlg = dialog.clone();
        cancel_btn.connect_clicked(move |_| {
            dlg.close();
        });
    }
    content.append(&cancel_btn);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    dialog.set_child(Some(&toolbar));

    let on_recorded = Rc::new(on_recorded);
    let key_ctrl = EventControllerKey::new();
    key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
    {
        let dlg = dialog.clone();
        let on_rec = on_recorded.clone();
        key_ctrl.connect_key_pressed(move |_, keyval, _keycode, modifiers| {
            // Pure Esc without modifiers cancels the dialog
            let active_mods = modifiers
                & (gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::SHIFT_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SUPER_MASK);
            if keyval == gdk::Key::Escape && active_mods.is_empty() {
                dlg.close();
                return gtk4::glib::Propagation::Stop;
            }

            let Some(main_key) = gdk_key_to_logical(keyval) else {
                return gtk4::glib::Propagation::Stop;
            };

            // Wait for a non-modifier key if only a modifier was pressed
            if main_key.is_modifier() {
                preview.set_text(&format!("{} + …", main_key.label()));
                return gtk4::glib::Propagation::Stop;
            }

            let mut keys = Vec::new();
            if active_mods.contains(gdk::ModifierType::CONTROL_MASK) {
                keys.push(LogicalKey::LeftCtrl);
            }
            if active_mods.contains(gdk::ModifierType::SHIFT_MASK) {
                keys.push(LogicalKey::LeftShift);
            }
            if active_mods.contains(gdk::ModifierType::ALT_MASK) {
                keys.push(LogicalKey::LeftAlt);
            }
            if active_mods.contains(gdk::ModifierType::SUPER_MASK) {
                keys.push(LogicalKey::LeftMeta);
            }
            keys.push(main_key);

            let combo = KeyCombo::new(keys);
            on_rec(combo);
            dlg.close();
            gtk4::glib::Propagation::Stop
        });
    }
    dialog.add_controller(key_ctrl);
    dialog.present(Some(parent));
}

pub fn gdk_key_to_logical(key: gdk::Key) -> Option<LogicalKey> {
    let lk = match key {
        gdk::Key::Control_L => LogicalKey::LeftCtrl,
        gdk::Key::Control_R => LogicalKey::RightCtrl,
        gdk::Key::Shift_L => LogicalKey::LeftShift,
        gdk::Key::Shift_R => LogicalKey::RightShift,
        gdk::Key::Alt_L => LogicalKey::LeftAlt,
        gdk::Key::Alt_R => LogicalKey::RightAlt,
        gdk::Key::Super_L | gdk::Key::Meta_L => LogicalKey::LeftMeta,
        gdk::Key::Super_R | gdk::Key::Meta_R => LogicalKey::RightMeta,
        gdk::Key::Return | gdk::Key::KP_Enter => LogicalKey::Enter,
        gdk::Key::Escape => LogicalKey::Esc,
        gdk::Key::BackSpace => LogicalKey::Backspace,
        gdk::Key::Tab | gdk::Key::ISO_Left_Tab => LogicalKey::Tab,
        gdk::Key::space => LogicalKey::Space,
        gdk::Key::Delete => LogicalKey::Delete,
        gdk::Key::Insert => LogicalKey::Insert,
        gdk::Key::Home => LogicalKey::Home,
        gdk::Key::End => LogicalKey::End,
        gdk::Key::Page_Up => LogicalKey::PageUp,
        gdk::Key::Page_Down => LogicalKey::PageDown,
        gdk::Key::Up => LogicalKey::Up,
        gdk::Key::Down => LogicalKey::Down,
        gdk::Key::Left => LogicalKey::Left,
        gdk::Key::Right => LogicalKey::Right,
        gdk::Key::a | gdk::Key::A => LogicalKey::A,
        gdk::Key::b | gdk::Key::B => LogicalKey::B,
        gdk::Key::c | gdk::Key::C => LogicalKey::C,
        gdk::Key::d | gdk::Key::D => LogicalKey::D,
        gdk::Key::e | gdk::Key::E => LogicalKey::E,
        gdk::Key::f | gdk::Key::F => LogicalKey::F,
        gdk::Key::g | gdk::Key::G => LogicalKey::G,
        gdk::Key::h | gdk::Key::H => LogicalKey::H,
        gdk::Key::i | gdk::Key::I => LogicalKey::I,
        gdk::Key::j | gdk::Key::J => LogicalKey::J,
        gdk::Key::k | gdk::Key::K => LogicalKey::K,
        gdk::Key::l | gdk::Key::L => LogicalKey::L,
        gdk::Key::m | gdk::Key::M => LogicalKey::M,
        gdk::Key::n | gdk::Key::N => LogicalKey::N,
        gdk::Key::o | gdk::Key::O => LogicalKey::O,
        gdk::Key::p | gdk::Key::P => LogicalKey::P,
        gdk::Key::q | gdk::Key::Q => LogicalKey::Q,
        gdk::Key::r | gdk::Key::R => LogicalKey::R,
        gdk::Key::s | gdk::Key::S => LogicalKey::S,
        gdk::Key::t | gdk::Key::T => LogicalKey::T,
        gdk::Key::u | gdk::Key::U => LogicalKey::U,
        gdk::Key::v | gdk::Key::V => LogicalKey::V,
        gdk::Key::w | gdk::Key::W => LogicalKey::W,
        gdk::Key::x | gdk::Key::X => LogicalKey::X,
        gdk::Key::y | gdk::Key::Y => LogicalKey::Y,
        gdk::Key::z | gdk::Key::Z => LogicalKey::Z,
        gdk::Key::_0 => LogicalKey::Key0,
        gdk::Key::_1 => LogicalKey::Key1,
        gdk::Key::_2 => LogicalKey::Key2,
        gdk::Key::_3 => LogicalKey::Key3,
        gdk::Key::_4 => LogicalKey::Key4,
        gdk::Key::_5 => LogicalKey::Key5,
        gdk::Key::_6 => LogicalKey::Key6,
        gdk::Key::_7 => LogicalKey::Key7,
        gdk::Key::_8 => LogicalKey::Key8,
        gdk::Key::_9 => LogicalKey::Key9,
        gdk::Key::F1 => LogicalKey::F1,
        gdk::Key::F2 => LogicalKey::F2,
        gdk::Key::F3 => LogicalKey::F3,
        gdk::Key::F4 => LogicalKey::F4,
        gdk::Key::F5 => LogicalKey::F5,
        gdk::Key::F6 => LogicalKey::F6,
        gdk::Key::F7 => LogicalKey::F7,
        gdk::Key::F8 => LogicalKey::F8,
        gdk::Key::F9 => LogicalKey::F9,
        gdk::Key::F10 => LogicalKey::F10,
        gdk::Key::F11 => LogicalKey::F11,
        gdk::Key::F12 => LogicalKey::F12,
        gdk::Key::minus => LogicalKey::Minus,
        gdk::Key::equal => LogicalKey::Equal,
        gdk::Key::bracketleft => LogicalKey::LeftBrace,
        gdk::Key::bracketright => LogicalKey::RightBrace,
        gdk::Key::backslash => LogicalKey::Backslash,
        gdk::Key::semicolon => LogicalKey::Semicolon,
        gdk::Key::apostrophe => LogicalKey::Apostrophe,
        gdk::Key::grave => LogicalKey::Grave,
        gdk::Key::comma => LogicalKey::Comma,
        gdk::Key::period => LogicalKey::Dot,
        gdk::Key::slash => LogicalKey::Slash,
        gdk::Key::AudioRaiseVolume => LogicalKey::VolumeUp,
        gdk::Key::AudioLowerVolume => LogicalKey::VolumeDown,
        gdk::Key::AudioMute => LogicalKey::Mute,
        gdk::Key::AudioPlay => LogicalKey::PlayPause,
        gdk::Key::AudioNext => LogicalKey::NextSong,
        gdk::Key::AudioPrev => LogicalKey::PrevSong,
        _ => return None,
    };
    Some(lk)
}
