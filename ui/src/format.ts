export function formatRate(bytesPerSec: number): string {
  const bits = bytesPerSec * 8;
  if (bits >= 1e6) return `${(bits / 1e6).toFixed(1)} Mbps`;
  if (bits >= 1e3) return `${(bits / 1e3).toFixed(0)} Kbps`;
  return `${bits.toFixed(0)} bps`;
}

export function formatDuration(seconds: number): string {
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  const pad = (n: number) => n.toString().padStart(2, "0");
  return `${pad(h)}:${pad(m)}:${pad(s)}`;
}

export function groupLabel(group: string | null): string {
  if (!group) return "My servers";
  try {
    return new URL(group).host;
  } catch {
    return group;
  }
}

export function pingClass(ms: number | null | undefined): string {
  if (ms === undefined) return "";
  if (ms === null) return "bad";
  if (ms < 150) return "good";
  if (ms < 400) return "ok";
  return "bad";
}

/** Real delay includes the proxy handshake, so it runs higher than ping. */
export function delayClass(ms: number | null | undefined): string {
  if (ms === undefined) return "";
  if (ms === null) return "bad";
  if (ms < 500) return "good";
  if (ms < 1200) return "ok";
  return "bad";
}

export function speedClass(mbps: number | null | undefined): string {
  if (mbps === undefined) return "";
  if (mbps === null) return "bad";
  if (mbps >= 10) return "good";
  if (mbps >= 2) return "ok";
  return "bad";
}
