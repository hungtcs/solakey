use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use clap::{Parser, Subcommand};
use solakey_core::asr::SenseVoiceRecognizer;
use solakey_core::audio::AtvvEvent;
use solakey_core::domain::{AppConfig, EngineEvent};
use solakey_core::platform::linux::atvv_bluez::{BluezAtvvClient, discover_atvv_devices};
use solakey_core::platform::linux::evdev_input::{discover_bluetooth_inputs, map_evdev_key, open_device};
use solakey_core::platform::linux::ibus_injector::IbusTextInjector;
use solakey_core::platform::linux::start_linux_engine;
use solakey_core::traits::{SpeechRecognizer, TextInjector};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "solakey-probe", about = "Hardware probe & CLI runner for SolaKey core")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List connected ATVV Bluetooth remotes and Bluetooth evdev input devices
    Devices,
    /// Listen to ATVV voice stream and record speech into WAV files
    Voice {
        /// Output WAV file path
        #[arg(short, long, default_value = "remote_voice.wav")]
        output: PathBuf,
        /// Optional remote Bluetooth MAC address (e.g. 70:4F:08:22:12:A3)
        #[arg(long)]
        mac: Option<String>,
        /// Force-open the remote microphone for N seconds without pressing the voice button
        #[arg(long)]
        force_open_secs: Option<u64>,
        /// Exit after saving the first recording
        #[arg(long, default_value_t = true)]
        once: bool,
    },
    /// Capture and print normalized & raw keycodes from the remote's evdev device
    Keys {
        /// Path to evdev device (auto-detects Bluetooth remote if omitted)
        #[arg(short, long)]
        device: Option<PathBuf>,
        /// Exclusively grab the device so GNOME doesn't also handle the keys
        #[arg(long)]
        grab: bool,
    },
    /// Run the full SolaKey core engine (button remapping + PipeWire virtual mic) in the terminal
    Run {
        /// Custom config file path (defaults to ~/.config/solakey/config.toml)
        #[arg(short, long)]
        config: Option<PathBuf>,
        /// Disable PipeWire virtual microphone
        #[arg(long)]
        no_mic: bool,
        /// Do not exclusively grab evdev input
        #[arg(long)]
        no_grab: bool,
    },
    /// Verify ATVV open/close mic behavior on real hardware
    ProbeModes,
    /// Test native IBus text commitment
    TestIbus {
        /// Text to commit into the currently focused window
        #[arg(short, long, default_value = "你好 SolaKey！这是标准 IBus 输入法上屏测试。")]
        text: String,
        /// Seconds to wait before committing so you can focus a target window
        #[arg(short, long, default_value_t = 3)]
        delay_secs: u64,
    },
    /// Benchmark local SenseVoice-Small ASR on a WAV file
    TestAsr {
        /// Path to 16kHz mono 16-bit WAV file (uses model's test_wavs/zh.wav if omitted)
        #[arg(short, long)]
        wav: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Devices => cmd_devices().await,
        Commands::Voice {
            output,
            mac,
            force_open_secs,
            once,
        } => cmd_voice(output, mac, force_open_secs, once).await,
        Commands::Keys { device, grab } => cmd_keys(device, grab),
        Commands::Run {
            config,
            no_mic,
            no_grab,
        } => cmd_run(config, no_mic, no_grab).await,
        Commands::ProbeModes => cmd_probe_modes().await,
        Commands::TestIbus { text, delay_secs } => cmd_test_ibus(text, delay_secs),
        Commands::TestAsr { wav } => cmd_test_asr(wav),
    }
}

fn cmd_test_ibus(text: String, delay_secs: u64) -> Result<()> {
    let injector = IbusTextInjector::start_or_connect()?;
    println!("IBus engine helper ready! Focus any text input (VS Code / terminal / browser)...");
    for i in (1..=delay_secs).rev() {
        println!("  Committing in {i}s...");
        std::thread::sleep(Duration::from_secs(1));
    }
    println!("Committing: \"{text}\"");
    injector.commit_text(&text)?;
    println!("Done! Previous IBus engine restored.");
    Ok(())
}

