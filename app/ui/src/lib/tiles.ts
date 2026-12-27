// Flat tile fills. White initials stay at or above 4.5:1 contrast on each.
export const TILE_COLORS = [
  "#4F46E5",
  "#3730A3",
  "#4338CA",
  "#0891B2",
  "#0E7490",
  "#15803D",
  "#B45309",
  "#52525B",
] as const;

export type TileColor = (typeof TILE_COLORS)[number];

// FNV-1a over UTF-16 code units: stable across runs and platforms.
function hash(key: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < key.length; i++) {
    h ^= key.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

export function tileColor(groupKey: string): TileColor {
  return TILE_COLORS[hash(groupKey) % TILE_COLORS.length];
}

const WORD_SPLIT = /[\s:;,.!?/\\()[\]{}"'_\-\u2013\u2014]+/u;

export function initials(name: string): string {
  const words = name.split(WORD_SPLIT).filter(Boolean);
  if (words.length === 0) return "?";
  if (words.length === 1) return Array.from(words[0]).slice(0, 2).join("").toUpperCase();
  return words
    .slice(0, 2)
    .map((w) => Array.from(w)[0])
    .join("")
    .toUpperCase();
}
