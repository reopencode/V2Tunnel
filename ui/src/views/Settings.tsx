import { useEffect, useRef, useState } from "react";
import { api, type LogLine, type Settings } from "../api";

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

function ProxyTab({ settings, save }: { settings: Settings; save: (s: Settings) => Promise<void> }) {
  const current = settings.upstream_proxy;
  const [enabled, setEnabled] = useState(current !== null);
  const [host, setHost] = useState(current?.host ?? "");
  const [port, setPort] = useState(current?.port?.toString() ?? "");
  const [username, setUsername] = useState(current?.username ?? "");
  const [password, setPassword] = useState(current?.password ?? "");
  const [saved, setSaved] = useState(false);

  const portNum = Number(port);
  const valid = !enabled || (host.trim() !== "" && Number.isInteger(portNum) && portNum > 0 && portNum < 65536);

  const apply = async () => {
    await save({
      ...settings,
      upstream_proxy: enabled
        ? { host: host.trim(), port: portNum, username: username || null, password: password || null }
        : null,
    });
    setSaved(true);
    setTimeout(() => setSaved(false), 1500);
  };

  return (
    <div className="panel">
      <p className="hint">
        Reach your v2ray server through an HTTP proxy, for networks that only allow traffic through a proxy.
        QUIC-based servers (Hysteria2) can't be used this way.
      </p>
      <label className="field">
        Proxy type
        <select value={enabled ? "http" : "none"} onChange={(e) => setEnabled(e.target.value === "http")}>
          <option value="none">None</option>
          <option value="http">HTTP</option>
        </select>
      </label>
      {enabled && (
        <>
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
        </>
      )}
      <button className="primary" disabled={!valid} onClick={apply}>
        {saved ? "Saved" : "Save"}
      </button>
      <p className="hint">Changes apply on the next connect.</p>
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
