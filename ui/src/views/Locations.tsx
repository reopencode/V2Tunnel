import { useEffect, useMemo, useState } from "react";
import type { Profile, TestInfo } from "../api";
import { delayClass, groupLabel, pingClass, speedClass } from "../format";

interface Props {
  profiles: Profile[];
  tests: Record<string, TestInfo>;
  speedProgress: { done: number; total: number } | null;
  activeId: string | null;
  selectedId: string | null;
  onSelect: (id: string) => void;
  onPing: () => Promise<void>;
  onRealDelay: (ids: string[]) => Promise<void>;
  onSpeedTest: (ids: string[]) => Promise<void>;
  onStopSpeedTest: () => void;
  onDelete: (ids: string[]) => void;
  onUpdateSubscription: (url: string) => Promise<void>;
  onImport: () => void;
}

function isSubscriptionUrl(group: string): boolean {
  return group.startsWith("http://") || group.startsWith("https://");
}

type Sort = "ping" | "delay" | "speed" | "name" | "default";

function usePersisted<T>(key: string, initial: T): [T, (v: T) => void] {
  const [value, setValue] = useState<T>(() => {
    const raw = localStorage.getItem(key);
    return raw === null ? initial : (JSON.parse(raw) as T);
  });
  const set = (v: T) => {
    localStorage.setItem(key, JSON.stringify(v));
    setValue(v);
  };
  return [value, set];
}

/** Judged by the most meaningful test that ran: speed, then real delay, then ping. */
function failed(t: TestInfo | undefined): boolean {
  if (!t) return false;
  if (t.mbps !== undefined) return t.mbps === null;
  if (t.delay !== undefined) return t.delay === null;
  return t.ping === null;
}

