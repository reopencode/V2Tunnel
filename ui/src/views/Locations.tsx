import { useEffect, useMemo, useState } from "react";
import type { Profile } from "../api";
import { groupLabel, pingClass } from "../format";

interface Props {
  profiles: Profile[];
  pings: Record<string, number | null>;
  activeId: string | null;
  selectedId: string | null;
  onSelect: (id: string) => void;
  onPing: () => Promise<void>;
  onDelete: (ids: string[]) => void;
  onImport: () => void;
}

type Sort = "default" | "ping" | "name";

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

export default function Locations(props: Props) {
  const [filter, setFilter] = useState("");
  const [pinging, setPinging] = useState(false);
  const [sort, setSort] = usePersisted<Sort>("locations.sort", "ping");
  const [reachableOnly, setReachableOnly] = usePersisted("locations.reachableOnly", true);
  const { pings, profiles, onPing } = props;
  const pinged = Object.keys(pings).length > 0;

  const ping = async () => {
    setPinging(true);
    await onPing();
    setPinging(false);
  };

  useEffect(() => {
    if (!pinged && profiles.length > 0) ping();
    // Only on open: re-pinging is manual.
  }, []);

  const { groups, shown } = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const visible = profiles.filter((p) => {
      if (q && !p.name.toLowerCase().includes(q) && !p.server.toLowerCase().includes(q)) return false;
      // Hide servers that timed out, but never the one in use.
      if (reachableOnly && p.id !== props.activeId && p.id in pings && pings[p.id] === null) return false;
      return true;
    });

    const latency = (p: Profile) => pings[p.id] ?? Number.POSITIVE_INFINITY;
    if (sort === "ping") visible.sort((a, b) => latency(a) - latency(b));
    if (sort === "name") visible.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));

    const map = new Map<string, Profile[]>();
    for (const p of visible) {
      const key = p.group ?? "";
      map.set(key, [...(map.get(key) ?? []), p]);
    }
    return { groups: [...map.entries()], shown: visible.length };
  }, [profiles, pings, filter, sort, reachableOnly, props.activeId]);

  return (
    <div className="locations">
      <div className="toolbar">
        <input placeholder="Search" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <select value={sort} onChange={(e) => setSort(e.target.value as Sort)} aria-label="Sort">
          <option value="ping">Fastest</option>
          <option value="name">Name</option>
          <option value="default">Added</option>
        </select>
        <button onClick={ping} disabled={pinging || profiles.length === 0}>
          {pinging ? "..." : "Ping"}
        </button>
        <button className="primary" onClick={props.onImport}>
          +
        </button>
      </div>

      {profiles.length > 0 && (
        <div className="filter-row">
          <label>
            <input type="checkbox" checked={reachableOnly} onChange={(e) => setReachableOnly(e.target.checked)} />
            Reachable only
          </label>
          <span>
            {pinging ? "Pinging..." : `${shown} of ${profiles.length}`}
          </span>
        </div>
      )}

      {profiles.length === 0 && <p className="hint">No servers yet. Use + to add v2ray links.</p>}
      {profiles.length > 0 && shown === 0 && !pinging && (
        <p className="hint">No servers match. Try Ping again or turn off "Reachable only".</p>
      )}

      {groups.map(([group, items]) => (
        <section key={group} className="group">
          <header>
            <span>{groupLabel(group || null)}</span>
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
          </header>
          <ul>
            {items.map((p) => (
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
                <span className={`ping ${pingClass(pings[p.id])}`}>
                  {p.id in pings ? (pings[p.id] === null ? "timeout" : `${pings[p.id]} ms`) : ""}
                </span>
                <button className="del" onClick={() => props.onDelete([p.id])} aria-label="Delete">
                  ×
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}