fn cmd_test_asr(wav: Option<PathBuf>) -> Result<()> {
    let model_dir = SenseVoiceRecognizer::discover_default_model_dir()
        .ok_or_else(|| anyhow!("no SenseVoice model found under ~/.local/share/solakey/models/"))?;
    let wav_path = wav.unwrap_or_else(|| model_dir.join("test_wavs").join("zh.wav"));

    let mut reader = hound::WavReader::open(&wav_path)
        .with_context(|| format!("failed to open WAV {}", wav_path.display()))?;
    let spec = reader.spec();
    let samples: Vec<i16> = reader.samples::<i16>().collect::<std::result::Result<_, _>>()?;
    println!(
        "Loaded {} ({}Hz, {:.2}s)",
        wav_path.display(),
        spec.sample_rate,
        samples.len() as f64 / spec.sample_rate as f64
    );

    let rec = SenseVoiceRecognizer::load(&model_dir, "auto", 4)?;
    let t0 = std::time::Instant::now();
    let text = rec.transcribe(spec.sample_rate, &samples)?;
    println!("Result ({}ms): {text}", t0.elapsed().as_millis());
    Ok(())
}

async fn cmd_probe_modes() -> Result<()> {
    let client = BluezAtvvClient::connect(None).await?;
    println!("Connected to {} ({})", client.info.name, client.info.id);
    let (mut events, ctrl) = client.start_listening(false).await?;
    tokio::time::sleep(Duration::from_millis(250)).await;

    for round in 1..=2 {
        println!("\n=== Toggle-Mic Verification Round {round} ===");
        ctrl.open_mic().await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        let mut frames = 0usize;
        let mut peak_max = 0u16;
        let mut stopped_early = false;
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(200), events.recv()).await {
                Ok(Some(AtvvEvent::AudioStart {
                    stream_id,
                    sample_rate,
                    ..
                })) => {
                    println!("  [OK] AUDIO_START (sid={stream_id}, {sample_rate}Hz)");
                }
                Ok(Some(AtvvEvent::AudioFrame { samples, .. })) => {
                    frames += 1;
                    if let Some(p) = samples.iter().map(|s| s.unsigned_abs()).max() {
                        peak_max = peak_max.max(p);
                    }
                }
                Ok(Some(AtvvEvent::AudioStop { reason })) => {
                    println!("  [WARN] early AUDIO_STOP: reason={reason:?} after {frames} frames");
                    stopped_early = true;
                    break;
                }
                _ => {}
            }
        }
        println!("  After 2s: frames={frames}, peak={peak_max}/32768, stopped_early={stopped_early}");

        let t_close = std::time::Instant::now();
        ctrl.close_mic().await?;
        let close_deadline = tokio::time::Instant::now() + Duration::from_secs(1);
        let mut closed_ok = false;
        while tokio::time::Instant::now() < close_deadline {
            if let Ok(Some(AtvvEvent::AudioStop { reason })) =
                tokio::time::timeout(Duration::from_millis(100), events.recv()).await
            {
                println!(
                    "  [OK] AUDIO_STOP received in {}ms (reason={reason:?})",
                    t_close.elapsed().as_millis()
                );
                closed_ok = true;
                break;
            }
        }
        if !closed_ok {
            println!("  [FAIL] Did not receive AUDIO_STOP within 1s after MIC_CLOSE");
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    Ok(())
}

