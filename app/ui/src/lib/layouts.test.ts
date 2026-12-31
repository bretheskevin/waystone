import { describe, expect, it } from "vitest";
import { describeLayout, folderRefusal, seedSystems } from "./layouts";
import type { AdapterInfo } from "./types";

describe("describeLayout", () => {
  it("names JKSV saves for Switch", () => {
    expect(describeLayout("jksv", "switch")).toBe("JKSV saves for Switch");
  });

  it("names JKSV saves without a system when it is not settled", () => {
    expect(describeLayout("jksv", null)).toBe("JKSV saves");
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

describe("folderRefusal", () => {
  it("says why each unusable folder is refused", () => {
    expect(folderRefusal({ kind: "empty" })).toBe(
      "No saves or ROMs found in this folder. Choose the folder that holds them.",
    );
    expect(folderRefusal({ kind: "missing" })).toBe("Waystone can't find this folder.");
    expect(folderRefusal({ kind: "unreadable", error: "Permission denied" })).toBe(
      "Waystone can't open this folder: Permission denied",
    );
  });
});

describe("seedSystems", () => {
  const adapter = (over: Partial<AdapterInfo>): AdapterInfo => ({
    id: "mgba",
    label: "mGBA",
    needsSystem: true,
    fixedSystem: null,
    usesPresets: false,
    systems: ["gba", "gbc", "gb"],
    ...over,
  });

  it("offers the layout's systems, the stored one included", () => {
    expect(seedSystems(adapter({}), "gbc")).toEqual(["gba", "gbc", "gb"]);
  });

  it("keeps a stored system the layout doesn't list, after its own", () => {
    expect(seedSystems(adapter({ id: "jksv", systems: ["switch"] }), "3ds")).toEqual(["switch", "3ds"]);
  });

  it("has no system for a ROM-keyed layout, even one stored with a system", () => {
    expect(seedSystems(adapter({ id: "rom_keyed", needsSystem: false, systems: [] }), "gba")).toEqual([]);
  });

  it("keeps the stored system of a layout the catalog doesn't know", () => {
    expect(seedSystems(undefined, "nds")).toEqual(["nds"]);
    expect(seedSystems(undefined, undefined)).toEqual([]);
  });
});
