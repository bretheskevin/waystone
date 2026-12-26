/* eslint-disable react-refresh/only-export-components */
import { useQueryClient } from "@tanstack/react-query";
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { toast } from "sonner";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { keys } from "@/lib/queries";
import type { SyncItem, SyncMode, SyncSelection, SyncSummary } from "@/lib/types";

export type SyncRun = { total: number; item: SyncItem | null; cancelling: boolean };

type SyncCtx = {
  run: SyncRun | null;
  start: (selection: SyncSelection, mode: SyncMode) => void;
  cancel: () => void;
};

const Ctx = createContext<SyncCtx | null>(null);

function SummaryErrors({ messages }: { messages: string[] }) {
  return (
    <details className="mt-1">
      <summary className="cursor-pointer text-muted-foreground">
        {messages.length === 1 ? "Show the error" : `Show ${messages.length} errors`}
      </summary>
      <ul className="mt-2 flex flex-col gap-1">
        {messages.map((m) => (
          <li key={m} className="text-destructive">
            {m}
          </li>
        ))}
      </ul>
    </details>
  );
}

function announce(summary: SyncSummary) {
  const description = summary.errorMessages.length ? <SummaryErrors messages={summary.errorMessages} /> : undefined;
  if (summary.errors > 0) toast.error(summary.headline, { description, duration: 12_000 });
  else if (summary.cancelled || summary.conflicts > 0) toast.warning(summary.headline, { description });
  else toast.success(summary.headline);
}

export function SyncProvider({ children }: { children: ReactNode }) {
  const qc = useQueryClient();
  const [run, setRun] = useState<SyncRun | null>(null);

  useEffect(() => {
    const unlisteners: Promise<() => void>[] = [
      api.listen("sync://started", (p) => setRun({ total: p.total, item: null, cancelling: false })),
      api.listen("sync://item", (p) => setRun((r) => ({ total: p.total, item: p, cancelling: r?.cancelling ?? false }))),
      api.listen("sync://finished", (summary) => {
        setRun(null);
        announce(summary);
        qc.invalidateQueries({ queryKey: keys.scans });
        qc.invalidateQueries({ queryKey: keys.conflicts });
      }),
    ];
    return () => {
      unlisteners.forEach((p) => p.then((off) => off()).catch(() => {}));
    };
  }, [qc]);

  const start = useCallback((selection: SyncSelection, mode: SyncMode) => {
    logUi("info", `sync start requested (selection=${selection.kind}, mode=${mode})`);
    setRun({ total: 0, item: null, cancelling: false });
    api.startSync(selection, mode).catch((err) => {
      setRun(null);
      logUi("error", `sync start failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    });
  }, []);

  const cancel = useCallback(() => {
    setRun((r) => (r ? { ...r, cancelling: true } : r));
    api.cancelSync().catch((err) => toast.error(errorMessage(err)));
  }, []);

  const value = useMemo(() => ({ run, start, cancel }), [run, start, cancel]);
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useSync(): SyncCtx {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error("useSync outside SyncProvider");
  return ctx;
}
