#!/usr/bin/env bash
# Downloads the pinned sing-box release into vendor/sing-box and verifies it.
set -euo pipefail

VERSION="1.14.6"
declare -A SHA256=(
  [amd64]="273e16c1c7881bee94d71e2e38f5bbb5e14971995fd8dd4e145394bf6d23311b"
  [arm64]="7c38264607307de3d2d715f231833b329d84720da4cfd820400ff7ec7ca0d5ea"
)

case "$(uname -m)" in
  x86_64) ARCH=amd64 ;;
  aarch64 | arm64) ARCH=arm64 ;;
  *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;;
esac

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/vendor"
NAME="sing-box-$VERSION-linux-$ARCH"
URL="https://github.com/SagerNet/sing-box/releases/download/v$VERSION/$NAME.tar.gz"

if [[ -x "$DEST/sing-box" ]] && "$DEST/sing-box" version 2>/dev/null | grep -q "version $VERSION"; then
  echo "sing-box $VERSION already present"
  exit 0
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "Downloading $URL"
curl -fsSL -o "$TMP/sb.tar.gz" "$URL"
echo "${SHA256[$ARCH]}  $TMP/sb.tar.gz" | sha256sum -c --quiet -
tar -xzf "$TMP/sb.tar.gz" -C "$TMP"
mkdir -p "$DEST"
install -m 0755 "$TMP/$NAME/sing-box" "$DEST/sing-box"
"$DEST/sing-box" version | head -1
