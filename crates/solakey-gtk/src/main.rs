mod app_picker;
mod button_editor;
mod detail_page;
mod devices_page;
mod ibus_setup;
mod key_recorder;
mod model_dialog;
mod notify;
mod preferences_dialog;
mod profile_dialog;
mod remote_canvas;
mod tray;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use clap::Parser;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::{AdwApplicationWindowExt, AdwDialogExt};
use solakey_core::domain::{AppConfig, EngineCommand, EngineEvent};
use solakey_core::platform::linux::{LinuxEngineSession, start_linux_engine};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::detail_page::DetailPage;
use crate::devices_page::DevicesPage;
use crate::tray::{TrayAction, TrayController, TrayState};

const APP_ID: &str = "io.github.hungtcs.SolaKey";
const APP_ICON_SVG: &str = include_str!("../../../assets/icons/io.github.hungtcs.SolaKey.svg");

/// Ensure the `io.github.hungtcs.SolaKey` icon is discoverable by GTK's `IconTheme`
/// even when running uninstalled (e.g. `./target/debug/solakey` during development).
fn ensure_app_icon_registered() {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };
    let theme = gtk4::IconTheme::for_display(&display);
    if theme.has_icon(APP_ID) {
        return;
    }

    let base_dir = std::env::var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("solakey-icons");
    let apps_dir = base_dir.join("hicolor").join("scalable").join("apps");
    if fs::create_dir_all(&apps_dir).is_ok() {
        let themed_svg = apps_dir.join(format!("{APP_ID}.svg"));
        let unthemed_svg = base_dir.join(format!("{APP_ID}.svg"));
        let _ = fs::write(&themed_svg, APP_ICON_SVG);
        let _ = fs::write(&unthemed_svg, APP_ICON_SVG);
        theme.add_search_path(&base_dir);
    }
}

#[derive(Parser, Debug)]
#[command(name = "solakey", about = "SolaKey — Bluetooth Voice Remote Controller for Linux")]
struct Args {
    /// Start minimized in the background without presenting the main window
    #[arg(long)]
    minimized: bool,
}

fn autostart_desktop_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("autostart").join("solakey.desktop"))
}

fn is_autostart_enabled() -> bool {
    autostart_desktop_path().map(|p| p.exists()).unwrap_or(false)
}

