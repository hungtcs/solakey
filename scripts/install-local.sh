#!/usr/bin/env bash
set -euo pipefail

echo "Building SolaKey (release)..."
cargo build --release -p solakey-gtk

echo "Installing user binary, desktop entry, and icon..."
install -Dm755 target/release/solakey "$HOME/.local/bin/solakey"
install -Dm644 assets/io.github.hungtcs.SolaKey.desktop "$HOME/.local/share/applications/io.github.hungtcs.SolaKey.desktop"
sed -i "s|^Exec=solakey$|Exec=$HOME/.local/bin/solakey|" "$HOME/.local/share/applications/io.github.hungtcs.SolaKey.desktop"
install -Dm644 assets/icons/io.github.hungtcs.SolaKey.svg "$HOME/.local/share/icons/hicolor/scalable/apps/io.github.hungtcs.SolaKey.svg"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$HOME/.local/share/applications" || true
fi

echo "Installing system udev rule and IBus voice dictation engine (requires sudo)..."
sudo install -Dm644 udev/70-solakey.rules /etc/udev/rules.d/70-solakey.rules
sudo install -Dm755 assets/ibus/ibus-engine-solakey /usr/libexec/ibus-engine-solakey
sudo install -Dm644 assets/ibus/solakey.xml /usr/share/ibus/component/solakey.xml

if command -v udevadm >/dev/null 2>&1; then
    sudo udevadm control --reload-rules || true
    sudo udevadm trigger --subsystem-match=input --subsystem-match=misc || true
fi
if command -v ibus >/dev/null 2>&1; then
    ibus write-cache || true
fi

echo ""
echo "SolaKey installed successfully!"
echo "Launch SolaKey and click '一键启用' if prompted to add the GNOME IBus voice input source."
