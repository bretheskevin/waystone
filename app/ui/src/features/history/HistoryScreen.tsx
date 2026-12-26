import { ConfirmDialog } from "@/components/ConfirmDialog";
import { api } from "@/lib/api";
import { deviceName, formatTime, shortHash } from "@/lib/format";
import { keys, useAppInfo } from "@/lib/queries";
import type { HistoryView } from "@/lib/types";
import { RestoreTable, type Column } from "@/features/restore/RestoreTable";
import { SaveScopeScreen } from "@/features/restore/SaveScopeScreen";
import { useRestore } from "@/features/restore/useRestore";
import { useSaveScope } from "@/features/restore/useSaveScope";

const columns = (thisDevice: string | undefined): Column<HistoryView>[] => [
  { header: "Saved", cell: (v) => formatTime(v.timestamp), className: "tabular" },
  { header: "Device", cell: (v) => deviceName(v.deviceId, thisDevice) },
  { header: "Version", cell: (v) => shortHash(v.hash), className: "font-mono text-muted-foreground" },
];

export function HistoryScreen() {
  const thisDevice = useAppInfo().data?.deviceId;
  const scope = useSaveScope(keys.history, api.loadHistory);
  const restore = useRestore<HistoryView>({
    restore: (v) => api.restoreHistory(v.targetId, v.saveKey, v.hash),
    listKey: keys.history,
    logLine: (v) => `history restored (target=${v.targetId}, hash=${shortHash(v.hash)})`,
    successText: (v) => `Restored the version from ${formatTime(v.timestamp)}.`,
    what: "history",
  });
  const picked = restore.pending;

  return (
    <SaveScopeScreen
      title="History"
      description="Every version of a save the server keeps."
      scope={scope}
      loadingText="Loading versions"
      emptyText="No versions on the server for this save yet."
    >
      <RestoreTable columns={columns(thisDevice)} rows={scope.rows} rowKey={(v) => `${v.hash}/${v.timestamp}`} busy={restore.busy} onRestore={restore.ask} />
      <ConfirmDialog
        {...restore.dialog}
        title="Restore this version?"
        description={
          picked
            ? `Your save of ${scope.saveName} on this PC will be replaced with the version ${deviceName(picked.deviceId, thisDevice)} saved on ${formatTime(picked.timestamp)}.`
            : ""
        }
      />
    </SaveScopeScreen>
  );
}
