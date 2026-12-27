import type { CommandError, ErrorCode } from "./types";

const CODES: ErrorCode[] = ["vaultExists", "passphraseRequired", "locked", "offline", "invalid", "notFound", "failed"];

const FALLBACK: Record<ErrorCode, string> = {
  vaultExists: "This server already has saves. Enter its passphrase to join it.",
  passphraseRequired: "Enter the passphrase for this server.",
  locked: "Waystone is locked. Enter your passphrase to continue.",
  offline: "Can't reach the server. Check your connection and try again.",
  invalid: "Some fields need fixing.",
  notFound: "That item no longer exists. Rescan and try again.",
  failed: "Something went wrong. The details are in the log folder.",
};

export function isCommandError(value: unknown): value is CommandError {
  if (typeof value !== "object" || value === null) return false;
  const v = value as { code?: unknown; message?: unknown };
  return typeof v.code === "string" && CODES.includes(v.code as ErrorCode) && typeof v.message === "string";
}

export function toCommandError(value: unknown): CommandError {
  if (isCommandError(value)) return value;
  if (value instanceof Error) return { code: "failed", message: value.message };
  if (typeof value === "string") return { code: "failed", message: value };
  return { code: "failed", message: "" };
}

export function errorMessage(value: unknown): string {
  const err = toCommandError(value);
  return err.message.trim() || FALLBACK[err.code];
}
