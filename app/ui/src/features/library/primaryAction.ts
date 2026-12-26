import type { SaveRow } from "@/lib/types";

export type PrimaryAction = { kind: "push" | "pull" | "resolve"; label: string };

export function primaryAction(row: SaveRow): PrimaryAction | null {
  if (row.remoteOnly || row.status.kind === "behind") return { kind: "pull", label: "Pull this save" };
  if (row.status.kind === "ahead") return { kind: "push", label: "Push this save" };
  if (row.status.kind === "conflict") return { kind: "resolve", label: "Resolve conflict" };
  return null;
}
