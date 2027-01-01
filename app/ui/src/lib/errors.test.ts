import { describe, expect, it } from "vitest";
import { errorMessage, isCommandError, toCommandError } from "./errors";

describe("toCommandError", () => {
  it("keeps a command error as is", () => {
    const err = { code: "offline", message: "Can't reach your Waystone server." };
    expect(toCommandError(err)).toEqual(err);
  });

  it("keeps a no_user error as is", () => {
    const err = { code: "no_user", message: "pick a user first" };
    expect(toCommandError(err)).toEqual(err);
  });

  it("wraps an Error into a failed command error", () => {
    expect(toCommandError(new Error("boom"))).toEqual({ code: "failed", message: "boom" });
  });

  it("wraps a string", () => {
    expect(toCommandError("nope")).toEqual({ code: "failed", message: "nope" });
  });
});

describe("errorMessage", () => {
  it("uses the backend message when there is one", () => {
    expect(errorMessage({ code: "invalid", message: "Name is required." })).toBe("Name is required.");
  });

  it("falls back to readable text per code, never the code itself", () => {
    expect(errorMessage({ code: "offline", message: "" })).toBe(
      "Can't reach the server. Check your connection and try again.",
    );
    expect(errorMessage({ code: "notFound", message: "" })).not.toContain("notFound");
  });
});

describe("isCommandError", () => {
  it("recognises the error shape", () => {
    expect(isCommandError({ code: "locked", message: "x" })).toBe(true);
    expect(isCommandError({ code: "weird", message: "x" })).toBe(false);
  });

  it("no longer knows the removed encryption codes", () => {
    expect(isCommandError({ code: "vaultExists", message: "x" })).toBe(false);
    expect(isCommandError({ code: "passphraseRequired", message: "x" })).toBe(false);
  });

  it("falls back to a sign-in message when not signed in", () => {
    expect(errorMessage({ code: "locked", message: "" })).toBe("You are signed out. Sign in to continue.");
  });
});
