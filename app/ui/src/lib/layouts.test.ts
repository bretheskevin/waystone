import { describe, expect, it } from "vitest";
import { describeLayout } from "./layouts";

describe("describeLayout", () => {
  it("names JKSV saves for Switch", () => {
    expect(describeLayout("jksv", "switch")).toBe("JKSV saves for Switch");
  });

  it("names Checkpoint saves for the settled system", () => {
    expect(describeLayout("checkpoint", "3ds")).toBe("Checkpoint saves for 3DS");
    expect(describeLayout("checkpoint", "switch")).toBe("Checkpoint saves for Switch");
  });

  it("names Checkpoint saves without a system when it is not settled", () => {
    expect(describeLayout("checkpoint", null)).toBe("Checkpoint saves");
  });

  it("names Lichii saves for Switch", () => {
    expect(describeLayout("lichii", "switch")).toBe("Lichii saves for Switch");
  });

  it("names mGBA saves with the system only when it is settled", () => {
    expect(describeLayout("mgba", "gbc")).toBe("mGBA saves for GBC");
    expect(describeLayout("mgba", null)).toBe("mGBA saves");
  });

  it("describes a TWiLight Menu++ SD card", () => {
    expect(describeLayout("twilight", null)).toBe("TWiLight Menu++ SD card: ROMs and their saves");
  });

  it("describes a ROM folder, with its saves beside the ROMs when found there", () => {
    expect(describeLayout("rom_keyed", null)).toBe("ROM folder");
    expect(describeLayout("rom_keyed", null, true)).toBe("ROM folder, saves next to the ROMs");
  });

  it("falls back to the catalog label for an unknown layout", () => {
    expect(describeLayout("future", null, false, "Future layout")).toBe("Future layout");
    expect(describeLayout("future", null)).toBe("future");
  });
});
