# V2Tunnel

A Linux desktop app that tunnels **all system traffic** through v2ray servers,
using [sing-box](https://github.com/SagerNet/sing-box) in TUN mode. Apps need no
proxy settings: TCP, UDP and DNS all go through the tunnel.

<p align="center">
  <img src="docs/screenshots/off.png" width="280" alt="Main window while disconnected: OFF, all-time traffic, and the selected location">
  &nbsp;&nbsp;
  <img src="docs/screenshots/on.png" width="280" alt="Main window while connected: ON, live speeds, this connection, and the current location">
</p>

## Features

- **System-wide tunnel**: a TUN interface (`v2t0`) with strict routing, so no
  traffic or DNS bypasses the tunnel unless you allow it.
- **Protocols**: VLESS (including Reality and XTLS Vision), VMess, Trojan,
  Shadowsocks (including 2022 ciphers) and Hysteria2.
- **Transports**: TCP, WebSocket (with early data), gRPC, HTTP/2 and
  HTTPUpgrade, with TLS, uTLS fingerprints and Reality.
- **Import**: paste share links (`vless://`, `vmess://`, `trojan://`, `ss://`,
  `hysteria2://`, `hy2://`) or a subscription URL (plain or base64). Importing
  the same URL again refreshes its servers. Each subscription group also has an **Update** button.
- **Proxy Settings**: save several upstream HTTP proxies (with optional
  username and password), then pick, edit or remove them. The v2ray connection
  is dialed through the selected proxy, for networks that only allow traffic
  through a proxy.
- **Locations**: servers grouped by subscription, with three tests, a
  "Reachable only" filter, and sorting by ping, real delay, speed, name or
  import order:
  - **Ping**: TCP connect time to the server. It is fast, but it only shows
    that the port is open.
  - **Real delay**: an HTTP request sent *through* each server (and through the
    HTTP proxy, if one is selected). It shows whether the server really carries
    traffic.
  - **Speed**: a download through each listed server, one at a time. You can
    stop it partway.
- **Firewall (kill switch)**: if the tunnel drops, all traffic is blocked
  until it reconnects or you disconnect. The tunnel retries automatically.
- **Live status**: public IP, connection time, and download/upload speed.
- **Traffic**: this connection and all-time upload and download on the main window.
  Live flows are in **Preferences → Connections**. A total cap is set in Preferences
  (`0` means no cap).
  At a cap the app warns. With **Freeze connection** on, send and receive stop
  until you raise the cap, turn freeze off, or reset usage.
- **Desktop integration**: tray icon (connect/disconnect, show, quit),
  start on login, auto-connect to the last location, and live logs.

Not supported: XHTTP and mKCP transports, Shadowsocks plugins, and other
proxy formats such as Clash YAML subscriptions.

## How it works

```
 V2Tunnel GUI (your user) ──/run/v2tunnel.sock──> v2tunneld (root, systemd)
                                                    │ generates config, runs
                                                    ▼
          all apps ──> v2t0 (TUN) ──> sing-box ──> [HTTP proxy] ──> v2ray server
```

- `src-tauri/` + `ui/`: the GUI (Tauri 2 + React). It runs as your user and
  stores profiles and settings in `~/.config/v2tunnel/`.
- `crates/v2tunneld/`: the root daemon. It builds the sing-box config from the
  selected profile and settings, runs and supervises sing-box, measures
  latency, and manages the kill switch and traffic caps. Only root and members of the
  `v2tunnel` group can open its socket.
- `crates/v2t-core/`: share-link parsing, sing-box config generation, and the
  messages exchanged between the GUI and the daemon.
- `packaging/`: systemd unit, package scripts, and the pinned sing-box download.

## Build

Requirements: Ubuntu 24.04 or similar, Rust (via [rustup](https://rustup.rs)),
Node.js 20+ with [pnpm](https://pnpm.io), and these system packages:

```bash
sudo apt install build-essential curl file nftables \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev
```

Build the `.deb`, which contains the GUI, the daemon, sing-box and the systemd unit:

```bash
pnpm --dir ui install
pnpm --dir ui tauri build
```

The result is `target/release/bundle/deb/V2Tunnel_<version>_amd64.deb`. The build
downloads the pinned sing-box release into `vendor/` and checks its SHA256 hash.

## Install

```bash
sudo apt install ./target/release/bundle/deb/V2Tunnel_0.1.2_amd64.deb
```

The installer:

- installs `/usr/bin/v2tunnel` (GUI), `/usr/lib/v2tunnel/v2tunneld` (daemon) and
  `/usr/lib/v2tunnel/sing-box`;
- creates the `v2tunnel` group and adds the user who ran `sudo` to it;
- enables and starts `v2tunneld.service`.

**Log out and back in once** after the first install, so your session picks
up the new group membership.

Upgrading works the same way: install the newer `.deb`. To remove the app,
run `sudo apt remove v2-tunnel`.

## Use

1. **Add servers**: click the location card on the main screen (or **+** in
   Locations). Paste share links, one per line, or enter a subscription URL.
2. **Pick a location**: the Locations list pings servers when it opens. Press
   **Real delay** (or **Speed**) to find servers that actually work, then sort
   by that column. Click a server to connect to it.
3. **Connect or disconnect**: press the big round button. The main screen shows
   the state, your public IP, uptime and current speeds.
4. **Use an HTTP proxy (optional)**: go to **Preferences → Proxy Settings**,
   click **+ Add HTTP proxy**, and enter its address, port and optional
   name/credentials. Select it in the list, or select **No proxy** to connect
   directly. Use **edit** or **×** to change or delete one. Changes apply on
   the next connect. Hysteria2 servers can't be used through an HTTP proxy,
   because they use QUIC (UDP).
5. **Kill switch (optional)**: **Preferences → Connection → Firewall**.

Closing the window keeps the app and tunnel running in the tray. Use the
tray menu's **Quit** to exit the GUI. The tunnel itself keeps running until
you disconnect.

## Configuration

### In the app (Preferences)

| Tab | Setting | Default |
|-----|---------|---------|
| General | Start on boot (starts minimized to the tray) | off |
| General | Auto-connect to the last location on startup | off |
| Connection | Firewall (kill switch) | off |
| Connection | Allow LAN traffic (keeps local devices reachable) | on |
| Connection | DNS server, resolved through the tunnel | `https://1.1.1.1/dns-query` |
| Connection | Traffic cap (total, in MB) and freeze connection | no cap, freeze off |
| Proxy Settings | Saved HTTP proxies and the active one | No proxy |

DNS accepts `https://host/path` (DNS over HTTPS), `tls://host` (DNS over TLS),
`tcp://host`, or a plain IP (UDP). Add `:port` for a custom port.

### Files

| Path | Contents |
|------|----------|
| `~/.config/v2tunnel/profiles.json` | Imported servers (mode 0600; contains credentials) |
| `~/.config/v2tunnel/settings.json` | Preferences and saved proxies (mode 0600) |
| `~/.config/autostart/v2tunnel.desktop` | Present when "Start on boot" is on |
| `/etc/v2tunnel/run/config.json` | sing-box config generated for the current connection |
| `/etc/v2tunnel/run/usage.json` | All-time upload and download counted by the daemon |

### Daemon environment variables

These are mainly useful for development. In production, set them with
`sudo systemctl edit v2tunneld`.

| Variable | Default |
|----------|---------|
| `V2T_SOCKET` | `/run/v2tunnel.sock` (the GUI reads it too) |
| `V2T_SINGBOX` | `/usr/lib/v2tunnel/sing-box` |
| `V2T_STATE_DIR` | `/etc/v2tunnel/run` |
| `V2T_GROUP` | `v2tunnel` |

## Troubleshooting

**"V2Tunnel service is not running"**: start it and check its logs:

```bash
sudo systemctl enable --now v2tunneld
journalctl -u v2tunneld -e
```

**"No permission to talk to the V2Tunnel service"**: your session isn't in the
`v2tunnel` group yet.

```bash
sudo usermod -aG v2tunnel $USER
sudo systemctl restart v2tunneld
# then log out and back in (or test right away: newgrp v2tunnel, then v2tunnel)
```

`ls -l /run/v2tunnel.sock` should show `srw-rw---- root v2tunnel`.

**Ping is fine but websites don't load**: ping only opens a TCP connection to
the server. Run **Real delay** on that server. If it fails ("server did not
relay traffic"), the server is reachable but won't carry traffic. Common causes
are a wrong UUID or password, an expired account, wrong Reality or TLS
settings, or a blocked server. Pick a server that passes Real delay and Speed.

**Connection fails**: open **Preferences → Logs**. The last sing-box lines usually
name the problem (bad credentials, unreachable server, proxy refused the
connection).

**Check that the tunnel works**:

```bash
curl -4 ifconfig.me                  # should print the server's IP
resolvectl query example.com         # DNS goes through the tunnel
ip rule; ip route show table all | grep v2t0
sudo nft list table inet v2tunnel_ks # present only while the kill switch is blocking
```

**Stuck offline after a crash with the kill switch on**: press Disconnect, or run
`sudo nft delete table inet v2tunnel_ks`. The daemon also removes this table
when it starts.

**Stuck with no traffic after a cap freeze**: raise the cap, turn off Freeze
connection, or reset usage. If the app is gone, run
`sudo nft delete table inet v2tunnel_freeze`. The daemon removes this table
when it starts and when you disconnect.

## Development

```bash
./packaging/fetch-singbox.sh             # pinned sing-box into vendor/
cargo test -p v2t-core -p v2tunneld      # runs `sing-box check` on generated configs
UPDATE_GOLDEN=1 cargo test -p v2t-core   # regenerate golden configs after intended changes

./packaging/install-dev.sh               # install only the daemon from source (sudo)
pnpm --dir ui tauri dev                  # GUI with hot reload, using the installed daemon
pnpm --dir ui dev                        # UI only, in a browser, with a mock backend
```

To run the daemon without installing it (TUN still needs root):

```bash
sudo V2T_SINGBOX=$PWD/vendor/sing-box V2T_STATE_DIR=/tmp/v2t ./target/debug/v2tunneld
```
