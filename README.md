<p align="center">
  <img src="docs/social-preview.png" alt="SolaKey" width="760" />
</p>

<p align="center">
  <b>简体中文</b> | <a href="README.en.md">English</a>
</p>

# SolaKey

将 Google TV / Chromecast 蓝牙语音遥控器（如 **G9N9N** / ATVV）改造为原生的 **Linux Wayland (GNOME)** Vibe Coding 生产力控制器、PipeWire 虚拟麦克风与本地离线语音输入工具。

## 核心特性

- **原生 GNOME / libadwaita 界面（`solakey-gtk`）**
  - **设备卡片概览**：实时展示遥控器连接状态、电量、当前方案、虚拟麦克风状态与矢量缩略图。
  - **可视化按键映射台**：纯矢量绘制 G9N9N 遥控器，四周分布按键卡片与动态指示连线，支持悬浮/实时按键高亮及 `AdwDialog` 弹窗编辑。
  - **丰富的映射动作**：支持组合键录制（完整支持 `Enter`、`Space`、修饰键等）、按住连发（未配置长按时自动触发键盘式重复）、长按独立动作、启动桌面应用、执行 Shell 命令、多套自定义方案（新建 / 重命名 / 复制 / 删除 / 恢复默认）。
  - **后台常驻体验**：切换方案轻量桌面通知、顶部栏 SNI 托盘图标、关闭窗口静默驻留后台、支持开机自启（`--minimized`）与 `AdwPreferencesDialog` 偏好设置。
- **原生 PipeWire 虚拟麦克风**
  - 通过 BlueZ BLE 直接解码 Google ATVV v1.0 / v0.4 IMA-ADPCM 语音流，输出到系统级持久虚拟麦克风 `SolaKey Remote Mic`（`Audio/Source`，16kHz 单声道），支持按住开麦与切换开麦。
- **本地离线流式语音输入 + 原生 IBus 上屏**
  - 内置 `sherpa-onnx` **SenseVoice-Small (int8)** 本地离线语音识别（CPU 推理，5 秒语音约 130ms，支持中英混输与自动标点）。
  - 通过标准 GNOME **IBus** 协议在光标处实时显示下划线流式预览（`preedit`），松开后原子上屏（`commit_text`），**零剪贴板污染**，上屏完成后自动切回你原本的输入法（如 `ibus-rime`）。
  - 支持长语音自动分段上屏，以及可配置的**自动发送模式**：手动、始终自动发送（`Enter` 或自定义组合键）、或口令词触发（如句末说「发送」「回车」自动去除口令并提交）。
  - 内置**本地语音模型管理器**（首次启动自动横幅引导、支持自定义镜像地址、`axel`/`curl` 下载与热重载）和 **GNOME IBus 输入源一键启用**。
- **跨平台分层架构（`solakey-core`）**
  - 核心引擎、配置模型、按键状态机、音频解码管线与后端 trait（`KeyEmitter`、`VirtualMicSink`、`SpeechRecognizer`、`TextInjector`）完全平台无关。
  - Linux 后端隔离在 `platform::linux`（`bluer`、`evdev`、`uinput`、`pipewire`、`ibus`），方便未来扩展 macOS 或接入在线语音 API。

## 项目结构

```text
crates/
├── solakey-core/      # 平台无关核心引擎、配置、重映射状态机、ATVV/ADPCM、SenseVoice ASR、platform::linux
├── solakey-gtk/       # 原生 GTK4 + libadwaita 桌面客户端 (`solakey`)
└── solakey-probe/     # 命令行硬件探测、IBus 与 ASR 基准测试工具 (`solakey-probe`)
assets/
├── icons/             # 可缩放 SVG 应用图标
├── ibus/              # 轻量 IBus 引擎 (`ibus-engine-solakey`) 与组件描述 XML
└── io.github.hungtcs.SolaKey.desktop
packaging/
└── nfpm.yaml          # 基于 Go nFPM 的 .deb / .rpm / Arch .pkg.tar.zst 打包配置
udev/
└── 70-solakey.rules   # 非 root 用户的 uinput 与 Chromecast Remote uaccess 权限规则
```

## 安装方式

### 方式一：下载预编译安装包（GitHub Releases）

在 [Releases](https://github.com/hungtcs/solakey/releases) 页面下载对应发行版的安装包（由 GitHub Actions + **nFPM** 自动构建）：

- **Fedora / RHEL**：
  ```bash
  sudo dnf install ./solakey-*.rpm
  ```
- **Ubuntu / Debian**：
  ```bash
  sudo apt install ./solakey-*.deb
  ```
- **Arch Linux**：
  ```bash
  sudo pacman -U ./solakey-*.pkg.tar.zst
  ```

安装包会自动部署 `/usr/bin/solakey`、`/usr/libexec/ibus-engine-solakey`、`/usr/share/ibus/component/solakey.xml`、桌面入口、应用图标及 `/usr/lib/udev/rules.d/70-solakey.rules`，并自动刷新 udev 与 IBus 缓存。

### 方式二：从源码编译与本地安装

```bash
# 1. 运行测试与编译 Release 版本
cargo test --workspace
cargo build --release -p solakey-gtk

# 2. 一键本地安装（二进制、桌面入口、图标、udev 规则与 IBus 引擎）
./scripts/install-local.sh
```

## 首次使用语音输入引导

1. 在系统蓝牙设置中配对并连接你的 Google TV / Chromecast 遥控器。
2. 启动 **SolaKey**：
   - 若尚未下载离线语音模型，点击首页顶部横幅的 **「立即下载」**（或主菜单 **本地语音模型管理…**），一键下载 `SenseVoice-Small (int8)`（约 155MB）到 `~/.local/share/solakey/models/`。
   - 若尚未将 SolaKey 语音输入法加入 GNOME 输入源，点击首页横幅的 **「一键启用」**（或在 **偏好设置 → 系统集成** 中启用）。
3. 点击遥控器设备卡片，将任意按键绑定为 **「语音输入 (VoiceDictate)」**，按住说话即可在任意 Wayland 应用光标处实时流式上屏。

## 配置文件

- 配置文件路径：`~/.config/solakey/config.toml`
- 本地语音模型路径：`~/.local/share/solakey/models/`
- 开机自启文件：`~/.config/autostart/solakey.desktop`

## 开源协议

[MIT License](LICENSE)
