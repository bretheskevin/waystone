import { describe, expect, it } from "vitest";
import { slotLabel, sourceLine, systemLabel, systemShort } from "./systems";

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

describe("slotLabel", () => {
  it("hides a game's main save, the one every game has", () => {
    expect(slotLabel("battery")).toBeNull();
    expect(slotLabel("main")).toBeNull();
  });

  it("names the other saves in plain words", () => {
    expect(slotLabel("slot-2")).toBe("Slot 2");
    expect(slotLabel("dsiware")).toBe("DSiWare");
    expect(slotLabel("dsiware-3")).toBe("DSiWare 3");
    expect(slotLabel("device")).toBe("Device save");
  });

  it("shows an unknown slot as it is", () => {
    expect(slotLabel("extra")).toBe("extra");
  });
});
