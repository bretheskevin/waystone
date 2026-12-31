const SYSTEMS: Record<string, [short: string, long: string]> = {
  switch: ["Switch", "Nintendo Switch"],
  "3ds": ["3DS", "Nintendo 3DS"],
  nds: ["NDS", "Nintendo DS"],
  gba: ["GBA", "Game Boy Advance"],
  gbc: ["GBC", "Game Boy Color"],
  gb: ["GB", "Game Boy"],
  nes: ["NES", "NES"],
  snes: ["SNES", "Super Nintendo"],
  md: ["MD", "Mega Drive"],
  sms: ["SMS", "Master System"],
  gg: ["GG", "Game Gear"],
  ngp: ["NGP", "Neo Geo Pocket"],
};

export function systemShort(id: string): string {
  return SYSTEMS[id]?.[0] ?? id.toUpperCase();
}

export function systemLabel(id: string): string {
  return SYSTEMS[id]?.[1] ?? id.toUpperCase();
}

// "Source, System" under a game's name, without repeating a source named after its system
// ("Switch", not "Switch, Nintendo Switch").
export function sourceLine(sourceName: string, system: string): string {
  const name = sourceName.trim();
  const long = systemLabel(system);
  const same = (label: string) => label.localeCompare(name, undefined, { sensitivity: "base" }) === 0;
  if (!system || same(long) || same(systemShort(system))) return name || long;
  return name ? `${name}, ${long}` : long;
}

// A save slot as people read it. "battery" (cartridge games) and "main" (Switch) are the one
// save every game has, so they are not shown; the others keep the backend's number.
export function slotLabel(slot: string): string | null {
  if (slot === "battery" || slot === "main") return null;
  if (slot === "device") return "Device save";
  if (slot === "dsiware") return "DSiWare";
  const m = /^(slot|dsiware)-(\d+)$/.exec(slot);
  if (m) return `${m[1] === "slot" ? "Slot" : "DSiWare"} ${m[2]}`;
  return slot;
}
