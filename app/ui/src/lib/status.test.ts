import { describe, expect, it } from "vitest";
import type { StatusKind } from "./types";
import { statusLabel, statusSentence, statusTone } from "./status";

const KINDS: StatusKind[] = ["inSync", "ahead", "behind", "conflict", "error", "unknown", "checking"];

describe("statusLabel", () => {
  it.each(KINDS)("maps %s to sentence-case text that is not the raw key", (kind) => {
    const label = statusLabel({ kind });
    expect(label).not.toBe(kind);
    expect(label).not.toMatch(/[a-z][A-Z]/);
    expect(label[0]).toBe(label[0].toUpperCase());
    expect(label.slice(1)).toBe(label.slice(1).toLowerCase());
  });

  it("says on server only for a remote-only save", () => {
    expect(statusLabel({ kind: "behind" }, true)).toBe("On server only");
  });
});

describe("statusTone", () => {
  it("colours push and pull as sync, conflicts as warning and errors as error", () => {
    expect(statusTone({ kind: "ahead" })).toBe("sync");
    expect(statusTone({ kind: "behind" })).toBe("sync");
    expect(statusTone({ kind: "conflict" })).toBe("warning");
    expect(statusTone({ kind: "error" })).toBe("error");
    expect(statusTone({ kind: "inSync" })).toBe("muted");
  });

  it("colours a remote-only save as sync whatever its status", () => {
    expect(statusTone({ kind: "inSync" }, true)).toBe("sync");
  });
});

describe("statusSentence", () => {
  it("explains an ahead save plainly", () => {
    expect(statusSentence({ kind: "ahead" }, false)).toBe("Your save on this PC is newer than the server's.");
  });

  it("uses the backend message for errors", () => {
    expect(statusSentence({ kind: "error", message: "Folder not found." }, false)).toBe("Folder not found.");
  });
});