fn set_autostart_enabled(enable: bool) -> anyhow::Result<()> {
    let Some(path) = autostart_desktop_path() else {
        anyhow::bail!("cannot resolve autostart directory");
    };
    if enable {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let exe = std::env::current_exe()?;
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=SolaKey\nComment=Bluetooth Voice Remote Controller\nExec={} --minimized\nIcon=io.github.hungtcs.SolaKey\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        fs::write(&path, content)?;
        info!("Enabled autostart: {}", path.display());
    } else if path.exists() {
        fs::remove_file(&path)?;
        info!("Disabled autostart: {}", path.display());
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();

    let config_path = AppConfig::default_path()?;
    let config = AppConfig::load_or_create(&config_path)?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let rt_handle = rt.handle().clone();

    let session = rt.block_on(start_linux_engine(config))?;
    let engine_handle = session.handle.clone();
    let session_holder: Rc<RefCell<Option<LinuxEngineSession>>> =
        Rc::new(RefCell::new(Some(session)));

    // Spawn SNI system tray icon (silently degrades if no AppIndicator watcher is present)
    let init_cfg = engine_handle.config();
    let init_profiles: Vec<String> = init_cfg.profiles.iter().map(|p| p.name.clone()).collect();
    let (tray_ctrl, tray_rx) = TrayController::spawn(TrayState::from_snapshot(
        &engine_handle.snapshot(),
        init_profiles,
    ));
    let tray_ctrl = Rc::new(tray_ctrl);
    let tray_rx_holder: Rc<RefCell<Option<tokio::sync::mpsc::UnboundedReceiver<TrayAction>>>> =
        Rc::new(RefCell::new(Some(tray_rx)));

    let app = adw::Application::builder().application_id(APP_ID).build();

    // Keep GTK alive when window is hidden to background; dropped only on explicit Quit.
    let hold_guard: Rc<RefCell<Option<gio::ApplicationHoldGuard>>> = Rc::new(RefCell::new(None));
    let main_window_ref: Rc<RefCell<Option<adw::ApplicationWindow>>> = Rc::new(RefCell::new(None));

    // Action: app.quit (from menu, tray, or Ctrl+Q)
    let quit_action = gio::SimpleAction::new("quit", None);
    {
        let app_ref = app.clone();
        let hold_ref = hold_guard.clone();
        let win_ref = main_window_ref.clone();
        quit_action.connect_activate(move |_, _| {
            hold_ref.borrow_mut().take();
            if let Some(w) = win_ref.borrow_mut().take() {
                w.destroy();
            }
            app_ref.quit();
        });
    }
    app.add_action(&quit_action);
    app.set_accels_for_action("app.quit", &["<Primary>q"]);

    // Stateful Action: app.toggle-autostart
    let autostart_action =
        gio::SimpleAction::new_stateful("toggle-autostart", None, &is_autostart_enabled().to_variant());
    autostart_action.connect_activate(|action, _| {
        let current = action
            .state()
            .and_then(|s| s.get::<bool>())
            .unwrap_or(false);
        let next = !current;
        if let Err(e) = set_autostart_enabled(next) {
            error!("Failed to toggle autostart: {e}");
        } else {
            action.set_state(&next.to_variant());
        }
    });
    app.add_action(&autostart_action);

    let start_minimized = args.minimized;
    {
        let engine = engine_handle.clone();
        let cfg_path = config_path.clone();
        let rt_h = rt_handle.clone();
        let tray_c = tray_ctrl.clone();
        let tray_rx_h = tray_rx_holder.clone();
        let hold_ref = hold_guard.clone();
        let win_ref = main_window_ref.clone();
        let autostart_act = autostart_action.clone();

        app.connect_activate(move |app| {
            if let Some(win) = win_ref.borrow().as_ref() {
                win.set_visible(true);
                win.present();
                return;
            }

            // Hold application so hiding the window keeps background remapping & virtual mic alive
            *hold_ref.borrow_mut() = Some(app.hold());

            ensure_app_icon_registered();

            let nav_view = adw::NavigationView::new();

            let detail_page = DetailPage::new(engine.clone(), cfg_path.clone(), rt_h.clone());
            let devices_page_holder: Rc<RefCell<Option<DevicesPage>>> = Rc::new(RefCell::new(None));
            let devices_page = {
                let nv = nav_view.clone();
                let dp = detail_page.clone();
                let app_ref = app.clone();
                DevicesPage::new(
                    move || {
                        dp.refresh_overview();
                        nv.push(&dp.nav_page);
                    },
                    move || {
                        app_ref.activate_action("open-models", None);
                    },
                )
            };
            *devices_page_holder.borrow_mut() = Some(devices_page.clone());

            // Register app.open-models action (from menu or first-run banner)
            let open_models_action = gio::SimpleAction::new("open-models", None);
            {
                let win_ref = win_ref.clone();
                let eng_ref = engine.clone();
                let rt_ref = rt_h.clone();
                let dp_holder = devices_page_holder.clone();
                open_models_action.connect_activate(move |_, _| {
                    if let Some(win) = win_ref.borrow().as_ref() {
                        let dp_h = dp_holder.clone();
                        model_dialog::open_model_manager(
                            win,
                            eng_ref.clone(),
                            rt_ref.clone(),
                            move || {
                                if let Some(dp) = dp_h.borrow().as_ref() {
                                    dp.refresh_model_banner();
                                }
                            },
                        );
                    }
                });
            }
            app.add_action(&open_models_action);

            // Register app.open-preferences action (<Primary>comma)
            let open_prefs_action = gio::SimpleAction::new("open-preferences", None);
            {
                let win_ref = win_ref.clone();
                let eng_ref = engine.clone();
                let cfg_p = cfg_path.clone();
                let rt_ref = rt_h.clone();
                let dp_holder = devices_page_holder.clone();
                let autostart_a = autostart_act.clone();
                open_prefs_action.connect_activate(move |_, _| {
                    if let Some(win) = win_ref.borrow().as_ref() {
                        let dp_h = dp_holder.clone();
                        let as_act = autostart_a.clone();
                        preferences_dialog::open_preferences_dialog(
                            win,
                            eng_ref.clone(),
                            cfg_p.clone(),
                            rt_ref.clone(),
                            is_autostart_enabled(),
                            move |enable| {
                                set_autostart_enabled(enable)?;
                                as_act.set_state(&enable.to_variant());
                                Ok(())
                            },
                            move || {
                                if let Some(dp) = dp_h.borrow().as_ref() {
                                    dp.refresh_model_banner();
                                }
                            },
                        );
                    }
                });
            }
            app.add_action(&open_prefs_action);
            app.set_accels_for_action("app.open-preferences", &["<Primary>comma"]);

            // Register app.about action (AdwAboutDialog)
            let about_action = gio::SimpleAction::new("about", None);
            {
                let win_ref = win_ref.clone();
                about_action.connect_activate(move |_, _| {
                    if let Some(win) = win_ref.borrow().as_ref() {
                        let about = adw::AboutDialog::builder()
                            .application_name("SolaKey")
                            .application_icon(APP_ID)
                            .version(env!("CARGO_PKG_VERSION"))
                            .developer_name("hungtcs")
                            .website("https://github.com/hungtcs/solakey")
                            .issue_url("https://github.com/hungtcs/solakey/issues")
                            .license_type(gtk4::License::MitX11)
                            .comments("适用于 Linux Wayland (GNOME) 的蓝牙语音遥控器按键映射、PipeWire 虚拟麦克风与本地离线语音输入工具。")
                            .build();
                        about.present(Some(win));
                    }
                });
            }
            app.add_action(&about_action);

            nav_view.add(&devices_page.nav_page);

            let snap = engine.snapshot();
            devices_page.update_from_snapshot(&snap);
            detail_page.update_from_snapshot(&snap);

            let window = adw::ApplicationWindow::builder()
                .application(app)
                .title("SolaKey")
                .default_width(940)
                .default_height(720)
                .width_request(680)
                .height_request(600)
                .content(&nav_view)
                .build();

            // Close button hides to background instead of quitting
            let notified_bg = Rc::new(Cell::new(false));
            {
                let notified_bg = notified_bg.clone();
                window.connect_close_request(move |win| {
                    win.set_visible(false);
                    if !notified_bg.replace(true) {
                        notify::notify_minimized_to_background();
                    }
                    glib::Propagation::Stop
                });
            }

            // Responsive compact breakpoint for narrower windows (680..=820px)
            let bp = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                820.0,
                adw::LengthUnit::Px,
            ));
            {
                let dp = detail_page.clone();
                bp.connect_apply(move |_| dp.set_narrow(true));
            }
            {
                let dp = detail_page.clone();
                bp.connect_unapply(move |_| dp.set_narrow(false));
            }
            window.add_breakpoint(bp);

            *win_ref.borrow_mut() = Some(window.clone());

            // Bridge SNI tray actions onto GTK main loop
            if let Some(mut trx) = tray_rx_h.borrow_mut().take() {
                let app_for_tray = app.clone();
                let win_for_tray = window.clone();
                let eng_for_tray = engine.clone();
                let path_for_tray = cfg_path.clone();
                let rt_for_tray = rt_h.clone();
                glib::MainContext::default().spawn_local(async move {
                    while let Some(action) = trx.recv().await {
                        match action {
                            TrayAction::ShowWindow => {
                                win_for_tray.set_visible(true);
                                win_for_tray.present();
                            }
                            TrayAction::SwitchProfile(name) => {
                                let mut cfg = eng_for_tray.config();
                                if cfg.active_profile != name {
                                    cfg.active_profile = name;
                                    let eng = eng_for_tray.clone();
                                    let p = path_for_tray.clone();
                                    rt_for_tray.spawn(async move {
                                        let _ = eng.save_and_reload_config(&p, cfg).await;
                                    });
                                }
                            }
                            TrayAction::ToggleMic => {
                                let want = !eng_for_tray.snapshot().mic_active;
                                let eng = eng_for_tray.clone();
                                rt_for_tray.spawn(async move {
                                    let _ = eng.send_command(EngineCommand::SetMicActive(want)).await;
                                });
                            }
                            TrayAction::Quit => {
                                app_for_tray.activate_action("quit", None);
                            }
                        }
                    }
                });
            }

            // Subscribe to live core EngineEvents on GTK's main loop
            let mut rx = engine.subscribe();
            let eng_loop = engine.clone();
            let dev_p = devices_page.clone();
            let det_p = detail_page.clone();
            let tray_loop = tray_c.clone();
            let last_notified_profile = Rc::new(RefCell::new(snap.active_profile.clone()));
            glib::MainContext::default().spawn_local(async move {
                loop {
                    match rx.recv().await {
                        Ok(ev) => match ev {
                            EngineEvent::RemoteConnected(_)
                            | EngineEvent::RemoteDisconnected
                            | EngineEvent::InputConnected { .. }
                            | EngineEvent::InputDisconnected
                            | EngineEvent::BatteryUpdated(_)
                            | EngineEvent::MicStateChanged { .. } => {
                                let s = eng_loop.snapshot();
                                let profiles: Vec<String> = eng_loop
                                    .config()
                                    .profiles
                                    .into_iter()
                                    .map(|p| p.name)
                                    .collect();
                                dev_p.update_from_snapshot(&s);
                                det_p.update_from_snapshot(&s);
                                tray_loop.update(TrayState::from_snapshot(&s, profiles));
                            }
                            EngineEvent::ButtonActivity { button, pressed } => {
                                det_p.set_button_pressed(button, pressed);
                            }
                            EngineEvent::ProfileChanged(name) => {
                                let s = eng_loop.snapshot();
                                let profiles: Vec<String> = eng_loop
                                    .config()
                                    .profiles
                                    .into_iter()
                                    .map(|p| p.name)
                                    .collect();
                                dev_p.update_from_snapshot(&s);
                                det_p.update_from_snapshot(&s);
                                det_p.refresh_overview();
                                tray_loop.update(TrayState::from_snapshot(&s, profiles));

                                let mut prev = last_notified_profile.borrow_mut();
                                if *prev != name {
                                    *prev = name.clone();
                                    notify::notify_profile_switched(&name);
                                }
                            }
                            EngineEvent::ConfigUpdated => {
                                let s = eng_loop.snapshot();
                                let profiles: Vec<String> = eng_loop
                                    .config()
                                    .profiles
                                    .into_iter()
                                    .map(|p| p.name)
                                    .collect();
                                dev_p.update_from_snapshot(&s);
                                det_p.update_from_snapshot(&s);
                                det_p.refresh_overview();
                                tray_loop.update(TrayState::from_snapshot(&s, profiles));
                            }
                            EngineEvent::AudioLevelUpdated(level) => {
                                det_p.update_audio_level(level);
                            }
                            EngineEvent::TranscriptionCompleted(text) => {
                                info!("Voice dictation committed: {text}");
                            }
                            EngineEvent::Error(msg) => {
                                error!("Engine error: {msg}");
                            }
                            EngineEvent::ActionTriggered { .. } => {}
                        },
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });

            if !start_minimized {
                window.present();
            }
        });
    }

    let exit_code = app.run_with_args::<&str>(&[]);

    tray_ctrl.shutdown();
    if let Some(sess) = session_holder.borrow_mut().take() {
        rt.block_on(sess.shutdown());
    }

    if exit_code != glib::ExitCode::SUCCESS {
        anyhow::bail!("GTK application exited with code {:?}", exit_code);
    }
    Ok(())
}
