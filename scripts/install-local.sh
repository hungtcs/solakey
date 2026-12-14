#!/usr/bin/env bash
set -euo pipefail

echo "Building SolaKey (release)..."
cargo build --release -p solakey-gtk

install -Dm755 target/release/solakey "$HOME/.local/bin/solakey"
install -Dm644 assets/io.github.hungtcs.SolaKey.desktop "$HOME/.local/share/applications/io.github.hungtcs.SolaKey.desktop"
install -Dm644 assets/icons/io.github.hungtcs.SolaKey.svg "$HOME/.local/share/icons/hicolor/scalable/apps/io.github.hungtcs.SolaKey.svg"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$HOME/.local/share/applications" || true
fi

echo "Installed to ~/.local/bin/solakey and registered desktop entry + icon."
echo "Make sure udev rule is installed: sudo install -Dm644 udev/70-solakey.rules /etc/udev/rules.d/70-solakey.rules"
