<p align="center">
  <img src="docs/social-preview.png" alt="SolaKey" width="760" />
</p>

<p align="center">
  <a href="README.md">简体中文</a> | <b>English</b>
</p>

# SolaKey

Turn a Google TV / Chromecast Bluetooth voice remote (e.g., **G9N9N** / ATVV) into a native **Linux Wayland (GNOME)** Vibe Coding controller, PipeWire virtual microphone, and offline voice dictation input tool.

## Features

- **Interactive GNOME / libadwaita UI (`solakey-gtk`)**
  - Device card overview with battery, connection status, and vector remote thumbnail.
  - Centered pure-vector G9N9N remote with dynamic callout connector lines, hover/press highlighting, and modal `AdwDialog` button editor.
  - Built-in shortcut recorder (supports `Enter`, `Space`, modifiers, etc.), keyboard-style key auto-repeat, desktop app launcher picker, shell commands, and custom Profiles (create / rename / duplicate / delete / restore defaults).
  - Transient desktop notifications on profile switch, SNI system tray icon, hide-to-background on window close, one-click autostart (`--minimized`), and `AdwPreferencesDialog`.
- **Native PipeWire Virtual Microphone**
  - Decodes Google ATVV v1.0 / v0.4 IMA-ADPCM audio over BlueZ BLE directly into a persistent `SolaKey Remote Mic` (`Audio/Source`, 16kHz mono).
- **Offline Streaming Voice Dictation + Native IBus Commit**
  - Local `sherpa-onnx` **SenseVoice-Small (int8)** recognition (~130ms for 5s speech on CPU, mixed Chinese/English + punctuation).
  - Live underlined IBus `preedit` streaming preview at the cursor, atomic `commit_text()` with zero clipboard pollution, and automatic restore back to your active IBus engine (e.g., `ibus-rime`).
  - Configurable post-dictation submission: **Manual**, **Auto-submit (`Enter` / custom combo)**, or **Voice keyword suffix** (e.g. say "发送" / "回车").
  - Built-in **Model Manager** dialog (first-run banner, custom mirror URL, `axel`/`curl` download, hot-reload) and one-click **GNOME IBus input-source setup**.
- **Clean Cross-Platform Core Architecture (`solakey-core`)**
  - Platform-agnostic domain models, remapping state machine, audio pipeline, and backend traits (`KeyEmitter`, `VirtualMicSink`, `SpeechRecognizer`, `TextInjector`).
  - Linux backends isolated under `platform::linux` (`bluer`, `evdev`, `uinput`, `pipewire`, `ibus`), ready for future macOS or cloud ASR extensions.

## Architecture

```text
crates/
├── solakey-core/      # Platform-agnostic engine, config, remapper, ATVV/ADPCM, SenseVoice ASR, platform::linux
├── solakey-gtk/       # Native GTK4 + libadwaita desktop app (`solakey`)
└── solakey-probe/     # CLI hardware probe & benchmark tool (`solakey-probe`)
assets/
├── icons/             # Scalable SVG app icon
├── ibus/              # Minimal IBus engine (`ibus-engine-solakey`) + component XML
└── io.github.hungtcs.SolaKey.desktop
packaging/
└── nfpm.yaml          # Go nFPM packaging for .deb, .rpm, and Arch .pkg.tar.zst
udev/
└── 70-solakey.rules   # Non-root uaccess permissions for uinput & Chromecast Remote
```

## Installation

### Prebuilt Packages (GitHub Releases)

Tagging `v*` triggers `.github/workflows/release.yml` using **nFPM** to build and attach:
- **Fedora / RHEL**: `solakey-*.rpm` (`sudo dnf install ./solakey-*.rpm`)
- **Ubuntu / Debian**: `solakey-*.deb` (`sudo apt install ./solakey-*.deb`)
- **Arch Linux**: `solakey-*.pkg.tar.zst` (`sudo pacman -U ./solakey-*.pkg.tar.zst`)

Packages automatically install `/usr/bin/solakey`, `/usr/libexec/ibus-engine-solakey`, `/usr/share/ibus/component/solakey.xml`, the desktop entry, SVG icon, and `/usr/lib/udev/rules.d/70-solakey.rules`, then reload udev and IBus caches.

### Build from Source

```bash
cargo test --workspace
cargo build --release -p solakey-gtk
./scripts/install-local.sh
```

## License

[MIT License](LICENSE)
