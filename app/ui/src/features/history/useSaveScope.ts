import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useSelection } from "@/features/shell/selection";
import { useScans, useTargets } from "@/lib/queries";

// Source + save the History and Snapshots screens look at. Defaults to the
// save selected in the library, then to the first source.
export function useSaveScope<T extends { saveKey: string; label: string }>(
  queryKey: (id: number) => readonly unknown[],
  load: (id: number) => Promise<T[]>,
) {
  const targets = useTargets();
  const scans = useScans();
  const { selected } = useSelection();
  const [pickedTarget, setPickedTarget] = useState<number | null>(null);
  const [pickedSave, setPickedSave] = useState<string | null>(null);

  const list = targets.data ?? [];
  const targetId = pickedTarget ?? selected?.targetId ?? list[0]?.id ?? null;
  const query = useQuery({
    queryKey: queryKey(targetId ?? -1),
    queryFn: () => load(targetId as number),
    enabled: targetId != null,
  });
  const items = query.data ?? [];
  const names = new Map(
    (scans.data ?? []).flatMap((s) => s.rows).filter((r) => r.targetId === targetId).map((r) => [r.groupKey, r.name]),
  );
  const saves = [...new Map(items.map((e) => [e.saveKey, names.get(e.saveKey) ?? e.label])).entries()].map(
    ([key, label]) => ({ key, label }),
  );
  const fallback = selected?.targetId === targetId ? selected?.groupKey : null;
  const saveKey =
    [pickedSave, fallback, saves[0]?.key].find((k) => k && saves.some((s) => s.key === k)) ?? null;

  return {
    targets: list,
    targetId,
    setTarget: (id: number) => {
      setPickedTarget(id);
      setPickedSave(null);
    },
    saves,
    saveKey,
    setSave: setPickedSave,
    rows: items.filter((e) => e.saveKey === saveKey),
    query,
    saveName: saves.find((s) => s.key === saveKey)?.label ?? "",
  };
}
