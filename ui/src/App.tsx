import { useCallback, useEffect, useRef, useState } from "react";
import { api, onTunnelChanged, type Profile, type Settings, type Status } from "./api";
import Home from "./views/Home";
import Locations from "./views/Locations";
import SettingsView from "./views/Settings";
import ImportView from "./views/Import";

export type View = "home" | "locations" | "settings" | "import";

const IDLE: Status = {
  state: "disconnected",
  profile_id: null,
  profile_name: null,
  connected_since: null,
  last_error: null,
};

export default function App() {
  const [view, setView] = useState<View>("home");
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [status, setStatus] = useState<Status>(IDLE);
  const [error, setError] = useState<string | null>(null);
  const [pings, setPings] = useState<Record<string, number | null>>({});
  const busy = useRef(false);

  const reload = useCallback(async () => {
    const s = await api.getState();
    setProfiles(s.profiles);
    setSettings(s.settings);
  }, []);

  const refreshStatus = useCallback(async () => {
    try {
      setStatus(await api.status());
    } catch (e) {
      setStatus(IDLE);
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    reload().catch((e) => setError(String(e)));
    refreshStatus();
    const timer = setInterval(() => {
      if (!busy.current) refreshStatus();
    }, 1500);
    const unlisten = onTunnelChanged((err) => {
      if (err) setError(err);
      refreshStatus();
      reload();
    });
    return () => {
      clearInterval(timer);
      unlisten();
    };
  }, [reload, refreshStatus]);

  const selected =
    profiles.find((p) => p.id === (status.profile_id ?? settings?.last_profile)) ?? profiles[0] ?? null;

  const connect = async (profileId: string) => {
    busy.current = true;
    setError(null);
    setStatus((s) => ({ ...s, state: "connecting", profile_id: profileId }));
    try {
      setStatus(await api.connect(profileId));
    } catch (e) {
      setError(String(e));
      await refreshStatus();
    } finally {
      busy.current = false;
      reload();
    }
  };

  const disconnect = async () => {
    busy.current = true;
    try {
      setStatus(await api.disconnect());
    } catch (e) {
      setError(String(e));
    } finally {
      busy.current = false;
    }
  };

  const pingAll = async () => {
    try {
      const results = await api.pingAll();
      setPings(Object.fromEntries(results.map((r) => [r.id, r.ms])));
    } catch (e) {
      setError(String(e));
    }
  };

  const saveSettings = async (next: Settings) => {
    await api.saveSettings(next);
    setSettings(next);
  };

  const shownError = error ?? (status.state !== "connected" ? status.last_error : null);

  return (
    <div className={`app state-${status.state}`}>
      <header className="topbar">
        {view === "home" ? (
          <span className="brand">V2Tunnel</span>
        ) : (
          <button className="icon-btn" onClick={() => setView("home")} aria-label="Back">
            ←
          </button>
        )}
        <span className="title">
          {{ home: "", locations: "Locations", settings: "Preferences", import: "Add servers" }[view]}
        </span>
        <button
          className="icon-btn"
          onClick={() => setView(view === "settings" ? "home" : "settings")}
          aria-label="Preferences"
        >
          ⚙
        </button>
      </header>

      {shownError && (
        <div className="error" onClick={() => setError(null)} title="Dismiss">
          {shownError}
        </div>
      )}

      <main>
        {view === "home" && (
          <Home
            status={status}
            selected={selected}
            proxy={settings?.upstream_proxy ?? null}
            onConnect={() => selected && connect(selected.id)}
            onDisconnect={disconnect}
            onPickLocation={() => setView("locations")}
            onImport={() => setView("import")}
          />
        )}
        {view === "locations" && (
          <Locations
            profiles={profiles}
            pings={pings}
            activeId={status.state === "disconnected" ? null : status.profile_id}
            selectedId={selected?.id ?? null}
            onSelect={(id) => {
              setView("home");
              connect(id);
            }}
            onPing={pingAll}
            onDelete={async (ids) => {
              await api.deleteProfiles(ids);
              reload();
            }}
            onImport={() => setView("import")}
          />
        )}
        {view === "import" && (
          <ImportView
            onDone={() => {
              reload();
              setView("locations");
            }}
          />
        )}
        {view === "settings" && settings && <SettingsView settings={settings} onSave={saveSettings} />}
      </main>
    </div>
  );
}
