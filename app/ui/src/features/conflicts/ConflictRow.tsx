import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { TileArt } from "@/components/TileArt";
import { Button } from "@/components/ui/button";
import { useSyncing } from "@/features/sync/syncStore";
import { api, logUi } from "@/lib/api";
import { deviceName, formatTime } from "@/lib/format";
import { reportFailure } from "@/lib/notify";
import { refreshLibrary, useSettings } from "@/lib/queries";
import type { ConflictEntry } from "@/lib/types";

type Keep = "local" | "remote";

type Props = { conflict: ConflictEntry; name: string; system: string; source: string | undefined };

export function ConflictRow({ conflict: c, name, system, source }: Props) {
  const qc = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const backup = useSettings().data?.safetyBackup ?? false;
  const device = c.remote.deviceId ? deviceName(c.remote.deviceId) : "the server";

  const resolve = useMutation({
    mutationFn: (keep: Keep) =>
      api.resolveConflict({
        targetId: c.targetId,
        groupKey: c.saveKey,
        keep,
        remoteHash: c.remoteHash,
        headMtime: c.headMtime,
      }),
    onSuccess: (_, keep) => {
      logUi("info", `conflict resolved (target=${c.targetId}, keep=${keep})`);
      toast.success(keep === "local" ? `Kept this PC's save of ${name}.` : `Kept ${device}'s save of ${name}.`);
    },
    onError: (err) => reportFailure(`conflict resolve (target=${c.targetId})`, err),
    onSettled: () => refreshLibrary(qc),
  });
  // Resolving writes the save a running sync may be writing: the backend runs one at a time.
  const syncing = useSyncing();
  const busy = resolve.isPending || syncing;

  return (
    <li aria-busy={resolve.isPending} className="flex items-center gap-4 border-b border-border py-4 first:pt-0">
      <TileArt targetId={c.targetId} groupKey={c.saveKey} name={name} system={system} size="small" className="size-12 shrink-0" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <span className="truncate font-medium">{name}</span>
        {source && <span className="text-caption text-muted-foreground">{source}</span>}
      </div>
      <dl className="grid shrink-0 grid-cols-[auto_auto] gap-x-3 gap-y-1 text-caption">
        <dt className="text-muted-foreground">This PC</dt>
        <dd className="tabular">{formatTime(c.local.mtime)}</dd>
        <dt className="text-muted-foreground">{c.remote.deviceId ? device : "Server"}</dt>
        <dd className="tabular">{formatTime(c.remote.mtime)}</dd>
      </dl>
      <div className="flex shrink-0 gap-2">
        <Button variant="outline" disabled={busy} onClick={() => resolve.mutate("local")}>
          Keep this PC's
        </Button>
        <Button variant="outline" disabled={busy} onClick={() => setConfirming(true)}>
          Keep {device}'s
        </Button>
      </div>
      <ConfirmDialog
        open={confirming}
        title="Replace this PC's save?"
        description={`Your save of ${name} on this PC will be replaced with the copy from ${device} (${formatTime(c.remote.mtime)}).${backup ? " A snapshot of it is kept first." : ""}`}
        confirmLabel="Replace this PC's save"
        onConfirm={() => resolve.mutate("remote")}
        onCancel={() => setConfirming(false)}
      />
    </li>
  );
}
