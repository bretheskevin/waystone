import { create } from "zustand";
import { shiftedTargetId } from "@/lib/scans";

export type SaveRef = { targetId: number; groupKey: string };

type SelectionState = {
  selected: SaveRef | null;
  setSelected: (s: SaveRef | null) => void;
  targetRemoved: (removed: number) => void;
};

export const useSelection = create<SelectionState>()((set) => ({
  selected: null,
  setSelected: (selected) => set({ selected }),
  targetRemoved: (removed) =>
    set(({ selected }) => {
      if (!selected) return {};
      const targetId = shiftedTargetId(selected.targetId, removed);
      return { selected: targetId == null ? null : { ...selected, targetId } };
    }),
}));

export const useSelectedSave = () => useSelection((s) => s.selected);

export function sameSave(a: SaveRef | null, b: SaveRef | null): boolean {
  return !!a && !!b && a.targetId === b.targetId && a.groupKey === b.groupKey;
}
