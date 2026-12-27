import { describe, expect, it } from "vitest";
import { row, scan } from "@/test/api-mock";
import type { ConflictEntry } from "./types";
import { conflictsWithoutTarget, scanRows, scansWithoutTarget, shiftedTargetId } from "./scans";

const conflict = (targetId: number): ConflictEntry => ({
  targetId,
  label: "Save",
  saveKey: "k",
  local: { hash: "a", mtime: "2026-12-25T10:00:00Z", deviceId: "pc" },
  remote: { hash: "b", mtime: "2026-12-24T10:00:00Z", deviceId: "switch" },
  remoteHash: "b",
  headMtime: "2026-12-24T10:00:00Z",
});

describe("shiftedTargetId", () => {
  it("drops the removed id and moves later ids down", () => {
    expect(shiftedTargetId(0, 1)).toBe(0);
    expect(shiftedTargetId(1, 1)).toBeNull();
    expect(shiftedTargetId(2, 1)).toBe(1);
  });
});

describe("scansWithoutTarget", () => {
  it("drops the removed source and renumbers the rows and conflicts of the later ones", () => {
    const scans = [
      scan([row({ targetId: 0, groupKey: "a" })]),
      scan([row({ targetId: 1, groupKey: "b" })]),
      scan([row({ targetId: 2, groupKey: "c" })], { conflicts: [conflict(2)] }),
    ];

    const next = scansWithoutTarget(scans, 1);

    expect(next.map((s) => s.targetId)).toEqual([0, 1]);
    expect(scanRows(next).map((r) => [r.targetId, r.groupKey])).toEqual([
      [0, "a"],
      [1, "c"],
    ]);
    expect(next[1].conflicts[0].targetId).toBe(1);
  });
});

describe("conflictsWithoutTarget", () => {
  it("drops the removed source's conflicts and renumbers the later ones", () => {
    expect(conflictsWithoutTarget([conflict(0), conflict(1), conflict(3)], 1).map((c) => c.targetId)).toEqual([0, 2]);
  });
});
