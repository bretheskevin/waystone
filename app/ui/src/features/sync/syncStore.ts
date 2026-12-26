import { create } from "zustand";
import { api, logUi } from "@/lib/api";
import { reportFailure } from "@/lib/notify";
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

// A cancel asked for earlier in the run (even while it was still planning) stays shown.
const cancelling = (run: SyncRun | null) => run?.cancelling ?? false;

// Progress events arrive many times a second: components subscribe to the slice they render.
export const useSyncStore = create<SyncState>()((set, get) => ({
  run: null,
  // One run at a time, whatever started it (a button, a menu, Enter on a tile): the backend
  // refuses a second one, and that refusal must not clear the strip of the run in progress.
  start: (selection, mode) => {
    if (get().run) {
      logUi("info", `sync start ignored, a sync is running (selection=${selection.kind}, mode=${mode})`);
      return;
    }
    logUi("info", `sync start requested (selection=${selection.kind}, mode=${mode})`);
    set({ run: IDLE_RUN });
    api.startSync(selection, mode).catch((err) => {
      set({ run: null });
      reportFailure("sync start", err);
    });
  },
  cancel: () => {
    logUi("info", "sync cancel requested");
    set(({ run }) => ({ run: run && { ...run, cancelling: true } }));
    api.cancelSync().catch((err) => reportFailure("sync cancel", err));
  },
  started: (total) => set(({ run }) => ({ run: { total, item: null, cancelling: cancelling(run) } })),
  progressed: (item) => set(({ run }) => ({ run: { total: item.total, item, cancelling: cancelling(run) } })),
  finished: () => set({ run: null }),
}));

export const useSyncing = () => useSyncStore((s) => s.run !== null);
