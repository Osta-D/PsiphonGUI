# Maintainer: PsiphonGUI contributors
pkgname=psiphongui
pkgver=0.3.0
pkgrel=1
pkgdesc="Unofficial Psiphon GUI for Linux (Tauri wrapper around psiphon-tunnel-core)"
arch=('x86_64')
url="https://github.com/Osta-D/PsiphonGUI"
license=('GPL-3.0-only')
depends=('webkit2gtk-4.1' 'gtk3' 'libappindicator-gtk3' 'librsvg' 'openssl')
makedepends=('rust' 'nodejs' 'npm' 'curl' 'base-devel')
options=('!strip' '!debug')
source=()
sha256sums=()

build() {
  cd "$startdir"
  # Download the official Psiphon core (embedded at build time)
  bash scripts/fetch-core.sh
  npm install --no-audit --no-fund
  npx tauri build --no-bundle
}

package() {
  cd "$startdir"
  install -Dm755 "src-tauri/target/release/psiphon-linux" \
    "$pkgdir/usr/bin/psiphongui"
  install -Dm644 "psiphongui.desktop" \
    "$pkgdir/usr/share/applications/psiphongui.desktop"
  install -Dm644 "src-tauri/icons/icon.png" \
    "$pkgdir/usr/share/icons/hicolor/512x512/apps/psiphongui.png"
  install -Dm644 "LICENSE" \
    "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
}
