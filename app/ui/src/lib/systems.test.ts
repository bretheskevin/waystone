import { describe, expect, it } from "vitest";
import { systemLabel, systemShort } from "./systems";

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
