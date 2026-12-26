/* eslint-disable react-refresh/only-export-components */
import { createContext, useContext, useMemo, useState, type ReactNode } from "react";

export type SaveRef = { targetId: number; groupKey: string };

type SelectionCtx = {
  selected: SaveRef | null;
  setSelected: (s: SaveRef | null) => void;
};

const Ctx = createContext<SelectionCtx | null>(null);

export function SelectionProvider({ children }: { children: ReactNode }) {
  const [selected, setSelected] = useState<SaveRef | null>(null);
  const value = useMemo(() => ({ selected, setSelected }), [selected]);
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useSelection(): SelectionCtx {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error("useSelection outside SelectionProvider");
  return ctx;
}

export function sameSave(a: SaveRef | null, b: SaveRef | null): boolean {
  return !!a && !!b && a.targetId === b.targetId && a.groupKey === b.groupKey;
}
