import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useCallback, useState } from "react";
import { toast } from "sonner";
import { useSyncing } from "@/features/sync/syncStore";
import { logUi } from "@/lib/api";
import { reportFailure } from "@/lib/notify";
import { refreshLibrary } from "@/lib/queries";
import type { ScopedItem } from "./useSaveScope";

type Options<T> = {
  restore: (item: T) => Promise<void>;
  listKey: (id: number) => readonly unknown[];
  logLine: (item: T) => string;
  successText: (item: T) => string;
  what: string;
};

// Restore with a confirmation first: `ask` opens it, `confirm` runs the restore.
export function useRestore<T extends ScopedItem>({ restore, listKey, logLine, successText, what }: Options<T>) {
  const qc = useQueryClient();
  // A restore and a sync write the same saves: the backend runs one at a time.
  const syncing = useSyncing();
  const [pending, setPending] = useState<T | null>(null);
  const mutation = useMutation({
    mutationFn: restore,
    onSuccess: (_, item) => {
      logUi("info", logLine(item));
      toast.success(successText(item));
      refreshLibrary(qc);
      qc.invalidateQueries({ queryKey: listKey(item.targetId) });
    },
    onError: (err) => reportFailure(`${what} restore`, err),
  });

  const { mutate } = mutation;
  const cancel = useCallback(() => setPending(null), []);
  const confirm = useCallback(() => {
    if (pending) mutate(pending);
  }, [pending, mutate]);

  return {
    pending,
    busy: mutation.isPending || syncing,
    ask: setPending,
    dialog: { open: pending !== null, confirmLabel: "Restore", onConfirm: confirm, onCancel: cancel },
  };
}
