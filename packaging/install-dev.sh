#!/usr/bin/env bash
# Installs the daemon + sing-box from a source checkout without building a .deb.
# Usage: ./packaging/install-dev.sh   (prompts for sudo)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

./packaging/fetch-singbox.sh
cargo build --release -p v2tunneld
DAEMON="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/v2tunneld"

sudo install -d -m 0755 /usr/lib/v2tunnel
sudo install -m 0755 "$DAEMON" /usr/lib/v2tunnel/v2tunneld
sudo install -m 0755 vendor/sing-box /usr/lib/v2tunnel/sing-box
sudo install -m 0644 packaging/v2tunneld.service /usr/lib/systemd/system/v2tunneld.service
sudo env SUDO_USER="$USER" sh packaging/postinst.sh

echo
systemctl --no-pager --lines=3 status v2tunneld.service || true
