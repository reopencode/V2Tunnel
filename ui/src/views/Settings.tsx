import { useEffect, useRef, useState } from "react";
import { api, type FlowTraffic, type LogLine, type Settings, type UpstreamProxy } from "../api";
import { formatBytes } from "../format";

type Tab = "general" | "connection" | "proxy" | "connections" | "logs";

interface Props {
  settings: Settings;
  onSave: (s: Settings) => Promise<void>;
}

export default function SettingsView({ settings, onSave }: Props) {
  const [tab, setTab] = useState<Tab>("general");
  const [error, setError] = useState<string | null>(null);

  const save = async (next: Settings) => {
    try {
      setError(null);
      await onSave(next);
    } catch (e) {
      setError(String(e));
    }
  };

  const resetUsage = async () => {
    if (!confirm("Reset all-time upload and download to zero?")) return;
    try {
      setError(null);
      await api.resetTraffic();
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <div className="settings">
      <nav className="tabs">
        {(
          [
            ["general", "General"],
            ["connection", "Connection"],
            ["proxy", "Proxy Settings"],
            ["connections", "Connections"],
            ["logs", "Logs"],
          ] as const
        ).map(([id, label]) => (
          <button key={id} className={tab === id ? "on" : ""} onClick={() => setTab(id)}>
            {label}
          </button>
        ))}
      </nav>
      {error && <div className="error inline">{error}</div>}

      {tab === "general" && (
        <div className="panel">
          <Toggle
            label="Start on boot"
            hint="Launch V2Tunnel minimized to the tray when you log in."
            value={settings.start_on_boot}
            onChange={(v) => save({ ...settings, start_on_boot: v })}
          />
          <Toggle
            label="Auto-connect"
            hint="Connect to the last location when the app starts."
            value={settings.auto_connect}
            onChange={(v) => save({ ...settings, auto_connect: v })}
          />
        </div>
      )}

      {tab === "connection" && <ConnectionTab settings={settings} save={save} onResetUsage={resetUsage} />}
      {tab === "proxy" && <ProxyTab settings={settings} save={save} />}
      {tab === "connections" && <ConnectionsTab />}
      {tab === "logs" && <LogsTab />}
    </div>
  );
}

function Toggle(props: { label: string; hint?: string; value: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="toggle">
      <div>
        <strong>{props.label}</strong>
        {props.hint && <small>{props.hint}</small>}
      </div>
      <input type="checkbox" checked={props.value} onChange={(e) => props.onChange(e.target.checked)} />
    </label>
  );
}

function parseMb(value: string): number {
  const n = Number(value.trim());
  if (!Number.isFinite(n) || n < 0) return 0;
  return Math.floor(n);
}

function ConnectionTab({
  settings,
  save,
  onResetUsage,
}: {
  settings: Settings;
  save: (s: Settings) => Promise<void>;
  onResetUsage: () => Promise<void>;
}) {
  const [dns, setDns] = useState(settings.dns_server);
  const [total, setTotal] = useState(String(settings.traffic_limit_total_mb));

  useEffect(() => {
    setTotal(String(settings.traffic_limit_total_mb));
  }, [settings.traffic_limit_total_mb]);

  // Older saves may still have per-direction caps. Zero them so a hidden cap cannot freeze the tunnel.
  useEffect(() => {
    if (settings.traffic_limit_upload_mb === 0 && settings.traffic_limit_download_mb === 0) return;
    save({
      ...settings,
      traffic_limit_upload_mb: 0,
      traffic_limit_download_mb: 0,
    });
    // Only when a stored per-direction cap is present. `save` changes every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings.traffic_limit_upload_mb, settings.traffic_limit_download_mb]);

  const totalMb = parseMb(total);
  const limitsUnchanged = totalMb === settings.traffic_limit_total_mb;

  return (
    <div className="panel">
      <Toggle
        label="Firewall (kill switch)"
        hint="If the tunnel drops, block all traffic until it reconnects or you disconnect."
        value={settings.kill_switch}
        onChange={(v) => save({ ...settings, kill_switch: v })}
      />
      <Toggle
        label="Allow LAN traffic"
        hint="Keep printers, NAS and other local devices reachable."
        value={settings.bypass_lan}
        onChange={(v) => save({ ...settings, bypass_lan: v })}
      />
      <label className="field">
        DNS server
        <small>Resolved through the tunnel. Examples: https://1.1.1.1/dns-query, tls://8.8.8.8, 9.9.9.9</small>
        <div className="inline-form">
          <input value={dns} onChange={(e) => setDns(e.target.value)} />
          <button disabled={!dns.trim() || dns === settings.dns_server} onClick={() => save({ ...settings, dns_server: dns.trim() })}>
            Save
          </button>
        </div>
      </label>
      <p className="hint">DNS, firewall, and LAN changes apply on the next connect.</p>

      <label className="field">
        Total limit (MB)
        <small>Upload plus download. 0 means no limit. You can change this at any time.</small>
        <input inputMode="numeric" value={total} onChange={(e) => setTotal(e.target.value)} />
      </label>
      <button
        className="primary"
        disabled={limitsUnchanged}
        onClick={() =>
          save({
            ...settings,
            traffic_limit_total_mb: totalMb,
            traffic_limit_upload_mb: 0,
            traffic_limit_download_mb: 0,
          })
        }
      >
        Save limits
      </button>
      <Toggle
        label="Freeze connection"
        hint="When a limit is reached, warn and stop send and receive until you raise it, turn this off, or reset usage."
        value={settings.freeze_on_limit}
        onChange={(v) => save({ ...settings, freeze_on_limit: v })}
      />
      <button onClick={onResetUsage}>Reset usage</button>
    </div>
  );
}

function newId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
}

function proxyLabel(p: UpstreamProxy): string {
  return p.name.trim() || `${p.host}:${p.port}`;
}

function ProxyTab({ settings, save }: { settings: Settings; save: (s: Settings) => Promise<void> }) {
  // Settings from before saved proxies existed may only have an active proxy.
  const active = settings.upstream_proxy && {
    ...settings.upstream_proxy,
    id: settings.upstream_proxy.id || "current",
  };
  const proxies =
    active && !settings.saved_proxies.some((p) => p.id === active.id)
      ? [active, ...settings.saved_proxies]
      : settings.saved_proxies;
  const activeId = active?.id ?? null;

  const [editing, setEditing] = useState<UpstreamProxy | null>(null);

  const select = (id: string | null) =>
    save({ ...settings, saved_proxies: proxies, upstream_proxy: proxies.find((p) => p.id === id) ?? null });

  const remove = (p: UpstreamProxy) => {
    if (!confirm(`Remove proxy "${proxyLabel(p)}"?`)) return;
    save({
      ...settings,
      saved_proxies: proxies.filter((x) => x.id !== p.id),
      upstream_proxy: activeId === p.id ? null : active,
    });
  };

  const commit = async (p: UpstreamProxy) => {
    const exists = proxies.some((x) => x.id === p.id);
    await save({
      ...settings,
      saved_proxies: exists ? proxies.map((x) => (x.id === p.id ? p : x)) : [...proxies, p],
      // Editing the selected proxy must also update the copy used for connecting.
      upstream_proxy: activeId === p.id ? p : active,
    });
    setEditing(null);
  };

  if (editing) {
    return <ProxyForm proxy={editing} onSave={commit} onCancel={() => setEditing(null)} />;
  }

  return (
    <div className="panel">
      <p className="hint">
        Reach your v2ray server through an HTTP proxy, for networks that only allow traffic through a proxy.
        QUIC-based servers (Hysteria2) can't be used this way.
      </p>
      <ul className="proxy-list">
        <li className={activeId === null ? "on" : ""}>
          <label className="pick">
            <input type="radio" name="proxy" checked={activeId === null} onChange={() => select(null)} />
            <span>
              <strong>No proxy</strong>
              <small>Connect to servers directly</small>
            </span>
          </label>
        </li>
        {proxies.map((p) => (
          <li key={p.id} className={activeId === p.id ? "on" : ""}>
            <label className="pick">
              <input type="radio" name="proxy" checked={activeId === p.id} onChange={() => select(p.id)} />
              <span>
                <strong>{proxyLabel(p)}</strong>
                <small>
                  HTTP · {p.host}:{p.port}
                  {p.username ? ` · ${p.username}` : ""}
                </small>
              </span>
            </label>
            <button className="link" onClick={() => setEditing(p)}>
              edit
            </button>
            <button className="del" onClick={() => remove(p)} aria-label="Remove proxy">
              ×
            </button>
          </li>
        ))}
      </ul>
      <button
        onClick={() =>
          setEditing({ id: newId(), name: "", host: "", port: 0, username: null, password: null })
        }
      >
        + Add HTTP proxy
      </button>
      <p className="hint">Changes apply on the next connect.</p>
    </div>
  );
}

function ProxyForm(props: { proxy: UpstreamProxy; onSave: (p: UpstreamProxy) => Promise<void>; onCancel: () => void }) {
  const p = props.proxy;
  const [name, setName] = useState(p.name);
  const [host, setHost] = useState(p.host);
  const [port, setPort] = useState(p.port ? p.port.toString() : "");
  const [username, setUsername] = useState(p.username ?? "");
  const [password, setPassword] = useState(p.password ?? "");

  const portNum = Number(port);
  const valid = host.trim() !== "" && Number.isInteger(portNum) && portNum > 0 && portNum < 65536;

  const submit = () =>
    props.onSave({
      id: p.id,
      name: name.trim(),
      host: host.trim(),
      port: portNum,
      username: username || null,
      password: password || null,
    });

  return (
    <div className="panel">
      <label className="field">
        Name <small>optional</small>
        <input placeholder="Office proxy" value={name} onChange={(e) => setName(e.target.value)} />
      </label>
      <div className="row2">
        <label className="field grow">
          Address
          <input placeholder="192.168.1.10" value={host} onChange={(e) => setHost(e.target.value)} />
        </label>
        <label className="field port">
          Port
          <input placeholder="3128" inputMode="numeric" value={port} onChange={(e) => setPort(e.target.value)} />
        </label>
      </div>
      <label className="field">
        Username <small>optional</small>
        <input value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="off" />
      </label>
      <label className="field">
        Password <small>optional</small>
        <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" />
      </label>
      <div className="row2">
        <button className="grow" onClick={props.onCancel}>
          Cancel
        </button>
        <button className="primary grow" disabled={!valid} onClick={submit}>
          Save
        </button>
      </div>
    </div>
  );
}

function ConnectionsTab() {
  const [connections, setConnections] = useState<FlowTraffic[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let stop = false;
    const poll = async () => {
      try {
        const report = await api.traffic();
        if (stop) return;
        setConnections(report.connections);
        setError(null);
      } catch (e) {
        if (!stop) setError(String(e));
      }
    };
    poll();
    const t = setInterval(poll, 1000);
    return () => {
      stop = true;
      clearInterval(t);
    };
  }, []);

  return (
    <div className="panel">
      {error && <div className="error inline">{error}</div>}
      {connections.length === 0 ? (
        <p className="hint">No active connections.</p>
      ) : (
        <ul className="flows">
          {connections.map((flow) => (
            <li key={flow.id}>
              <span className="flow-host">
                {flow.host}
                {flow.network && <small>{flow.network}</small>}
              </span>
              <span>
                ↓ {formatBytes(flow.download)} · ↑ {formatBytes(flow.upload)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function LogsTab() {
  const [lines, setLines] = useState<LogLine[]>([]);
  const [error, setError] = useState<string | null>(null);
  const after = useRef(0);
  const box = useRef<HTMLPreElement>(null);

  useEffect(() => {
    const poll = async () => {
      try {
        const next = await api.logs(after.current);
        if (next.length) {
          after.current = next[next.length - 1].seq;
          setLines((l) => [...l, ...next].slice(-500));
        }
        setError(null);
      } catch (e) {
        setError(String(e));
      }
    };
    poll();
    const t = setInterval(poll, 1500);
    return () => clearInterval(t);
  }, []);

  useEffect(() => {
    box.current?.scrollTo(0, box.current.scrollHeight);
  }, [lines]);

  return (
    <div className="panel">
      {error && <div className="error inline">{error}</div>}
      <pre className="logs" ref={box}>
        {lines.map((l) => l.text).join("\n") || "No log output yet."}
      </pre>
    </div>
  );
}
