import { useEffect, useRef, useState } from "react";
import { api, type Profile, type Status, type UpstreamProxy } from "../api";
import { formatDuration, formatRate } from "../format";

interface Props {
  status: Status;
  selected: Profile | null;
  proxy: UpstreamProxy | null;
  onConnect: () => void;
  onDisconnect: () => void;
  onPickLocation: () => void;
  onImport: () => void;
}

const LABELS: Record<Status["state"], string> = {
  disconnected: "OFF",
  connecting: "...",
  connected: "ON",
  blocked: "BLOCKED",
};

const CAPTIONS: Record<Status["state"], string> = {
  disconnected: "Not connected",
  connecting: "Connecting",
  connected: "Connected",
  blocked: "Tunnel lost - traffic blocked",
};

export default function Home(props: Props) {
  const { status, selected } = props;
  const [ip, setIp] = useState<string | null>(null);
  const [rate, setRate] = useState({ up: 0, down: 0 });
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  const last = useRef<{ t: number; up: number; down: number } | null>(null);
  const connected = status.state === "connected";

  useEffect(() => {
    if (status.state === "connecting") return;
    setIp(null);
    // Give routes a moment to settle before asking who we look like.
    const t = setTimeout(() => api.publicIp().then(setIp).catch(() => setIp(null)), connected ? 800 : 0);
    return () => clearTimeout(t);
  }, [status.state, connected]);

  useEffect(() => {
    last.current = null;
    setRate({ up: 0, down: 0 });
    if (!connected) return;
    const timer = setInterval(async () => {
      setNow(Math.floor(Date.now() / 1000));
      const t = await api.traffic().catch(() => null);
      if (!t) return;
      const ts = performance.now();
      const prev = last.current;
      if (prev) {
        const dt = (ts - prev.t) / 1000;
        setRate({ up: Math.max(0, (t.up_total - prev.up) / dt), down: Math.max(0, (t.down_total - prev.down) / dt) });
      }
      last.current = { t: ts, up: t.up_total, down: t.down_total };
    }, 1000);
    return () => clearInterval(timer);
  }, [connected]);

  const toggle = () => {
    if (status.state === "disconnected") props.onConnect();
    else props.onDisconnect();
  };

  return (
    <div className="home">
      <section className="hero">
        <button
          className={`power ${status.state}`}
          onClick={toggle}
          disabled={!selected && status.state === "disconnected"}
          aria-label={connected ? "Disconnect" : "Connect"}
        >
          <span>{LABELS[status.state]}</span>
        </button>
        <div className="caption">{CAPTIONS[status.state]}</div>
        <div className="ip">
          {ip ?? "-"}
          {connected && status.connected_since && (
            <span className="uptime"> · {formatDuration(Math.max(0, now - status.connected_since))}</span>
          )}
        </div>
        {props.proxy && (
          <div className="via">
            via HTTP proxy {props.proxy.name || `${props.proxy.host}:${props.proxy.port}`}
          </div>
        )}
      </section>

      {connected && (
        <section className="rates">
          <div>
            <small>Download</small>
            <strong>{formatRate(rate.down)}</strong>
          </div>
          <div>
            <small>Upload</small>
            <strong>{formatRate(rate.up)}</strong>
          </div>
        </section>
      )}

      {selected ? (
        <button className="location-card" onClick={props.onPickLocation}>
          <div>
            <small>{status.state === "disconnected" ? "Selected location" : "Current location"}</small>
            <strong>{selected.name}</strong>
            <span className="meta">
              {selected.protocol.type} · {selected.transport.type}
              {selected.tls?.reality ? " · reality" : ""}
            </span>
          </div>
          <span className="chev">›</span>
        </button>
      ) : (
        <button className="location-card empty" onClick={props.onImport}>
          <div>
            <strong>Add your first server</strong>
            <span className="meta">Paste v2ray links or a subscription URL</span>
          </div>
          <span className="chev">+</span>
        </button>
      )}
    </div>
  );
}
