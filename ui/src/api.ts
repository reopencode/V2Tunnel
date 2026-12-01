import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import { mockInvoke } from "./mock";

export type TunnelState = "disconnected" | "connecting" | "connected" | "blocked";

export interface Status {
  state: TunnelState;
  profile_id: string | null;
  profile_name: string | null;
  connected_since: number | null;
  last_error: string | null;
  frozen: boolean;
}

export interface Profile {
  id: string;
  name: string;
  group: string | null;
  server: string;
  port: number;
  protocol: { type: string };
  transport: { type: string };
  tls: { reality?: unknown } | null;
}

export interface UpstreamProxy {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string | null;
  password: string | null;
}

export interface Settings {
  upstream_proxy: UpstreamProxy | null;
  saved_proxies: UpstreamProxy[];
  dns_server: string;
  bypass_lan: boolean;
  kill_switch: boolean;
  start_on_boot: boolean;
  auto_connect: boolean;
  last_profile: string | null;
  /** Megabytes. `0` means no cap. */
  traffic_limit_total_mb: number;
  traffic_limit_upload_mb: number;
  traffic_limit_download_mb: number;
  freeze_on_limit: boolean;
}

export interface FlowTraffic {
  id: string;
  host: string;
  network: string;
  upload: number;
  download: number;
}

export interface TrafficReport {
  session_up: number;
  session_down: number;
  all_up: number;
  all_down: number;
  frozen: boolean;
  warning: string | null;
  connections: FlowTraffic[];
}

export interface ImportReport {
  added: number;
  errors: string[];
}

export interface TestResult {
  id: string;
  delay_ms: number | null;
  mbps: number | null;
  error: string | null;
}

/** Latest results per server. `undefined` = not tested, `null` = failed. */
export interface TestInfo {
  ping?: number | null;
  delay?: number | null;
  delayError?: string | null;
  mbps?: number | null;
  speedError?: string | null;
}

export interface LogLine {
  seq: number;
  text: string;
}

const inTauri = "__TAURI_INTERNALS__" in window;

function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return inTauri ? tauriInvoke<T>(cmd, args) : mockInvoke<T>(cmd, args);
}

export function onTunnelChanged(cb: (error: string | null) => void): () => void {
  if (!inTauri) return () => {};
  const unlisten = tauriListen<string | null>("tunnel-changed", (e) => cb(e.payload));
  return () => void unlisten.then((f) => f());
}

export const api = {
  getState: () => invoke<{ profiles: Profile[]; settings: Settings }>("get_state"),
  importLinks: (text: string) => invoke<ImportReport>("import_links", { text }),
  importSubscription: (url: string) => invoke<ImportReport>("import_subscription", { url }),
  deleteProfiles: (ids: string[]) => invoke<void>("delete_profiles", { ids }),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  connect: (profileId: string) => invoke<Status>("connect", { profileId }),
  disconnect: () => invoke<Status>("disconnect"),
  status: () => invoke<Status>("status"),
  logs: (after: number) => invoke<LogLine[]>("logs", { after }),
  pingAll: () => invoke<{ id: string; ms: number | null }[]>("ping_all"),
  realDelay: (ids: string[]) => invoke<TestResult[]>("real_delay", { ids }),
  speedTest: (id: string) => invoke<TestResult>("speed_test", { id }),
  traffic: () => invoke<TrafficReport>("traffic"),
  resetTraffic: () => invoke<void>("reset_traffic"),
  publicIp: () => invoke<string>("public_ip"),
};
