#!/bin/sh
set -e

getent group v2tunnel >/dev/null || groupadd --system v2tunnel

# Grant the installing user access to the service socket.
INSTALLER="${SUDO_USER:-}"
if [ -z "$INSTALLER" ] && [ -n "${PKEXEC_UID:-}" ]; then
  INSTALLER="$(getent passwd "$PKEXEC_UID" | cut -d: -f1)"
fi
if [ -n "$INSTALLER" ] && [ "$INSTALLER" != "root" ]; then
  usermod -aG v2tunnel "$INSTALLER" || true
  echo "Added $INSTALLER to the v2tunnel group (log out and back in to apply)."
fi

if [ -d /run/systemd/system ]; then
  systemctl daemon-reload
  systemctl enable v2tunneld.service >/dev/null 2>&1 || true
  systemctl restart v2tunneld.service || true
fi
