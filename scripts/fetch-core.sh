#!/usr/bin/env bash
# Download the official Psiphon tunnel core (ConsoleClient) for Linux x86_64.
#
# The binary is placed in two locations:
#   1. src-tauri/resources/  — embedded into the app at build time
#   2. ~/.local/share/psiphon-linux/ — runtime fallback location
set -euo pipefail

URL="https://raw.githubusercontent.com/Psiphon-Labs/psiphon-tunnel-core-binaries/master/linux/psiphon-tunnel-core-x86_64"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(dirname "$SCRIPT_DIR")"
RESOURCE_DIR="$REPO_DIR/src-tauri/resources"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/psiphon-linux"

mkdir -p "$RESOURCE_DIR" "$DATA_DIR"
echo "Downloading official Psiphon core..."
curl -fL --retry 2 -o "$RESOURCE_DIR/psiphon-tunnel-core-x86_64.tmp" "$URL"
chmod +x "$RESOURCE_DIR/psiphon-tunnel-core-x86_64.tmp"
mv "$RESOURCE_DIR/psiphon-tunnel-core-x86_64.tmp" \
   "$RESOURCE_DIR/psiphon-tunnel-core-x86_64"
cp "$RESOURCE_DIR/psiphon-tunnel-core-x86_64" \
   "$DATA_DIR/psiphon-tunnel-core-x86_64"
chmod +x "$DATA_DIR/psiphon-tunnel-core-x86_64"
echo "Installed core to:"
echo "  $RESOURCE_DIR/psiphon-tunnel-core-x86_64"
echo "  $DATA_DIR/psiphon-tunnel-core-x86_64"
"$RESOURCE_DIR/psiphon-tunnel-core-x86_64" -v || true
