//! GNOME Wayland IBus input-source detection and one-click registration helper.
//!
//! Installing `solakey.xml` into `/usr/share/ibus/component/` registers the engine with
//! `ibus-daemon`, but GNOME Shell only routes Wayland `commit_text()` through IBus engines
//! listed in the user's `org.gnome.desktop.input-sources` `sources` gsettings key.

use std::process::Command;

use anyhow::{Context, Result, anyhow};
use tracing::info;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IbusSetupStatus {
    /// Already registered in GNOME input sources.
    Ready,
    /// `solakey` IBus component exists, but is not yet added to GNOME `input-sources`.
    NeedsGnomeSource,
    /// `/usr/share/ibus/component/solakey.xml` is not installed yet (dev/uninstalled state).
    ComponentMissing,
    /// Not running GNOME / `gsettings` unavailable.
    NotApplicable,
}

/// Inspect whether SolaKey's IBus engine is ready for GNOME Wayland text commitment.
pub fn check_ibus_setup() -> IbusSetupStatus {
    let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.input-sources", "sources"])
        .output()
    else {
        return IbusSetupStatus::NotApplicable;
    };

    if !out.status.success() {
        return IbusSetupStatus::NotApplicable;
    }

    let current = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let component_installed =
        std::path::Path::new("/usr/share/ibus/component/solakey.xml").exists();

    if current.contains("'solakey'") {
        return IbusSetupStatus::Ready;
    }

    if !component_installed {
        return IbusSetupStatus::ComponentMissing;
    }

    IbusSetupStatus::NeedsGnomeSource
}

/// Safely append `('ibus', 'solakey')` to `org.gnome.desktop.input-sources sources`
/// without disturbing the user's existing input methods (e.g. Rime / US keyboard).
pub fn enable_gnome_ibus_source() -> Result<()> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.input-sources", "sources"])
        .output()
        .context("failed to run gsettings")?;

    if !out.status.success() {
        return Err(anyhow!(
            "gsettings get failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let current = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if current.contains("'solakey'") {
        return Ok(());
    }

    let updated = append_solakey_source(&current)?;

    let set = Command::new("gsettings")
        .args(["set", "org.gnome.desktop.input-sources", "sources", &updated])
        .output()
        .context("failed to run gsettings set")?;

    if !set.status.success() {
        return Err(anyhow!(
            "gsettings set failed: {}",
            String::from_utf8_lossy(&set.stderr).trim()
        ));
    }

    info!("Added ('ibus', 'solakey') to org.gnome.desktop.input-sources");
    Ok(())
}

fn append_solakey_source(current: &str) -> Result<String> {
    let trimmed = current.trim();
    if trimmed.is_empty() || trimmed == "[]" || trimmed == "@a(ss) []" {
        return Ok("[('ibus', 'solakey')]".to_string());
    }
    if let Some(prefix) = trimmed.strip_suffix(']') {
        if prefix.starts_with('[') {
            return Ok(format!("{prefix}, ('ibus', 'solakey')]"));
        }
    }
    Err(anyhow!("unexpected gsettings sources format: {trimmed}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_to_existing_gnome_sources() {
        let out = append_solakey_source("[('ibus', 'rime'), ('xkb', 'us')]").unwrap();
        assert_eq!(out, "[('ibus', 'rime'), ('xkb', 'us'), ('ibus', 'solakey')]");
    }

    #[test]
    fn handles_empty_gnome_sources() {
        assert_eq!(
            append_solakey_source("@a(ss) []").unwrap(),
            "[('ibus', 'solakey')]"
        );
        assert_eq!(append_solakey_source("[]").unwrap(), "[('ibus', 'solakey')]");
    }
}
