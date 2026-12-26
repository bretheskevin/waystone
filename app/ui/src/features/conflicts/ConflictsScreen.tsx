import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";
import { TileArt } from "@/components/TileArt";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatTime } from "@/lib/format";
import { keys, useConflicts, useScans, useTargets } from "@/lib/queries";
import type { ConflictEntry } from "@/lib/types";

const rowKey = (c: ConflictEntry) => `${c.targetId}/${c.saveKey}`;
const deviceName = (c: ConflictEntry) => c.remote.deviceId ?? "the server";

export function ConflictsScreen() {
  const qc = useQueryClient();
  const conflicts = useConflicts();
  const scans = useScans();
  const targets = useTargets();
  const [queued, setQueued] = useState<Set<string>>(new Set());
  const [confirm, setConfirm] = useState<ConflictEntry | null>(null);

  const rowFor = (c: ConflictEntry) =>
    scans.data?.flatMap((s) => s.rows).find((r) => r.targetId === c.targetId && r.groupKey === c.saveKey);
  const nameOf = (c: ConflictEntry) => rowFor(c)?.name ?? c.label;

  const resolve = useMutation({
    mutationFn: ({ c, keep }: { c: ConflictEntry; keep: "local" | "remote" }) =>
      api.resolveConflict({
        targetId: c.targetId,
        groupKey: c.saveKey,
        keep,
        remoteHash: c.remoteHash,
        headMtime: c.headMtime,
      }),
    onMutate: ({ c }) => setQueued((s) => new Set(s).add(rowKey(c))),
    onSuccess: (_, { c, keep }) => {
      logUi("info", `conflict resolved (target=${c.targetId}, keep=${keep})`);
      toast.success(keep === "local" ? `Kept this PC's save of ${nameOf(c)}.` : `Kept ${deviceName(c)}'s save of ${nameOf(c)}.`);
    },
    onError: (err, { c }) => {
      logUi("error", `conflict resolve failed (target=${c.targetId}): ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    },
    onSettled: (_, __, { c }) => {
      setQueued((s) => {
        const next = new Set(s);
        next.delete(rowKey(c));
        return next;
      });
      qc.invalidateQueries({ queryKey: keys.conflicts });
      qc.invalidateQueries({ queryKey: keys.scans });
    },
  });

  const list = conflicts.data?.conflicts ?? [];

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex items-center gap-4 px-7 pt-5 pb-4">
        <h1 className="text-2xl font-semibold">Conflicts</h1>
        <div className="flex-1" />
        <Button variant="outline" disabled={conflicts.isFetching} onClick={() => conflicts.refetch()}>
          Rescan
        </Button>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-border px-7 py-6">
        {conflicts.data?.error && <p className="mb-4 text-[13px] text-destructive">{conflicts.data.error}</p>}
        {conflicts.isError && <p className="mb-4 text-[13px] text-destructive">{errorMessage(conflicts.error)}</p>}
        {conflicts.isPending ? (
          <div className="flex flex-col gap-3">
            {[0, 1].map((i) => (
              <Skeleton key={i} className="h-16 w-full bg-raised" />
            ))}
          </div>
        ) : list.length === 0 && !conflicts.isError ? (
          <p className="text-muted-foreground">No conflicts. Every save either matches the server or can sync on its own.</p>
        ) : (
          <ul className="flex flex-col">
            {list.map((c) => {
              const row = rowFor(c);
              const busy = queued.has(rowKey(c));
              const source = targets.data?.find((t) => t.id === c.targetId)?.name;
              return (
                <li
                  key={rowKey(c)}
                  aria-busy={busy}
                  className="flex items-center gap-4 border-b border-border py-4 first:pt-0"
                >
                  <TileArt
                    targetId={c.targetId}
                    groupKey={c.saveKey}
                    name={nameOf(c)}
                    system={row?.system ?? ""}
                    size="small"
                    className="size-12 shrink-0"
                  />
                  <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <span className="truncate font-medium">{nameOf(c)}</span>
                    {source && <span className="text-[13px] text-muted-foreground">{source}</span>}
                  </div>
                  <dl className="grid shrink-0 grid-cols-[auto_auto] gap-x-3 gap-y-1 text-[13px]">
                    <dt className="text-muted-foreground">This PC</dt>
                    <dd className="tabular">{formatTime(c.local.mtime)}</dd>
                    <dt className="text-muted-foreground">{c.remote.deviceId ?? "Server"}</dt>
                    <dd className="tabular">{formatTime(c.remote.mtime)}</dd>
                  </dl>
                  <div className="flex shrink-0 gap-2">
                    <Button variant="outline" disabled={busy} onClick={() => resolve.mutate({ c, keep: "local" })}>
                      Keep this PC's
                    </Button>
                    <Button variant="outline" disabled={busy} onClick={() => setConfirm(c)}>
                      Keep {deviceName(c)}'s
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </div>

      <AlertDialog open={!!confirm} onOpenChange={(open) => !open && setConfirm(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Replace this PC's save?</AlertDialogTitle>
            <AlertDialogDescription>
              {confirm &&
                `Your save of ${nameOf(confirm)} on this PC will be replaced with the copy from ${deviceName(confirm)} (${formatTime(confirm.remote.mtime)}). A safety backup is taken first.`}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction onClick={() => confirm && resolve.mutate({ c: confirm, keep: "remote" })}>
              Replace this PC's save
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
