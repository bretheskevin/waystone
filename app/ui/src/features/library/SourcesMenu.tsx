import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ChevronDown } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useSelection } from "@/features/shell/selection";
import { SYNC_MODES, useSyncStore, useSyncing } from "@/features/sync/syncStore";
import { api, logUi } from "@/lib/api";
import { reportFailure } from "@/lib/notify";
import { keys, refreshDetected, refreshLibrary, resetPerTargetCaches } from "@/lib/queries";
import { conflictsWithoutTarget, scansWithoutTarget } from "@/lib/scans";
import type { ConflictScan, SaveRow, Target, TargetScan } from "@/lib/types";

type Props = {
  targets: Target[];
  rows: SaveRow[];
  onAdd: () => void;
  onEdit: (t: Target) => void;
};

// "Sources": one submenu per source (sync it, edit, rescan, remove), then Add source.
export function SourcesMenu({ targets, rows, onAdd, onEdit }: Props) {
  const qc = useQueryClient();
  const syncing = useSyncing();
  const [removing, setRemoving] = useState<Target | null>(null);
  const count = (id: number) => rows.filter((r) => r.targetId === id).length;

  const remove = useMutation({
    mutationFn: (t: Target) => api.removeTarget(t.id),
    // Target ids are indexes: every cached id after the removed one moves down by one.
    onSuccess: async (list, t) => {
      logUi("info", `source removed (id=${t.id})`);
      // A scan still running would answer with the old ids: it is cancelled now and run again.
      const running = [keys.scans, keys.conflicts].filter((queryKey) => qc.isFetching({ queryKey }) > 0);
      await Promise.all(running.map((queryKey) => qc.cancelQueries({ queryKey })));
      qc.setQueryData(keys.targets, list);
      qc.setQueryData<TargetScan[]>(keys.scans, (old) => old && scansWithoutTarget(old, t.id));
      qc.setQueryData<ConflictScan>(
        keys.conflicts,
        (old) => old && { ...old, conflicts: conflictsWithoutTarget(old.conflicts, t.id) },
      );
      running.forEach((queryKey) => qc.invalidateQueries({ queryKey }));
      resetPerTargetCaches(qc);
      refreshDetected(qc);
      useSelection.getState().targetRemoved(t.id);
      toast.success(`Removed ${t.name}.`);
    },
    onError: (err, t) => reportFailure(`source remove (id=${t.id})`, err),
  });

  const rescan = useMutation({
    mutationFn: (t: Target) => api.scanTarget(t.id),
    // The source list it ran against: a removal or an edit meanwhile can give its id to another source.
    onMutate: () => qc.getQueryData<Target[]>(keys.targets),
    onSuccess: (scan, t, targetsAtStart) => {
      if (qc.getQueryData<Target[]>(keys.targets) !== targetsAtStart) {
        logUi("info", `source rescan dropped, the sources changed while it ran (id=${t.id})`);
        refreshLibrary(qc);
        return;
      }
      logUi("info", `source rescanned (id=${t.id}, rows=${scan.rows.length}, error=${scan.error !== null})`);
      qc.setQueryData<TargetScan[]>(keys.scans, (old) =>
        old ? old.map((s) => (s.targetId === scan.targetId ? scan : s)) : [scan],
      );
      qc.invalidateQueries({ queryKey: keys.conflicts });
    },
    onError: (err, t) => reportFailure(`source rescan (id=${t.id})`, err),
  });

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="outline">
            Sources
            <ChevronDown />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="min-w-48">
          {targets.map((t) => (
            <DropdownMenuSub key={t.id}>
              <DropdownMenuSubTrigger>
                <span className="flex-1 truncate">{t.name}</span>
                <span className="text-muted-foreground tabular">{count(t.id)}</span>
              </DropdownMenuSubTrigger>
              <DropdownMenuSubContent>
                {SYNC_MODES.map(({ mode, verb }) => (
                  <DropdownMenuItem
                    key={mode}
                    disabled={syncing}
                    onSelect={() => useSyncStore.getState().start({ kind: "target", id: t.id }, mode)}
                  >
                    {verb}
                  </DropdownMenuItem>
                ))}
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={() => onEdit(t)}>Edit</DropdownMenuItem>
                <DropdownMenuItem onSelect={() => rescan.mutate(t)}>Rescan</DropdownMenuItem>
                <DropdownMenuItem variant="destructive" onSelect={() => setRemoving(t)}>
                  Remove
                </DropdownMenuItem>
              </DropdownMenuSubContent>
            </DropdownMenuSub>
          ))}
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={onAdd}>Add source</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>

      <ConfirmDialog
        open={!!removing}
        title={`Remove ${removing?.name ?? ""}?`}
        description="Waystone stops syncing this folder. The save files stay on this PC and on the server."
        confirmLabel="Remove source"
        cancelLabel="Keep it"
        variant="destructive"
        onConfirm={() => removing && remove.mutate(removing)}
        onCancel={() => setRemoving(null)}
      />
    </>
  );
}
