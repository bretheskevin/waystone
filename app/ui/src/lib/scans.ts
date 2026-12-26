import type { ConflictEntry, SaveRow, Target, TargetScan } from "./types";

export function findTarget(targets: Target[] | undefined, id: number | undefined): Target | undefined {
  return targets?.find((t) => t.id === id);
}

export function scanRows(scans: TargetScan[] | undefined): SaveRow[] {
  return (scans ?? []).flatMap((s) => s.rows);
}

// Target ids are config indexes: removing one shifts every later id down by one.
export function shiftedTargetId(id: number, removed: number): number | null {
  if (id === removed) return null;
  return id > removed ? id - 1 : id;
}

function retarget<T extends { targetId: number }>(items: T[], removed: number): T[] {
  return items.flatMap((item) => {
    const targetId = shiftedTargetId(item.targetId, removed);
    return targetId == null ? [] : [{ ...item, targetId }];
  });
}

export function scansWithoutTarget(scans: TargetScan[], removed: number): TargetScan[] {
  return retarget(scans, removed).map((s) => ({
    ...s,
    rows: s.rows.map((r) => ({ ...r, targetId: s.targetId })),
    conflicts: s.conflicts.map((c) => ({ ...c, targetId: s.targetId })),
  }));
}

export function conflictsWithoutTarget(conflicts: ConflictEntry[], removed: number): ConflictEntry[] {
  return retarget(conflicts, removed);
}
