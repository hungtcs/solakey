#!/usr/bin/env bash
set -euo pipefail

PURGE=false
if [[ "${1:-}" == "--purge" ]]; then
    PURGE=true
fi

echo "Stopping running SolaKey instance (if any)..."
pkill -x solakey 2>/dev/null || true

echo "Removing local user binary, desktop entry, icon, and autostart..."
rm -f "$HOME/.local/bin/solakey" \
      "$HOME/.local/share/applications/io.github.hungtcs.SolaKey.desktop" \
      "$HOME/.local/share/icons/hicolor/scalable/apps/io.github.hungtcs.SolaKey.svg" \
      "$HOME/.config/autostart/solakey.desktop"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$HOME/.local/share/applications" || true
fi

echo "Removing system udev rule and IBus voice dictation engine (requires sudo)..."
sudo rm -f /etc/udev/rules.d/70-solakey.rules \
           /usr/libexec/ibus-engine-solakey \
           /usr/share/ibus/component/solakey.xml

if command -v udevadm >/dev/null 2>&1; then
    sudo udevadm control --reload-rules || true
    sudo udevadm trigger --subsystem-match=input --subsystem-match=misc || true
fi
if command -v ibus >/dev/null 2>&1; then
    ibus write-cache || true
fi

if [[ "$PURGE" == "true" ]]; then
    echo "Purging user config and downloaded ASR models..."
    rm -rf "$HOME/.config/solakey" "$HOME/.local/share/solakey"
    echo "SolaKey completely uninstalled (including config & models)."
else
    echo "SolaKey local install removed."
    echo "Preserved ~/.config/solakey and ~/.local/share/solakey (pass --purge to remove them too)."
fi
