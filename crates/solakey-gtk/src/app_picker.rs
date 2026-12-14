//! Desktop application picker dialog using GIO AppInfo.

use std::rc::Rc;

use gtk4::gio;
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Image, ListBox, Orientation, ScrolledWindow, SearchEntry, SelectionMode};
use libadwaita as adw;
use libadwaita::prelude::*;

struct AppEntry {
    id: String,
    name: String,
    row: adw::ActionRow,
}

/// Open an Adwaita dialog listing installed desktop applications with live search.
pub fn open_app_picker<F: Fn(String, String) + 'static>(
    parent: &impl IsA<gtk4::Widget>,
    on_selected: F,
) {
    let dialog = adw::Dialog::builder()
        .title("选择要启动的应用")
        .content_width(440)
        .content_height(520)
        .build();

    let header = adw::HeaderBar::new();

    let search = SearchEntry::new();
    search.set_placeholder_text(Some("搜索应用名称或 ID…"));
    search.set_margin_top(10);
    search.set_margin_bottom(10);
    search.set_margin_start(14);
    search.set_margin_end(14);

    let scroll = ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);

    let list_box = ListBox::new();
    list_box.set_selection_mode(SelectionMode::None);
    list_box.add_css_class("boxed-list");
    list_box.set_margin_top(6);
    list_box.set_margin_bottom(16);
    list_box.set_margin_start(14);
    list_box.set_margin_end(14);

    let mut apps: Vec<gio::AppInfo> = gio::AppInfo::all()
        .into_iter()
        .filter(|a| a.should_show() && a.id().is_some())
        .collect();
    apps.sort_by(|a, b| {
        a.name()
            .as_str()
            .to_lowercase()
            .cmp(&b.name().as_str().to_lowercase())
    });

    let on_selected = Rc::new(on_selected);
    let mut entries: Vec<AppEntry> = Vec::with_capacity(apps.len());

    for app in apps {
        let Some(id_gs) = app.id() else {
            continue;
        };
        let app_id = id_gs.to_string();
        let app_name = app.name().to_string();

        let row = adw::ActionRow::builder()
            .title(&app_name)
            .subtitle(&app_id)
            .activatable(true)
            .build();

        if let Some(gicon) = app.icon() {
            let img = Image::from_gicon(&gicon);
            img.set_pixel_size(28);
            row.add_prefix(&img);
        }

        let dlg = dialog.clone();
        let cb = on_selected.clone();
        let id_clone = app_id.clone();
        let name_clone = app_name.clone();
        row.connect_activated(move |_| {
            cb(id_clone.clone(), name_clone.clone());
            dlg.close();
        });

        list_box.append(&row);
        entries.push(AppEntry {
            id: app_id.to_lowercase(),
            name: app_name.to_lowercase(),
            row,
        });
    }

    let entries = Rc::new(entries);
    {
        let entries_ref = entries.clone();
        search.connect_search_changed(move |entry| {
            let q = entry.text().trim().to_lowercase();
            for item in entries_ref.iter() {
                let visible = q.is_empty() || item.name.contains(&q) || item.id.contains(&q);
                item.row.set_visible(visible);
            }
        });
    }

    scroll.set_child(Some(&list_box));

    let body = GtkBox::new(Orientation::Vertical, 0);
    body.append(&search);
    body.append(&scroll);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));

    dialog.present(Some(parent));
    search.grab_focus();
}
