import { useMemo, useState } from "react";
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

export default function Locations(props: Props) {
  const [filter, setFilter] = useState("");
  const [pinging, setPinging] = useState(false);

  const groups = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const map = new Map<string, Profile[]>();
    for (const p of props.profiles) {
      if (q && !p.name.toLowerCase().includes(q) && !p.server.toLowerCase().includes(q)) continue;
      const key = p.group ?? "";
      map.set(key, [...(map.get(key) ?? []), p]);
    }
    return [...map.entries()];
  }, [props.profiles, filter]);

  const ping = async () => {
    setPinging(true);
    await props.onPing();
    setPinging(false);
  };

  return (
    <div className="locations">
      <div className="toolbar">
        <input placeholder="Search" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <button onClick={ping} disabled={pinging || props.profiles.length === 0}>
          {pinging ? "..." : "Ping"}
        </button>
        <button className="primary" onClick={props.onImport}>
          +
        </button>
      </div>

      {props.profiles.length === 0 && <p className="hint">No servers yet. Use + to add v2ray links.</p>}

      {groups.map(([group, items]) => (
        <section key={group} className="group">
          <header>
            <span>{groupLabel(group || null)}</span>
            <button
              className="link"
              onClick={() => {
                if (confirm(`Remove ${items.length} server(s) from "${groupLabel(group || null)}"?`)) {
                  props.onDelete(items.map((p) => p.id));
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
                <span className={`ping ${pingClass(props.pings[p.id])}`}>
                  {p.id in props.pings ? (props.pings[p.id] === null ? "timeout" : `${props.pings[p.id]} ms`) : ""}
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
