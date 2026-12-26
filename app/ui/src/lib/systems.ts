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
