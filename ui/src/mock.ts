// In-browser stand-in for the Tauri backend so the UI can be developed and
// previewed with plain `pnpm dev`.
import type { Profile, Settings, Status } from "./api";

const profiles: Profile[] = [
  mk("1", "Frankfurt - Reality", "vless", "tcp", "Premium sub", true),
  mk("2", "Amsterdam - WS", "vless", "ws", "Premium sub"),
  mk("3", "Tokyo - Trojan", "trojan", "grpc", "Premium sub"),
  mk("4", "Home server", "shadowsocks", "tcp", null),
  mk("5", "Helsinki - HY2", "hysteria2", "tcp", null),
];

let settings: Settings = {
  upstream_proxy: null,
  saved_proxies: [
    { id: "a", name: "Office", host: "10.0.0.8", port: 3128, username: null, password: null },
    { id: "b", name: "", host: "proxy.example.net", port: 8080, username: "me", password: "pw" },
  ],
  dns_server: "https://1.1.1.1/dns-query",
  bypass_lan: true,
  kill_switch: false,
  start_on_boot: false,
  auto_connect: false,
  last_profile: "1",
};

let status: Status = {
  state: "disconnected",
  profile_id: null,
  profile_name: null,
  connected_since: null,
  last_error: null,
};
let up = 0;
let down = 0;

function mk(id: string, name: string, proto: string, transport: string, group: string | null, reality = false): Profile {
  return {
    id,
    name,
    group,
    server: `${name.split(" ")[0].toLowerCase()}.example.com`,
    port: 443,
    protocol: { type: proto },
    transport: { type: transport },
    tls: reality ? { reality: {} } : {},
  };
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

export async function mockInvoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const result = await (async (): Promise<unknown> => {
    switch (cmd) {
      case "get_state":
        return { profiles, settings };
      case "save_settings":
        settings = args.settings as Settings;
        return null;
      case "connect": {
        const p = profiles.find((x) => x.id === args.profileId)!;
        if (settings.upstream_proxy && p.protocol.type === "hysteria2") {
          throw "hysteria2 uses QUIC and cannot be dialed through an HTTP proxy";
        }
        settings.last_profile = p.id;
        status = { ...status, state: "connecting", profile_id: p.id, profile_name: p.name };
        await sleep(1200);
        status = { ...status, state: "connected", connected_since: Math.floor(Date.now() / 1000) };
        return status;
      }
      case "disconnect":
        status = { state: "disconnected", profile_id: null, profile_name: null, connected_since: null, last_error: null };
        return status;
      case "status":
        return status;
      case "traffic":
        if (status.state !== "connected") return null;
        up += Math.random() * 40_000;
        down += Math.random() * 900_000;
        return { up_total: Math.floor(up), down_total: Math.floor(down) };
      case "public_ip":
        return status.state === "connected" ? "185.220.101.42" : "5.112.34.9";
      case "ping_all":
        await sleep(400);
        return profiles.map((p, i) => ({ id: p.id, ms: i === 4 ? null : 40 + i * 37 }));
      case "real_delay":
        await sleep(700);
        return (args.ids as string[]).map((id) =>
          id === "2"
            ? { id, delay_ms: null, mbps: null, error: "server did not relay traffic (wrong credentials, blocked, or down)" }
            : { id, delay_ms: 150 + Number(id) * 90, mbps: null, error: null },
        );
      case "speed_test": {
        await sleep(900);
        const id = args.id as string;
        return id === "2"
          ? { id, delay_ms: null, mbps: null, error: "server did not relay traffic" }
          : { id, delay_ms: 150 + Number(id) * 90, mbps: Math.round((60 / Number(id)) * 10) / 10, error: null };
      }
      case "logs":
        return (args.after as number) === 0 ? [{ seq: 1, text: "INFO sing-box started (0.21s)" }] : [];
      case "import_links":
      case "import_subscription":
        return { added: 0, errors: ["mock mode: import is disabled"] };
      case "delete_profiles":
        return null;
    }
    throw `unknown command ${cmd}`;
  })();
  return result as T;
}
