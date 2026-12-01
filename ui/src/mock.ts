// In-browser stand-in for the Tauri backend so the UI can be developed and
// previewed with plain `pnpm dev`.
import type { Profile, Settings, Status } from "./api";

const SUB = "https://example.com/sub";

let profiles: Profile[] = [
  mk("1", "Frankfurt - Reality", "vless", "tcp", SUB, true),
  mk("2", "Amsterdam - WS", "vless", "ws", SUB),
  mk("3", "Tokyo - Trojan", "trojan", "grpc", SUB),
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
  traffic_limit_total_mb: 0,
  traffic_limit_upload_mb: 0,
  traffic_limit_download_mb: 0,
  freeze_on_limit: false,
};

let status: Status = {
  state: "disconnected",
  profile_id: null,
  profile_name: null,
  connected_since: null,
  last_error: null,
  frozen: false,
};
let sessionUp = 0;
let sessionDown = 0;
let allUp = 5_000_000;
let allDown = 20_000_000;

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
        return { profiles: profiles.slice(), settings: { ...settings } };
      case "save_settings":
        settings = args.settings as Settings;
        return null;
      case "connect": {
        const p = profiles.find((x) => x.id === args.profileId)!;
        if (settings.upstream_proxy && p.protocol.type === "hysteria2") {
          throw "hysteria2 uses QUIC and cannot be dialed through an HTTP proxy";
        }
        settings.last_profile = p.id;
        sessionUp = 0;
        sessionDown = 0;
        status = { ...status, state: "connecting", profile_id: p.id, profile_name: p.name, frozen: false };
        await sleep(1200);
        status = { ...status, state: "connected", connected_since: Math.floor(Date.now() / 1000), frozen: false };
        return status;
      }
      case "disconnect":
        status = {
          state: "disconnected",
          profile_id: null,
          profile_name: null,
          connected_since: null,
          last_error: null,
          frozen: false,
        };
        return status;
      case "status":
        return status;
      case "traffic": {
        const connected = status.state === "connected";
        const upLimit = settings.traffic_limit_upload_mb * 1024 * 1024;
        const downLimit = settings.traffic_limit_download_mb * 1024 * 1024;
        const totalLimit = settings.traffic_limit_total_mb * 1024 * 1024;
        const over = (limit: number, used: number) => limit > 0 && used >= limit;
        const warnings: string[] = [];
        if (over(upLimit, allUp)) warnings.push("Upload limit reached");
        if (over(downLimit, allDown)) warnings.push("Download limit reached");
        if (over(totalLimit, allUp + allDown)) warnings.push("Total limit reached");
        const frozen = connected && settings.freeze_on_limit && warnings.length > 0;
        status = { ...status, frozen };
        if (connected && !frozen) {
          const up = Math.random() * 40_000;
          const down = Math.random() * 900_000;
          sessionUp += up;
          sessionDown += down;
          allUp += up;
          allDown += down;
        }
        return {
          session_up: connected ? Math.floor(sessionUp) : 0,
          session_down: connected ? Math.floor(sessionDown) : 0,
          all_up: Math.floor(allUp),
          all_down: Math.floor(allDown),
          frozen,
          warning: warnings.length ? warnings.join(". ") : null,
          connections: connected
            ? [
                { id: "1", host: "example.com", network: "tcp", upload: Math.floor(sessionUp * 0.2), download: Math.floor(sessionDown * 0.7) },
                { id: "2", host: "cdn.example.net", network: "udp", upload: Math.floor(sessionUp * 0.8), download: Math.floor(sessionDown * 0.3) },
              ]
            : [],
        };
      }
      case "reset_traffic":
        allUp = 0;
        allDown = 0;
        status = { ...status, frozen: false };
        return null;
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
        return { added: 0, errors: ["mock mode: import is disabled"] };
      case "import_subscription": {
        const url = String(args.url);
        if (!profiles.some((p) => p.group === url)) return { added: 0, errors: ["mock mode: unknown subscription"] };
        if (!profiles.some((p) => p.id === "updated")) {
          profiles = [...profiles, mk("updated", "Updated server", "vless", "tcp", url)];
        }
        return { added: profiles.filter((p) => p.group === url).length, errors: [] };
      }
      case "delete_profiles":
        return null;
    }
    throw `unknown command ${cmd}`;
  })();
  return result as T;
}
