import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatTime, shortHash } from "@/lib/format";
import { keys } from "@/lib/queries";
import type { HistoryView } from "@/lib/types";
import { RestoreConfirm } from "./RestoreConfirm";
import { SavePicker } from "./SavePicker";
import { useSaveScope } from "./useSaveScope";

export function HistoryScreen() {
  const qc = useQueryClient();
  const scope = useSaveScope(keys.history, api.loadHistory);
  const [confirm, setConfirm] = useState<HistoryView | null>(null);

  const restore = useMutation({
    mutationFn: (v: HistoryView) => api.restoreHistory(v.targetId, v.saveKey, v.hash),
    onSuccess: (_, v) => {
      logUi("info", `history restored (target=${v.targetId}, hash=${shortHash(v.hash)})`);
      toast.success(`Restored the version from ${formatTime(v.timestamp)}.`);
      qc.invalidateQueries({ queryKey: keys.scans });
      qc.invalidateQueries({ queryKey: keys.history(v.targetId) });
    },
    onError: (err) => {
      logUi("error", `history restore failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    },
  });

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="px-7 pt-5 pb-4">
        <h1 className="text-2xl font-semibold">History</h1>
        <p className="mt-1 text-muted-foreground">Every version of a save the server keeps.</p>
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
          <p className="text-muted-foreground">Loading versions</p>
        ) : scope.rows.length === 0 ? (
          <p className="text-muted-foreground">No versions on the server for this save yet.</p>
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="text-muted-foreground">
              <tr className="border-b border-border">
                <th className="py-2 font-normal">Saved</th>
                <th className="py-2 font-normal">Device</th>
                <th className="py-2 font-normal">Version</th>
                <th className="py-2" />
              </tr>
            </thead>
            <tbody>
              {scope.rows.map((v) => (
                <tr key={v.hash + v.timestamp} className="border-b border-border">
                  <td className="py-2 tabular">{formatTime(v.timestamp)}</td>
                  <td className="py-2">{v.deviceId}</td>
                  <td className="py-2 font-mono text-muted-foreground">{shortHash(v.hash)}</td>
                  <td className="py-2 text-right">
                    <Button variant="outline" size="sm" disabled={restore.isPending} onClick={() => setConfirm(v)}>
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
        title="Restore this version?"
        description={
          confirm
            ? `Your save of ${scope.saveName} on this PC will be replaced with the version from ${formatTime(confirm.timestamp)} on ${confirm.deviceId}.`
            : ""
        }
        onConfirm={() => confirm && restore.mutate(confirm)}
        onCancel={() => setConfirm(null)}
      />
    </div>
  );
}
