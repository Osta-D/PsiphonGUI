<p align="center">
  <img src="docs/assets/banner.png" alt="PsiphonGUI banner" width="100%">
</p>

<h1 align="center">PsiphonGUI</h1>

<p align="center">
  Unofficial Psiphon GUI for Linux — Tauri app with system proxy and TUN mode,
  powered by the official <a href="https://github.com/Psiphon-Labs/psiphon-tunnel-core">psiphon-tunnel-core</a>.
</p>

<p align="center">
  <a href="https://github.com/Osta-D/PsiphonGUI/actions/workflows/build.yml"><img src="https://github.com/Osta-D/PsiphonGUI/actions/workflows/build.yml/badge.svg" alt="Build status"></a>
  <a href="https://github.com/Osta-D/PsiphonGUI/releases/latest"><img src="https://img.shields.io/github/v/release/Osta-D/PsiphonGUI" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="License GPL-3.0"></a>
  <img src="https://img.shields.io/badge/platform-Linux-lightgrey" alt="Platform Linux">
  <img src="https://img.shields.io/badge/built%20with-Tauri%20%2B%20Rust-orange" alt="Built with Tauri and Rust">
</p>

<p align="center">
  <img src="docs/assets/screenshot.png" alt="PsiphonGUI main screen (UI mockup)" width="300">
</p>

## ✨ Features

- 🌐 **TUN mode (system-wide)** — route all traffic through the tunnel, including browsers and WebRTC
- 🖥️ **System proxy** — automatic KDE/GNOME proxy setup with restore on disconnect
- 🚩 **Region selection** — Fastest Region or pick a country, with flags and the real connected region shown
- 📊 **Usage stats** — connection duration, upload/download totals and live speeds
- 📜 **Logs** — live core notices with red error highlighting and "Copy errors only"
- 📦 **Bundled official core** — works out of the box, with an option to import your own core binary
- 🔔 **System tray** — minimize to tray, quick show/quit

## ⬇️ Download

Grab the latest build for your distribution from the
[latest release](https://github.com/Osta-D/PsiphonGUI/releases/latest):

| Distribution | Package |
| --- | --- |
| Arch Linux | `.pkg.tar.zst` |
| Debian / Ubuntu | `.deb` |
| Fedora / RHEL | `.rpm` |
| Any Linux (x86_64) | raw binary `PsiphonGUI-*-x86_64` |

## 🚀 Install

**Arch Linux**

```bash
sudo pacman -U psiphongui-*-x86_64.pkg.tar.zst
```

**Debian / Ubuntu**

```bash
sudo apt install ./Psiphon_*_amd64.deb
```

**Fedora**

```bash
sudo dnf install ./Psiphon-*.x86_64.rpm
```

**Raw binary**

```bash
chmod +x PsiphonGUI-*-x86_64
./PsiphonGUI-*-x86_64
```

Runtime dependencies: `webkit2gtk-4.1` and a tray indicator library
(`libappindicator-gtk3` or equivalent). TUN mode asks for your password via
`pkexec` when connecting, because creating the TUN interface and routes
requires root.

## 🛠️ Build from source

```bash
# Arch prerequisites
sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl \
  appmenu-gtk-module libappindicator-gtk3 librsvg rust nodejs npm

git clone https://github.com/Osta-D/PsiphonGUI.git
cd PsiphonGUI
bash scripts/fetch-core.sh   # downloads the official core for embedding
npm install
npm run tauri build
```

## ⚙️ How it works

PsiphonGUI is a Tauri v2 (Rust + web frontend) wrapper around the official
Psiphon tunnel core, which runs as a separate process. The app generates the
core configuration, parses its JSON notices for status, region and traffic
stats, and manages the system proxy or TUN routing.

It uses the public/community Psiphon network configuration: the server list
is hosted and signed by Psiphon and verified by the core before use, while
the channel/sponsor IDs are placeholders. You connect to official Psiphon
servers, but this is not an official Psiphon client.

In TUN mode the app creates a `psiphon0` interface, policy-routes traffic
into the tunnel while the core's own sockets bypass it via the physical
interface, and restores routes and DNS on disconnect.

## 🙏 Credits

- [Psiphon Labs](https://github.com/Psiphon-Labs/psiphon-tunnel-core) for the
  official tunnel core
- [Tauri](https://tauri.app) for the app framework

## 📄 License

GPL-3.0 — see [LICENSE](LICENSE). The bundled Psiphon core is © Psiphon Inc.
and distributed under GPL-3.0.
