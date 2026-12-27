import { describe, expect, it } from "vitest";
import { TILE_COLORS, initials, tileColor } from "./tiles";

describe("tileColor", () => {
  it("returns the same colour for the same key", () => {
    expect(tileColor("0100F2C0115B6000")).toBe(tileColor("0100F2C0115B6000"));
  });

  it("only returns colours from the tile palette", () => {
    expect(TILE_COLORS).toContain(tileColor("pokemon-emerald"));
  });

  it("spreads ten keys over at least four colours", () => {
    const keys = [
      "pokemon-emerald",
      "0100152000022000",
      "0100F2C0115B6000",
      "pokemon-heartgold",
      "metroid-fusion",
      "010074F013262000",
      "the-minish-cap",
      "0100A6301214E000",
      "golden-sun",
      "0100C2500FC20000",
    ];
    expect(new Set(keys.map(tileColor)).size).toBeGreaterThanOrEqual(4);
  });
});

describe("initials", () => {
  it("takes the first letter of the first two words", () => {
    expect(initials("Animal Crossing: New Horizons")).toBe("AC");
  });

  it("keeps a trailing number", () => {
    expect(initials("Splatoon 3")).toBe("S3");
  });

  it("takes the first two characters of a single CJK word", () => {
    expect(initials("ポケモン")).toBe("ポケ");
  });

  it("uppercases a single latin word to two letters", () => {
    expect(initials("tetris")).toBe("TE");
  });

  it("returns a placeholder for an empty name", () => {
    expect(initials("  ")).toBe("?");
  });
});