export default function Locations(props: Props) {
  const [filter, setFilter] = useState("");
  const [updating, setUpdating] = useState<string | null>(null);
  const [running, setRunning] = useState<"ping" | "delay" | null>(null);
  const [sort, setSort] = usePersisted<Sort>("locations.sort", "ping");
  const [reachableOnly, setReachableOnly] = usePersisted("locations.reachableOnly", true);
  const { tests, profiles, speedProgress } = props;
  const busy = running !== null || speedProgress !== null;

  const run = async (kind: "ping" | "delay", action: () => Promise<void>) => {
    setRunning(kind);
    await action();
    setRunning(null);
  };

  useEffect(() => {
    const anyPing = Object.values(tests).some((t) => t.ping !== undefined);
    if (!anyPing && profiles.length > 0) run("ping", props.onPing);
    // Only on open: later tests are manual.
  }, []);

  const visible = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const list = profiles.filter((p) => {
      if (q && !p.name.toLowerCase().includes(q) && !p.server.toLowerCase().includes(q)) return false;
      // Hide servers that failed a test, but never the one in use.
      if (reachableOnly && p.id !== props.activeId && failed(tests[p.id])) return false;
      return true;
    });

    const inf = Number.POSITIVE_INFINITY;
    const by: Record<Sort, ((a: Profile, b: Profile) => number) | null> = {
      ping: (a, b) => (tests[a.id]?.ping ?? inf) - (tests[b.id]?.ping ?? inf),
      delay: (a, b) => (tests[a.id]?.delay ?? inf) - (tests[b.id]?.delay ?? inf),
      speed: (a, b) => (tests[b.id]?.mbps ?? -1) - (tests[a.id]?.mbps ?? -1),
      name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }),
      default: null,
    };
    const cmp = by[sort];
    return cmp ? [...list].sort(cmp) : list;
  }, [profiles, tests, filter, sort, reachableOnly, props.activeId]);

  const groups = useMemo(() => {
    const map = new Map<string, Profile[]>();
    for (const p of visible) {
      const key = p.group ?? "";
      map.set(key, [...(map.get(key) ?? []), p]);
    }
    return [...map.entries()];
  }, [visible]);

  const ids = visible.map((p) => p.id);
  const status = speedProgress
    ? `Speed ${speedProgress.done}/${speedProgress.total}`
    : running === "ping"
      ? "Pinging..."
      : running === "delay"
        ? "Testing..."
        : `${visible.length} of ${profiles.length}`;

  return (
    <div className="locations">
      <div className="toolbar">
        <input placeholder="Search" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <select value={sort} onChange={(e) => setSort(e.target.value as Sort)} aria-label="Sort">
          <option value="ping">Ping</option>
          <option value="delay">Real delay</option>
          <option value="speed">Speed</option>
          <option value="name">Name</option>
          <option value="default">Added</option>
        </select>
        <button className="primary" onClick={props.onImport}>
          +
        </button>
      </div>

      {profiles.length > 0 && (
        <>
          <div className="test-row">
            <button disabled={busy} onClick={() => run("ping", props.onPing)} title="TCP connect time to each server">
              Ping
            </button>
            <button
              disabled={busy || ids.length === 0}
              onClick={() => run("delay", () => props.onRealDelay(ids))}
              title="HTTP request through each server: shows whether it really works"
            >
              Real delay
            </button>
            {speedProgress ? (
              <button className="danger" onClick={props.onStopSpeedTest}>
                Stop
              </button>
            ) : (
              <button
                disabled={busy || ids.length === 0}
                onClick={() => props.onSpeedTest(ids)}
                title="Download speed through each listed server, one at a time"
              >
                Speed
              </button>
            )}
          </div>
          <div className="filter-row">
            <label>
              <input type="checkbox" checked={reachableOnly} onChange={(e) => setReachableOnly(e.target.checked)} />
              Reachable only
            </label>
            <span>{status}</span>
          </div>
        </>
      )}

      {profiles.length === 0 && <p className="hint">No servers yet. Use + to add v2ray links.</p>}
      {profiles.length > 0 && visible.length === 0 && !busy && (
        <p className="hint">No servers match. Test again or turn off "Reachable only".</p>
      )}

      {groups.map(([group, items]) => (
        <section key={group} className="group">
          <header>
            <span>{groupLabel(group || null)}</span>
            <span className="actions">
              {isSubscriptionUrl(group) && (
                <button
                  className="link"
                  disabled={updating === group}
                  onClick={async () => {
                    setUpdating(group);
                    try {
                      await props.onUpdateSubscription(group);
                    } finally {
                      setUpdating(null);
                    }
                  }}
                >
                  {updating === group ? "updating" : "update"}
                </button>
              )}
              <button
                className="link"
                onClick={() => {
                  const all = profiles.filter((p) => (p.group ?? "") === group);
                  if (confirm(`Remove all ${all.length} server(s) from "${groupLabel(group || null)}"?`)) {
                    props.onDelete(all.map((p) => p.id));
                  }
                }}
              >
                remove
              </button>
            </span>
          </header>
          <ul>
            {items.map((p) => {
              const t = tests[p.id] ?? {};
              const err = t.speedError ?? t.delayError ?? undefined;
              return (
                <li
                  key={p.id}
                  className={[p.id === props.activeId && "active", p.id === props.selectedId && "selected"]
                    .filter(Boolean)
                    .join(" ")}
                >
                  <button className="row" onClick={() => props.onSelect(p.id)}>
                    <span className="name">{p.name}</span>
                    <span className="meta">
                      {p.protocol.type} · {p.transport.type}
                    </span>
                  </button>
                  <span className="stats" title={err}>
                    {t.ping !== undefined && (
                      <span className={pingClass(t.ping)}>{t.ping === null ? "ping ✕" : `ping ${t.ping}`}</span>
                    )}
                    {t.delay !== undefined && (
                      <span className={delayClass(t.delay)}>{t.delay === null ? "real ✕" : `real ${t.delay}`}</span>
                    )}
                    {t.mbps !== undefined && (
                      <span className={speedClass(t.mbps)}>{t.mbps === null ? "speed ✕" : `${t.mbps} Mbps`}</span>
                    )}
                  </span>
                  <button className="del" onClick={() => props.onDelete([p.id])} aria-label="Delete">
                    ×
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      ))}
    </div>
  );
}
