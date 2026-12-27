const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/;
// History versions and snapshots are named by a compact UTC time: `20260907T143100Z`, with
// milliseconds (`20260907T143100.123Z`) for the snapshots this PC takes.
const COMPACT_UTC = /^(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})(\.\d+)?Z$/;

function pad(n: number): string {
  return n.toString().padStart(2, "0");
}

function toRfc3339(value: string): string | null {
  if (RFC3339.test(value)) return value;
  const m = COMPACT_UTC.exec(value);
  return m ? `${m[1]}-${m[2]}-${m[3]}T${m[4]}:${m[5]}:${m[6]}${m[7] ?? ""}Z` : null;
}

export function formatTime(value: string | null | undefined): string {
  if (!value) return "Never";
  const iso = toRfc3339(value);
  if (!iso) return value;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return value;
  return `${MONTHS[d.getMonth()]} ${d.getDate()}, ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let v = bytes / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(1)} ${units[i]}`;
}

// "1 save", "3 saves": `word` takes an "s" for any count but one.
export function countOf(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

export function shortHash(hash: string): string {
  return hash.slice(0, 8);
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

// A device as people read it: generated UUID ids shortened to their first block, named ids
// ("switch-oled") as they are, and no id (this device's own head) as this PC.
export function deviceName(deviceId: string | null, thisDevice?: string): string {
  if (!deviceId || deviceId === thisDevice) return "this PC";
  return UUID.test(deviceId) ? shortHash(deviceId) : deviceId;
}

// A server URL as the sidebar shows it: host and path, without the scheme or any user:password.
export function displayHost(url: string): string {
  try {
    const u = new URL(url);
    return u.host + (u.pathname === "/" ? "" : u.pathname);
  } catch {
    return url;
  }
}
