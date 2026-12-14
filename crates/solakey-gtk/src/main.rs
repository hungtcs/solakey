mod app_picker;
mod button_editor;
mod detail_page;
mod devices_page;
mod key_recorder;
mod profile_dialog;
mod remote_canvas;

use std::cell::RefCell;
use std::rc::Rc;

use clap::Parser;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::AdwApplicationWindowExt;
use solakey_core::domain::{AppConfig, EngineEvent};
use solakey_core::platform::linux::{LinuxEngineSession, start_linux_engine};
use tracing::error;
use tracing_subscriber::EnvFilter;

use crate::detail_page::DetailPage;
use crate::devices_page::DevicesPage;

const APP_ID: &str = "io.github.hungtcs.SolaKey";

#[derive(Parser, Debug)]
#[command(name = "solakey", about = "SolaKey — Bluetooth Voice Remote Controller for Linux")]
struct Args {
    /// Start minimized in the background without presenting the main window
    #[arg(long)]
    minimized: bool,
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

    let app = adw::Application::builder().application_id(APP_ID).build();

    let start_minimized = args.minimized;
    {
        let engine = engine_handle.clone();
        let cfg_path = config_path.clone();
        let rt_h = rt_handle.clone();
        app.connect_activate(move |app| {
            if let Some(win) = app.active_window() {
                win.present();
                return;
            }

            let nav_view = adw::NavigationView::new();

            let detail_page = DetailPage::new(engine.clone(), cfg_path.clone(), rt_h.clone());
            let devices_page = {
                let nv = nav_view.clone();
                let dp = detail_page.clone();
                DevicesPage::new(move || {
                    dp.refresh_overview();
                    nv.push(&dp.nav_page);
                })
            };

            nav_view.add(&devices_page.nav_page);

            let snap = engine.snapshot();
            devices_page.update_from_snapshot(&snap);
            detail_page.update_from_snapshot(&snap);

            // Minimum window size prevents home cards and 3-column remote stage from clipping
            let window = adw::ApplicationWindow::builder()
                .application(app)
                .title("SolaKey")
                .default_width(920)
                .default_height(720)
                .width_request(680)
                .height_request(600)
                .content(&nav_view)
                .build();

            // Compact breakpoint for narrower windows (680..=820px)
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

            // Subscribe to live core EngineEvents on GTK's main loop
            let mut rx = engine.subscribe();
            let eng_loop = engine.clone();
            let dev_p = devices_page.clone();
            let det_p = detail_page.clone();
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
                                dev_p.update_from_snapshot(&s);
                                det_p.update_from_snapshot(&s);
                            }
                            EngineEvent::ButtonActivity { button, pressed } => {
                                det_p.set_button_pressed(button, pressed);
                            }
                            EngineEvent::ProfileChanged(_) | EngineEvent::ConfigUpdated => {
                                let s = eng_loop.snapshot();
                                dev_p.update_from_snapshot(&s);
                                det_p.update_from_snapshot(&s);
                                det_p.refresh_overview();
                            }
                            EngineEvent::AudioLevelUpdated(level) => {
                                det_p.update_audio_level(level);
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

    if let Some(sess) = session_holder.borrow_mut().take() {
        rt.block_on(sess.shutdown());
    }

    if exit_code != glib::ExitCode::SUCCESS {
        anyhow::bail!("GTK application exited with code {:?}", exit_code);
    }
    Ok(())
}