async fn cmd_devices() -> Result<()> {
    println!("=== ATVV Bluetooth Remotes (BlueZ) ===");
    let remotes = discover_atvv_devices().await?;
    if remotes.is_empty() {
        println!("  (none found)");
    } else {
        for r in remotes {
            let bat = r
                .battery
                .map(|b| format!("{b}%"))
                .unwrap_or_else(|| "unknown".into());
            println!(
                "  {} | MAC={} | connected={} | battery={}",
                r.name, r.id, r.connected, bat
            );
        }
    }

    println!("\n=== Bluetooth evdev Input Devices ===");
    let inputs = discover_bluetooth_inputs();
    if inputs.is_empty() {
        println!("  (none readable — check 70-solakey.rules permissions)");
    } else {
        for dev in inputs {
            println!(
                "  {} | path={} | uniq={}",
                dev.name,
                dev.path.display(),
                dev.uniq.as_deref().unwrap_or("-")
            );
        }
    }
    Ok(())
}

async fn cmd_voice(
    output: PathBuf,
    mac: Option<String>,
    force_open_secs: Option<u64>,
    once: bool,
) -> Result<()> {
    let target_mac = mac
        .map(|s| s.parse().context("invalid MAC address"))
        .transpose()?;

    let client = BluezAtvvClient::connect(target_mac).await?;
    println!(
        "Connected to {} ({}), battery={:?}%",
        client.info.name, client.info.id, client.info.battery
    );

    let (mut events, controller) = client.start_listening(true).await?;

    let mut stop_deadline: Option<tokio::time::Instant> = None;
    if let Some(secs) = force_open_secs {
        let ctrl = controller.clone();
        stop_deadline = Some(
            tokio::time::Instant::now()
                + Duration::from_secs(secs)
                + Duration::from_millis(1200),
        );
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            println!("Sending MIC_OPEN for {secs}s...");
            let _ = ctrl.open_mic().await;
            tokio::time::sleep(Duration::from_secs(secs)).await;
            println!("Sending MIC_CLOSE...");
            let _ = ctrl.close_mic().await;
        });
    } else {
        println!("Ready! Press and hold the voice button on your remote and speak...");
    }

    let mut sample_rate = 16_000u32;
    let mut pcm_samples: Vec<i16> = Vec::new();
    let mut frame_count: usize = 0;

    loop {
        let ev = if let Some(deadline) = stop_deadline {
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Some(ev)) => ev,
                Ok(None) => break,
                Err(_) => AtvvEvent::AudioStop { reason: None },
            }
        } else {
            match events.recv().await {
                Some(ev) => ev,
                None => break,
            }
        };

        match ev {
            AtvvEvent::StartSearch => println!(">> Voice button pressed! Opening microphone..."),
            AtvvEvent::AudioStart {
                sample_rate: sr,
                stream_id,
                ..
            } => {
                sample_rate = sr;
                pcm_samples.clear();
                frame_count = 0;
                println!(">> Recording started ({sample_rate}Hz, stream_id={stream_id})...");
            }
            AtvvEvent::AudioFrame { samples, .. } => {
                frame_count += 1;
                pcm_samples.extend_from_slice(&samples);
            }
            AtvvEvent::AudioStop { reason } => {
                println!(">> Recording stopped (reason={reason:?})");
                if !pcm_samples.is_empty() {
                    write_wav(&output, sample_rate, &pcm_samples)?;
                    let duration_s = pcm_samples.len() as f64 / sample_rate as f64;
                    let peak = pcm_samples
                        .iter()
                        .map(|s| s.unsigned_abs())
                        .max()
                        .unwrap_or(0);
                    let rms = (pcm_samples
                        .iter()
                        .map(|&s| (s as f64) * (s as f64))
                        .sum::<f64>()
                        / pcm_samples.len() as f64)
                        .sqrt();
                    println!(
                        "Saved {} | duration={:.2}s | frames={} | peak={}/32768 | rms={:.1}",
                        output.display(),
                        duration_s,
                        frame_count,
                        peak,
                        rms
                    );
                    if once {
                        break;
                    }
                }
            }
            AtvvEvent::MicOpenError { error_code } => {
                println!("!! MIC_OPEN_ERROR: {error_code:?}");
            }
            _ => {}
        }
    }

    Ok(())
}

fn write_wav(path: &PathBuf, sample_rate: u32, samples: &[i16]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for &s in samples {
        writer.write_sample(s)?;
    }
    writer.finalize()?;
    Ok(())
}

