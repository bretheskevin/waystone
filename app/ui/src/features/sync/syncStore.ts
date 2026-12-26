import { toast } from "sonner";
import { create } from "zustand";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import type { SyncItem, SyncMode, SyncSelection } from "@/lib/types";

export type SyncRun = { total: number; item: SyncItem | null; cancelling: boolean };

// The run modes every sync menu offers, in this order.
export const SYNC_MODES: { mode: SyncMode; verb: string }[] = [
  { mode: "sync", verb: "Sync" },
  { mode: "push", verb: "Push" },
  { mode: "pull", verb: "Pull" },
];

type SyncState = {
  run: SyncRun | null;
  start: (selection: SyncSelection, mode: SyncMode) => void;
  cancel: () => void;
  started: (total: number) => void;
  progressed: (item: SyncItem) => void;
  finished: () => void;
};

const IDLE_RUN: SyncRun = { total: 0, item: null, cancelling: false };

// Progress events arrive many times a second: components subscribe to the slice they render.
export const useSyncStore = create<SyncState>()((set) => ({
  run: null,
  start: (selection, mode) => {
    logUi("info", `sync start requested (selection=${selection.kind}, mode=${mode})`);
    set({ run: IDLE_RUN });
    api.startSync(selection, mode).catch((err) => {
      set({ run: null });
      logUi("error", `sync start failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    });
  },
  cancel: () => {
    logUi("info", "sync cancel requested");
    set(({ run }) => ({ run: run && { ...run, cancelling: true } }));
    api.cancelSync().catch((err) => {
      logUi("error", `sync cancel failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    });
  },
  started: (total) => set({ run: { ...IDLE_RUN, total } }),
  progressed: (item) => set(({ run }) => ({ run: { total: item.total, item, cancelling: run?.cancelling ?? false } })),
  finished: () => set({ run: null }),
}));

export const useSyncing = () => useSyncStore((s) => s.run !== null);
