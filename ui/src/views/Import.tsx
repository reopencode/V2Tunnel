import { useState } from "react";
import { api, type ImportReport } from "../api";

export default function ImportView({ onDone }: { onDone: () => void }) {
  const [text, setText] = useState("");
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<ImportReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  const run = async (action: () => Promise<ImportReport>) => {
    setBusy(true);
    setError(null);
    setReport(null);
    try {
      const r = await action();
      setReport(r);
      if (r.added > 0 && r.errors.length === 0) onDone();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="import">
      <label>
        Share links
        <textarea
          rows={6}
          placeholder={"vless://...\nvmess://...\ntrojan://...\nss://...\nhy2://..."}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
      </label>
      <button className="primary" disabled={busy || !text.trim()} onClick={() => run(() => api.importLinks(text))}>
        Add links
      </button>

      <div className="divider">or</div>

      <label>
        Subscription URL
        <input placeholder="https://..." value={url} onChange={(e) => setUrl(e.target.value)} />
      </label>
      <button
        className="primary"
        disabled={busy || !/^https?:\/\//.test(url.trim())}
        onClick={() => run(() => api.importSubscription(url))}
      >
        {busy ? "Downloading..." : "Import subscription"}
      </button>
      <p className="hint">Re-importing the same URL refreshes its servers.</p>

      {error && <div className="error inline">{error}</div>}
      {report && (
        <div className="report">
          Added {report.added} server(s).
          {report.errors.length > 0 && (
            <>
              <div>Skipped {report.errors.length}:</div>
              <ul>
                {report.errors.map((e, i) => (
                  <li key={i}>{e}</li>
                ))}
              </ul>
              <button onClick={onDone}>Done</button>
            </>
          )}
        </div>
      )}
    </div>
  );
}
