import { useEffect, useRef, useState } from "react";
import { api, type LogLine, type Settings, type UpstreamProxy } from "../api";

type Tab = "general" | "connection" | "proxy" | "logs";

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

  return (
    <div className="settings">
      <nav className="tabs">
        {(
          [
            ["general", "General"],
            ["connection", "Connection"],
            ["proxy", "Proxy Settings"],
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

      {tab === "connection" && <ConnectionTab settings={settings} save={save} />}
      {tab === "proxy" && <ProxyTab settings={settings} save={save} />}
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

function ConnectionTab({ settings, save }: { settings: Settings; save: (s: Settings) => Promise<void> }) {
  const [dns, setDns] = useState(settings.dns_server);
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
      <p className="hint">Changes apply on the next connect.</p>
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
