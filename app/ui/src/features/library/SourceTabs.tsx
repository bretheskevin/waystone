import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Ellipsis } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useSelection } from "@/features/shell/selection";
import { SYNC_MODES, useSyncStore, useSyncing } from "@/features/sync/syncStore";
import { api, logUi } from "@/lib/api";
import { reportFailure } from "@/lib/notify";
import { keys, refreshDetected, refreshLibrary, resetPerTargetCaches } from "@/lib/queries";
import { conflictsWithoutTarget, scansWithoutTarget, shiftedTargetId } from "@/lib/scans";
import type { ConflictScan, SaveRow, Target, TargetScan } from "@/lib/types";
import { cn } from "@/lib/utils";

type Props = {
  targets: Target[];
  rows: SaveRow[];
  active: number | "all";
  onChange: (v: number | "all") => void;
  onEdit: (t: Target) => void;
};

const chip = (on: boolean) =>
  cn(
    "h-8 rounded-md px-4 text-caption transition-[color,background-color,border-color] duration-150 outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50",
    on ? "bg-foreground font-medium text-background" : "border border-input text-soft-foreground hover:bg-raised",
  );

export function SourceTabs({ targets, rows, active, onChange, onEdit }: Props) {
  const qc = useQueryClient();
  const syncing = useSyncing();
  const [removing, setRemoving] = useState<Target | null>(null);
  const count = (id: number | "all") => (id === "all" ? rows.length : rows.filter((r) => r.targetId === id).length);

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
      qc.setQueryData<ConflictScan>(keys.conflicts, (old) => old && { ...old, conflicts: conflictsWithoutTarget(old.conflicts, t.id) });
      running.forEach((queryKey) => qc.invalidateQueries({ queryKey }));
      resetPerTargetCaches(qc);
      refreshDetected(qc);
      useSelection.getState().targetRemoved(t.id);
      if (active !== "all") onChange(shiftedTargetId(active, t.id) ?? "all");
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
      <div className="flex flex-wrap items-center gap-2 border-b border-border px-7 pb-4">
        <div role="tablist" aria-label="Sources" className="contents">
          <button
            type="button"
            role="tab"
            aria-selected={active === "all"}
            className={chip(active === "all")}
            onClick={() => onChange("all")}
          >
            All <span className={cn("ml-1 tabular", active === "all" ? "text-background/60" : "text-subtle-foreground")}>{count("all")}</span>
          </button>
          {targets.map((t) => (
            <div key={t.id} role="none" className="flex items-center">
              <button
                type="button"
                role="tab"
                aria-selected={active === t.id}
                className={chip(active === t.id)}
                onClick={() => onChange(t.id)}
              >
                {t.name}{" "}
                <span className={cn("ml-1 tabular", active === t.id ? "text-background/60" : "text-subtle-foreground")}>
                  {count(t.id)}
                </span>
              </button>
              <DropdownMenu>
                <DropdownMenuTrigger
                  aria-label={`Options for ${t.name}`}
                  className="ml-0.5 flex size-8 items-center justify-center rounded-md text-muted-foreground transition-colors duration-150 outline-none hover:bg-raised hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                  <Ellipsis className="size-4" />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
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
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          ))}
        </div>
      </div>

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
