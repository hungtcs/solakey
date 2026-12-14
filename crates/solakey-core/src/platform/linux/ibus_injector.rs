//! Linux GNOME Wayland native IBus text injector (`ibus-engine-solakey`).
//!
//! Commits UTF-8 text via standard IBus `commit_text()` without touching the clipboard,
//! automatically switching from and returning to the user's active IBus engine (e.g. `rime`).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use tracing::info;

use crate::traits::TextInjector;

pub struct IbusTextInjector {
    sock_path: PathBuf,
    child: Mutex<Option<Child>>,
}

impl IbusTextInjector {
    /// Ensure `ibus-engine-solakey` is running (spawning it if the socket isn't live yet).
    pub fn start_or_connect() -> Result<Self> {
        let runtime_dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
        let sock_path = PathBuf::from(runtime_dir).join("solakey-ibus.sock");

        let mut child_opt = None;
        if UnixStream::connect(&sock_path).is_err() {
            // First try letting ibus-daemon spawn the registered `solakey` component natively
            let prev = Command::new("ibus")
                .arg("engine")
                .output()
                .ok()
                .and_then(|o| {
                    if o.status.success() {
                        Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
                    } else {
                        None
                    }
                });
            let _ = Command::new("ibus").args(["engine", "solakey"]).status();

            let mut ready = false;
            for _ in 0..25 {
                if UnixStream::connect(&sock_path).is_ok() {
                    ready = true;
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            if let Some(p) = prev {
                if !p.is_empty() && p != "solakey" {
                    let _ = Command::new("ibus").args(["engine", &p]).status();
                }
            }

            if !ready {
                let helper = locate_ibus_helper()?;
                info!("Starting IBus engine helper directly: {}", helper.display());
                let child = Command::new(&helper)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::inherit())
                    .spawn()
                    .with_context(|| format!("failed to spawn {}", helper.display()))?;
                child_opt = Some(child);

                for _ in 0..40 {
                    if UnixStream::connect(&sock_path).is_ok() {
                        ready = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                if !ready {
                    return Err(anyhow!(
                        "ibus-engine-solakey did not become ready at {}",
                        sock_path.display()
                    ));
                }
            }
        }

        Ok(Self {
            sock_path,
            child: Mutex::new(child_opt),
        })
    }

    fn send_json_cmd(&self, payload: &str) -> Result<()> {
        let mut stream = UnixStream::connect(&self.sock_path).with_context(|| {
            format!(
                "failed to connect to ibus-engine-solakey socket {}",
                self.sock_path.display()
            )
        })?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(payload.as_bytes())?;
        stream.write_all(b"\n")?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        Ok(())
    }
}

impl TextInjector for IbusTextInjector {
    fn commit_text(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return self.clear_preedit();
        }
        let escaped = escape_json_str(text);
        let json = format!(r#"{{"op":"commit","text":"{escaped}"}}"#);
        self.send_json_cmd(&json)?;
        // Wait briefly so ibus-engine-solakey finishes commit + restore before caller exits
        thread::sleep(Duration::from_millis(80));
        Ok(())
    }

    fn update_preedit(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let escaped = escape_json_str(text);
        let json = format!(r#"{{"op":"preedit","text":"{escaped}"}}"#);
        self.send_json_cmd(&json)
    }

    fn commit_segment(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let escaped = escape_json_str(text);
        let json = format!(r#"{{"op":"commit_keep","text":"{escaped}"}}"#);
        self.send_json_cmd(&json)
    }

    fn clear_preedit(&self) -> Result<()> {
        self.send_json_cmd(r#"{"op":"clear"}"#)
    }
}

impl Drop for IbusTextInjector {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

fn locate_ibus_helper() -> Result<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ibus-engine-solakey"));
        }
    }
    candidates.push(PathBuf::from("assets/ibus/ibus-engine-solakey"));
    candidates.push(PathBuf::from("/usr/libexec/ibus-engine-solakey"));
    candidates.push(PathBuf::from("/usr/bin/ibus-engine-solakey"));
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local/libexec/ibus-engine-solakey"));
        candidates.push(home.join(".local/bin/ibus-engine-solakey"));
    }

    for p in &candidates {
        if p.exists() {
            return Ok(p.clone());
        }
    }
    Err(anyhow!(
        "ibus-engine-solakey helper not found (checked: {:?})",
        candidates
    ))
}

fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}