fn cmd_keys(device: Option<PathBuf>, grab: bool) -> Result<()> {
    let path = match device {
        Some(p) => p,
        None => discover_bluetooth_inputs()
            .into_iter()
            .next()
            .map(|d| d.path)
            .ok_or_else(|| {
                anyhow!("no readable Bluetooth evdev device found; pass --device /dev/input/eventXX")
            })?,
    };

    let mut dev = open_device(&path, grab)?;
    println!(
        "Listening on {} ({}) | grab={}. Press buttons (Ctrl+C to exit)...",
        dev.name().unwrap_or("Unknown"),
        path.display(),
        grab
    );

    loop {
        for ev in dev.fetch_events()? {
            if let evdev::EventSummary::Key(_, key, value) = ev.destructure() {
                let state = match value {
                    0 => "UP    ",
                    1 => "DOWN  ",
                    2 => "REPEAT",
                    _ => "OTHER ",
                };
                let norm = map_evdev_key(key);
                println!("  [{state}] {norm:<18} (raw={key:?}, code={})", key.code());
            }
        }
    }
}

async fn cmd_run(config_path: Option<PathBuf>, no_mic: bool, no_grab: bool) -> Result<()> {
    let path = match config_path {
        Some(p) => p,
        None => AppConfig::default_path()?,
    };
    let mut cfg = AppConfig::load_or_create(&path)?;
    if no_mic {
        cfg.audio.enable_virtual_mic = false;
    }
    if no_grab {
        cfg.device.grab_input = false;
    }

    println!("Config: {}", path.display());
    println!(
        "Active Profile: {} | Virtual Mic: {} | Grab Input: {}",
        cfg.active_profile,
        if cfg.audio.enable_virtual_mic {
            &cfg.audio.virtual_mic_name
        } else {
            "disabled"
        },
        cfg.device.grab_input
    );

    let session = start_linux_engine(cfg).await?;
    let mut events = session.handle.subscribe();

    println!("SolaKey core engine running! Press Ctrl+C to stop.\n");

    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);

    loop {
        tokio::select! {
            _ = &mut ctrl_c => {
                println!("\nShutting down SolaKey...");
                session.shutdown().await;
                break;
            }
            Ok(ev) = events.recv() => {
                match ev {
                    EngineEvent::RemoteConnected(info) => {
                        println!("[REMOTE] Connected: {} ({}) battery={:?}%", info.name, info.id, info.battery);
                    }
                    EngineEvent::RemoteDisconnected => {
                        println!("[REMOTE] Disconnected (waiting for wake/reconnect...)");
                    }
                    EngineEvent::InputConnected { name, path } => {
                        println!("[INPUT ] Connected: {name} ({path})");
                    }
                    EngineEvent::InputDisconnected => {
                        println!("[INPUT ] Disconnected (waiting for wake/reconnect...)");
                    }
                    EngineEvent::BatteryUpdated(bat) => {
                        println!("[REMOTE] Battery updated: {bat}%");
                    }
                    EngineEvent::ButtonActivity { button, pressed } => {
                        if pressed {
                            println!("[BTN   ] {button} down");
                        }
                    }
                    EngineEvent::ActionTriggered { button, description } => {
                        println!("[REMAP ] {button} -> {description}");
                    }
                    EngineEvent::ProfileChanged(name) => {
                        println!("[PROF  ] Active profile -> {name}");
                    }
                    EngineEvent::MicStateChanged { active } => {
                        println!("[MIC   ] {}", if active { "ACTIVE (streaming to PipeWire)" } else { "IDLE (silence)" });
                    }
                    EngineEvent::TranscriptionCompleted(text) => {
                        println!("[ASR   ] Committed: \"{text}\"");
                    }
                    EngineEvent::Error(msg) => {
                        eprintln!("[ERROR ] {msg}");
                    }
                    _ => {}
                }
            }
        }
    }

    Ok(())
}
