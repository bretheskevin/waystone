import type { StatusKind, TargetStatus } from "./types";

export type StatusTone = "muted" | "sync" | "warning" | "error";

const LABELS: Record<StatusKind, string> = {
  inSync: "In sync",
  ahead: "Push needed",
  behind: "Pull needed",
  conflict: "Conflict",
  error: "Error",
  unknown: "Not checked",
  checking: "Checking",
};

const TONES: Record<StatusKind, StatusTone> = {
  inSync: "muted",
  ahead: "sync",
  behind: "sync",
  conflict: "warning",
  error: "error",
  unknown: "muted",
  checking: "muted",
};

export const TONE_CLASS: Record<StatusTone, string> = {
  muted: "text-subtle-foreground",
  sync: "text-sync",
  warning: "text-warning",
  error: "text-destructive",
};

export function statusLabel(status: TargetStatus, remoteOnly = false): string {
  if (remoteOnly) return "On server only";
  return LABELS[status.kind] ?? LABELS.unknown;
}

export function statusTone(status: TargetStatus, remoteOnly = false): StatusTone {
  if (remoteOnly) return "sync";
  return TONES[status.kind] ?? "muted";
}

export function statusSentence(status: TargetStatus, remoteOnly: boolean): string {
  if (remoteOnly) return "This save is on the server but not on this PC yet. Pull it to play here.";
  switch (status.kind) {
    case "inSync":
      return "This PC and the server have the same save.";
    case "ahead":
      return "Your save on this PC is newer than the server's.";
    case "behind":
      return "The server has a newer save than this PC.";
    case "conflict":
      return "This PC and another device both changed this save. Choose which one to keep.";
    case "error":
      return status.message || "This save could not be checked. Try a rescan.";
    case "checking":
      return "Checking this save against the server.";
    default:
      return "This save has not been compared with the server yet.";
  }
}
