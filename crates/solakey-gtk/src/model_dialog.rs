//! Built-in local ASR model manager & guided downloader dialog.
//!
//! Guides first-time users to download SenseVoice-Small (int8 ONNX) into
//! `~/.local/share/solakey/models/` without touching the terminal, preferring
//! `axel -n 16` if available and falling back to `curl -fSL`.

use std::process::Command;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Align, Box as GtkBox, Button, Label, Orientation, ProgressBar};
use libadwaita as adw;
use libadwaita::prelude::*;
use solakey_core::asr::SenseVoiceRecognizer;
use solakey_core::domain::EngineCommand;
use solakey_core::engine::EngineHandle;

const DEFAULT_MODEL_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17.tar.bz2";

pub fn open_model_manager<F: Fn() + 'static>(
    parent: &impl IsA<gtk4::Widget>,
    engine: EngineHandle,
    rt_handle: tokio::runtime::Handle,
    on_model_ready: F,
) {
    let dialog = adw::Dialog::builder()
        .title("本地离线语音模型管理")
        .content_width(480)
        .build();

    let header = adw::HeaderBar::new();

    let outer = GtkBox::new(Orientation::Vertical, 16);
    outer.set_margin_top(18);
    outer.set_margin_bottom(22);
    outer.set_margin_start(18);
    outer.set_margin_end(18);

    // === Model status group ===
    let status_group = adw::PreferencesGroup::builder()
        .title("SenseVoice-Small (int8 ONNX)")
        .description("支持中/英/日/韩/粤混输与自动标点，纯 CPU 推理仅需 ~130ms，体积约 155MB（解压后 239MB）")
        .build();

    let installed_dir = SenseVoiceRecognizer::discover_default_model_dir();
    let status_row = adw::ActionRow::builder()
        .title("当前状态")
        .subtitle(match &installed_dir {
            Some(p) => format!("已就绪 · {}", p.display()),
            None => "尚未下载（下载后即可使用「本地语音输入」）".into(),
        })
        .build();

    let open_dir_btn = Button::with_label("打开模型目录");
    open_dir_btn.set_valign(Align::Center);
    open_dir_btn.connect_clicked(|_| {
        if let Some(root) = SenseVoiceRecognizer::default_models_root() {
            let _ = std::fs::create_dir_all(&root);
            let uri = format!("file://{}", root.display());
            let _ = gio::AppInfo::launch_default_for_uri(&uri, Option::<&gio::AppLaunchContext>::None);
        }
    });
    status_row.add_suffix(&open_dir_btn);
    status_group.add(&status_row);

    let url_row = adw::EntryRow::builder()
        .title("下载地址（可替换为镜像地址）")
        .text(DEFAULT_MODEL_URL)
        .build();
    status_group.add(&url_row);

    outer.append(&status_group);

    // === Progress area ===
    let progress_box = GtkBox::new(Orientation::Vertical, 8);
    progress_box.set_visible(false);
    let progress_bar = ProgressBar::new();
    progress_bar.set_pulse_step(0.15);
    let progress_label = Label::new(Some("准备下载…"));
    progress_label.set_halign(Align::Start);
    progress_label.add_css_class("caption");
    progress_label.add_css_class("dim-label");
    progress_box.append(&progress_bar);
    progress_box.append(&progress_label);
    outer.append(&progress_box);

    // === Action button ===
    let dl_btn = Button::with_label(if installed_dir.is_some() {
        "重新下载模型"
    } else {
        "一键下载并安装模型"
    });
    dl_btn.add_css_class("suggested-action");
    dl_btn.add_css_class("pill");
    dl_btn.set_halign(Align::Center);
    outer.append(&dl_btn);

    let on_model_ready = std::rc::Rc::new(on_model_ready);
    {
        let url_row = url_row.clone();
        let status_row = status_row.clone();
        let progress_box = progress_box.clone();
        let progress_bar = progress_bar.clone();
        let progress_label = progress_label.clone();
        let dl_btn_ref = dl_btn.clone();
        let engine = engine.clone();
        let rt_h = rt_handle.clone();
        let ready_cb = on_model_ready.clone();

        dl_btn.connect_clicked(move |_| {
            let url = url_row.text().trim().to_string();
            if url.is_empty() {
                return;
            }
            dl_btn_ref.set_sensitive(false);
            progress_box.set_visible(true);
            progress_label.set_text("正在下载模型压缩包（优先使用 axel 多线程，否则使用 curl）…");

            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, String>>();

            // Pulse progress bar smoothly while downloading
            let pb = progress_bar.clone();
            let pbox = progress_box.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                if !pbox.is_visible() {
                    return glib::ControlFlow::Break;
                }
                pb.pulse();
                glib::ControlFlow::Continue
            });

            // Background download + extract
            rt_h.spawn_blocking(move || {
                let res = download_and_extract_model(&url);
                let _ = tx.send(res.map_err(|e| e.to_string()));
            });

            let status_row = status_row.clone();
            let progress_box = progress_box.clone();
            let progress_label = progress_label.clone();
            let dl_btn_ref = dl_btn_ref.clone();
            let engine = engine.clone();
            let rt_h = rt_h.clone();
            let ready_cb = ready_cb.clone();
            glib::MainContext::default().spawn_local(async move {
                if let Some(result) = rx.recv().await {
                    progress_box.set_visible(false);
                    dl_btn_ref.set_sensitive(true);
                    match result {
                        Ok(dir) => {
                            status_row.set_subtitle(&format!("已就绪 · {dir}"));
                            dl_btn_ref.set_label("重新下载模型");
                            let eng = engine.clone();
                            rt_h.spawn(async move {
                                let _ = eng.send_command(EngineCommand::ReloadAsr).await;
                            });
                            ready_cb();
                        }
                        Err(err) => {
                            progress_box.set_visible(true);
                            progress_label.set_text(&format!("下载失败：{err}"));
                        }
                    }
                }
            });
        });
    }

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&outer));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(parent));
}

fn download_and_extract_model(url: &str) -> anyhow::Result<String> {
    let models_root = SenseVoiceRecognizer::default_models_root()
        .ok_or_else(|| anyhow::anyhow!("无法确定模型存储目录"))?;
    std::fs::create_dir_all(&models_root)?;

    let archive = models_root.join("sense-voice-download.tar.bz2");
    let _ = std::fs::remove_file(&archive);

    // Prefer `axel -n 16` for fast multi-connection download; fall back to `curl -fSL`
    let has_axel = Command::new("axel")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    let status = if has_axel {
        Command::new("axel")
            .args(["-n", "16", "-q", "-o"])
            .arg(&archive)
            .arg(url)
            .status()?
    } else {
        Command::new("curl")
            .args(["-fSL", "-o"])
            .arg(&archive)
            .arg(url)
            .status()?
    };

    if !status.success() {
        let _ = std::fs::remove_file(&archive);
        anyhow::bail!("下载命令退出码: {status}");
    }

    let tar_status = Command::new("tar")
        .arg("-xjf")
        .arg(&archive)
        .arg("-C")
        .arg(&models_root)
        .status()?;
    let _ = std::fs::remove_file(&archive);

    if !tar_status.success() {
        anyhow::bail!("解压模型失败，退出码: {tar_status}");
    }

    let found = SenseVoiceRecognizer::discover_default_model_dir()
        .ok_or_else(|| anyhow::anyhow!("解压后未找到 model.int8.onnx / tokens.txt"))?;
    Ok(found.display().to_string())
}
