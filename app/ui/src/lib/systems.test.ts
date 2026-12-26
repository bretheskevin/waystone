import { describe, expect, it } from "vitest";
import { sourceLine, systemLabel, systemShort } from "./systems";

describe("systems", () => {
  it("gives a short tile label and a long panel label", () => {
    expect(systemShort("gba")).toBe("GBA");
    expect(systemLabel("gba")).toBe("Game Boy Advance");
    expect(systemShort("switch")).toBe("Switch");
  });

  it("uppercases an unknown system id", () => {
    expect(systemShort("pce")).toBe("PCE");
    expect(systemLabel("pce")).toBe("PCE");
  });
});

describe("sourceLine", () => {
  it("names the source and the system", () => {
    expect(sourceLine("RetroArch", "gba")).toBe("RetroArch, Game Boy Advance");
    expect(sourceLine("Lichii", "switch")).toBe("Lichii, Nintendo Switch");
  });

  it("does not repeat a source named after its system", () => {
    expect(sourceLine("Switch", "switch")).toBe("Switch");
    expect(sourceLine("nintendo switch", "switch")).toBe("nintendo switch");
    expect(sourceLine("3DS", "3ds")).toBe("3DS");
  });

  it("falls back to whichever part is known", () => {
    expect(sourceLine("", "gba")).toBe("Game Boy Advance");
    expect(sourceLine("Roms", "")).toBe("Roms");
  });
});
