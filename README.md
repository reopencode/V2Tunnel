# V2Tunnel

A Windscribe-style desktop app for Linux that tunnels **all system traffic** through
v2ray servers (VLESS, VMess, Trojan, Shadowsocks, Hysteria2) using
[sing-box](https://github.com/SagerNet/sing-box) in TUN mode. Under
Preferences, the **Proxy Settings** tab lets you reach the v2ray server through
an upstream HTTP proxy.

## How it works

- `v2tunnel`: the Tauri GUI. It runs as your user and stores profiles in
  `~/.config/v2tunnel/`.
- `v2tunneld`: a small root daemon (systemd service). It generates the
  sing-box config, runs sing-box, and manages the kill switch. The GUI talks to
  it over `/run/v2tunnel.sock`, which only members of the `v2tunnel` group can
  open.
- `v2t-core`: share-link parsing and sing-box config generation, shared by both.

## Build

Prerequisites (Ubuntu 24.04):

```bash
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
  build-essential curl file nftables
# plus Rust (rustup) and Node.js with pnpm
```

Build the `.deb`, which bundles the GUI, the daemon, sing-box and the systemd unit:

```bash
pnpm --dir ui install
pnpm --dir ui tauri build
sudo apt install ./target/release/bundle/deb/V2Tunnel_0.1.1_amd64.deb
```

The package creates the `v2tunnel` group, adds the installing user to it, and
starts `v2tunneld`. Log out and back in once so the group membership applies.

To install only the daemon from a checkout (for example while developing the
UI with `pnpm --dir ui tauri dev`):

```bash
./packaging/install-dev.sh
```

## Use

1. Click the location card, then **+**. Paste share links or a subscription URL.
2. Pick a location and press the big button.
3. Optional: **Preferences → Proxy Settings → HTTP** with the proxy's address
   and port. The v2ray connection is then dialed through that proxy. QUIC-based
   servers (Hysteria2) can't be used this way.
4. Optional: **Preferences → Connection → Firewall (kill switch)**. If the
   tunnel drops, all traffic is blocked until it reconnects or you disconnect.

Closing the window keeps the tunnel running in the tray.

## Verify

```bash
curl -4 ifconfig.me                  # should print the server's IP
resolvectl query example.com         # DNS is answered through the tunnel
ip rule; ip route show table all | grep v2t0
sudo nft list ruleset | grep -A8 v2tunnel_ks   # only while the kill switch is engaged
journalctl -u v2tunneld -f           # daemon + sing-box logs (also in Preferences → Logs)
```

## Tests

```bash
./packaging/fetch-singbox.sh        # pinned sing-box 1.14.6, SHA256-verified
cargo test -p v2t-core -p v2tunneld # includes `sing-box check` on generated configs
UPDATE_GOLDEN=1 cargo test -p v2t-core   # regenerate golden configs after intended changes
```

`pnpm --dir ui dev` serves the UI in a browser with a mock backend.
