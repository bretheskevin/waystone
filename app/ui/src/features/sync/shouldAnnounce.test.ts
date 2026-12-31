import { describe, expect, it } from "vitest";
import type { SyncSummary } from "@/lib/types";
import { shouldAnnounce } from "./shouldAnnounce";

const summary = (over: Partial<SyncSummary> = {}): SyncSummary => ({
  pushed: 0,
  pulled: 0,
  inSync: 12,
  conflicts: 0,
  errors: 0,
  errorMessages: [],
  cancelled: false,
  headline: "12 synced.",
  auto: false,
  ...over,
});

describe("shouldAnnounce", () => {
  it("stays silent for an automatic run that only found saves in sync", () => {
    expect(shouldAnnounce(summary({ auto: true }))).toBe(false);
  });

  it("announces an automatic run that pushed a save", () => {
    expect(shouldAnnounce(summary({ auto: true, pushed: 1 }))).toBe(true);
  });

  it("announces an automatic run that hit a conflict or an error", () => {
    expect(shouldAnnounce(summary({ auto: true, conflicts: 1 }))).toBe(true);
    expect(shouldAnnounce(summary({ auto: true, errors: 1 }))).toBe(true);
  });

  it("announces a cancelled automatic run", () => {
    expect(shouldAnnounce(summary({ auto: true, cancelled: true }))).toBe(true);
  });

  it("announces a manual run even when nothing changed", () => {
    expect(shouldAnnounce(summary())).toBe(true);
  });
});
