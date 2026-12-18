# PsiphonGUI

An unofficial Linux desktop UI for [Psiphon](https://psiphon.ca/), built with
Tauri v2 (Rust backend + vanilla HTML/CSS/JS frontend). It wraps the official
`psiphon-tunnel-core` ConsoleClient and uses the public/community Psiphon
network config. The interface is modeled on the Psiphon Android app.

> **Disclaimer:** This is not an official Psiphon product. The tunnel core is
> the official open-source binary from Psiphon Labs; the GUI and the network
> config used here are unofficial.

## Features

- One-click connect/disconnect with live status
- Fastest Region or manual egress country selection (26 regions)
- Actual connected country shown with flag, even on Fastest Region
- Usage stats: session duration, uploaded/downloaded totals, live up/down speed
- Live core logs panel (copy / clear)
- System proxy integration (KDE + GNOME + session environment), restored on
  disconnect
- TUN mode (system-wide): routes all traffic through the tunnel, including
  apps that ignore proxy settings and browser WebRTC
- Local proxies: SOCKS5 on `127.0.0.1:11081`, HTTP on `127.0.0.1:18081`
- Bundled official core binary (embedded at build time), with an
  "Import core" option in Settings to use your own core build
- System tray icon; closing the window hides it to the tray

## How it works

The app generates a core config in its data directory
(`~/.local/share/ir.psiphon.linux/psiphon.config`) and launches the official
`psiphon-tunnel-core` as a child process. The core downloads the signed
server list from Psiphon's infrastructure and verifies it with the public key
in the config, so servers are never entered manually. Selecting a country
sets `EgressRegion` in the config; "Fastest Region" leaves it unset. Region
changes apply on the next connection.

When "System proxy" is enabled, the KDE/GNOME proxy settings are applied only
after the tunnel is up, and the previous values are restored on disconnect or
exit.

### TUN mode

With "TUN mode" enabled in Settings, connecting asks for administrator
access via `pkexec` (creating a TUN interface and changing routes requires
root). A small helper creates the `psiphon0` interface, installs policy
routing so all traffic goes through the tunnel while the core's own
connection bypasses it, points DNS into the tunnel, and blocks non-local
IPv6 to prevent leaks. On disconnect everything is torn down and the
previous routing/DNS state is restored. If the app ever exits without
cleaning up, a "Clean up leftover TUN state" button appears in Settings on
the next start.

Manual recovery, if networking is ever left in a bad state:

```bash
sudo ip rule del priority 101
sudo ip rule del priority 100
sudo ip route flush table 18081
sudo ip link del psiphon0
sudo resolvectl revert psiphon0 2>/dev/null; sudo systemctl restart NetworkManager
```

## Download

Prebuilt packages (raw binary, `.deb`, `.rpm`, Arch `.pkg.tar.zst`) are
attached to each [GitHub Release](../../releases).

## Build from source

Prerequisites:

- Rust (stable), Node.js + npm
- Tauri system libraries:
  - Debian/Ubuntu: `libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev`
  - Arch: `webkit2gtk-4.1 base-devel curl wget file openssl appmenu-gtk-module libappindicator-gtk3 librsvg`
  - Fedora: `webkit2gtk4.1-devel openssl-devel curl wget file libappindicator-gtk3-devel librsvg2-devel`

```bash
# 1) Download the official Psiphon core (embedded into the app at build time)
./scripts/fetch-core.sh

# 2) Install the Tauri CLI
npm install

# 3) Run in development mode
npm run tauri dev

# or build release packages (.deb / .rpm / AppImage)
npm run tauri build
```

On Arch Linux you can also build a native package with the included
`PKGBUILD`:

```bash
makepkg -si
```

## Project layout

```
src/            Vanilla frontend (HTML/CSS/JS), no bundler
src-tauri/      Rust backend + Tauri v2 configuration
scripts/        fetch-core.sh — downloads the official core binary
PKGBUILD        Arch Linux package recipe
.github/        CI: builds binary, .deb, .rpm and Arch packages
```

Opening `src/index.html` in a plain browser previews the UI with simulated
core notices.

## License

This project is licensed under the GNU General Public License v3.0 — see
[LICENSE](LICENSE).

The Psiphon tunnel core (`psiphon-tunnel-core`) is developed by
[Psiphon Labs](https://github.com/Psiphon-Labs/psiphon-tunnel-core) and is
also licensed under GPL-3.0. It is downloaded at build time from the official
[psiphon-tunnel-core-binaries](https://github.com/Psiphon-Labs/psiphon-tunnel-core-binaries)
repository and is not redistributed in this source tree.
