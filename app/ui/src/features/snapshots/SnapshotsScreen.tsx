import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { RestoreConfirm } from "@/features/history/RestoreConfirm";
import { SavePicker } from "@/features/history/SavePicker";
import { useSaveScope } from "@/features/history/useSaveScope";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatTime } from "@/lib/format";
import { keys } from "@/lib/queries";
import type { SnapshotView } from "@/lib/types";

export function SnapshotsScreen() {
  const qc = useQueryClient();
  const scope = useSaveScope(keys.snapshots, api.loadSnapshots);
  const [confirm, setConfirm] = useState<SnapshotView | null>(null);

  const restore = useMutation({
    mutationFn: (s: SnapshotView) => api.restoreSnapshot(s.targetId, s.saveKey, s.timestamp),
    onSuccess: (_, s) => {
      logUi("info", `snapshot restored (target=${s.targetId}, snapshot=${s.timestamp})`);
      toast.success(`Restored the snapshot from ${formatTime(s.timestamp)}.`);
      qc.invalidateQueries({ queryKey: keys.scans });
      qc.invalidateQueries({ queryKey: keys.snapshots(s.targetId) });
    },
    onError: (err) => {
      logUi("error", `snapshot restore failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    },
  });

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="px-7 pt-5 pb-4">
        <h1 className="text-2xl font-semibold">Snapshots</h1>
        <p className="mt-1 text-muted-foreground">
          Copies Waystone took on this PC before replacing a save. They never leave this PC.
        </p>
      </header>
      <SavePicker
        targets={scope.targets}
        targetId={scope.targetId}
        onTarget={scope.setTarget}
        saves={scope.saves}
        saveKey={scope.saveKey}
        onSave={scope.setSave}
      />
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-border px-7 py-4">
        {scope.query.isError ? (
          <p className="text-destructive">{errorMessage(scope.query.error)}</p>
        ) : scope.query.isPending && scope.targetId != null ? (
          <p className="text-muted-foreground">Loading snapshots</p>
        ) : scope.rows.length === 0 ? (
          <p className="text-muted-foreground">No snapshots of this save on this PC.</p>
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="text-muted-foreground">
              <tr className="border-b border-border">
                <th className="py-2 font-normal">Taken</th>
                <th className="py-2 text-right font-normal">Files</th>
                <th className="py-2 text-right font-normal">Size</th>
                <th className="py-2" />
              </tr>
            </thead>
            <tbody>
              {scope.rows.map((s) => (
                <tr key={s.timestamp} className="border-b border-border">
                  <td className="py-2 tabular">{formatTime(s.timestamp)}</td>
                  <td className="py-2 text-right tabular">{s.fileCount}</td>
                  <td className="py-2 text-right tabular">{formatBytes(s.totalBytes)}</td>
                  <td className="py-2 text-right">
                    <Button variant="outline" size="sm" disabled={restore.isPending} onClick={() => setConfirm(s)}>
                      Restore
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
      <RestoreConfirm
        open={!!confirm}
        title="Restore this snapshot?"
        description={
          confirm
            ? `Your save of ${scope.saveName} on this PC will be replaced with the snapshot from ${formatTime(confirm.timestamp)}.`
            : ""
        }
        onConfirm={() => confirm && restore.mutate(confirm)}
        onCancel={() => setConfirm(null)}
      />
    </div>
  );
}
