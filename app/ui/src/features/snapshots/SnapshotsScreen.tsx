import { ConfirmDialog } from "@/components/ConfirmDialog";
import { RestoreTable, type Column } from "@/features/restore/RestoreTable";
import { SaveScopeScreen } from "@/features/restore/SaveScopeScreen";
import { useRestore } from "@/features/restore/useRestore";
import { useSaveScope } from "@/features/restore/useSaveScope";
import { api } from "@/lib/api";
import { formatBytes, formatTime } from "@/lib/format";
import { keys } from "@/lib/queries";
import type { SnapshotView } from "@/lib/types";

const COLUMNS: Column<SnapshotView>[] = [
  { header: "Taken", cell: (s) => formatTime(s.timestamp), className: "tabular" },
  { header: "Files", cell: (s) => s.fileCount, className: "text-right tabular" },
  { header: "Size", cell: (s) => formatBytes(s.totalBytes), className: "text-right tabular" },
];

export function SnapshotsScreen() {
  const scope = useSaveScope(keys.snapshots, api.loadSnapshots);
  const restore = useRestore<SnapshotView>({
    restore: (s) => api.restoreSnapshot(s.targetId, s.saveKey, s.timestamp),
    listKey: keys.snapshots,
    logLine: (s) => `snapshot restored (target=${s.targetId}, snapshot=${s.timestamp})`,
    successText: (s) => `Restored the snapshot from ${formatTime(s.timestamp)}.`,
    what: "snapshot",
  });
  const picked = restore.pending;

  return (
    <SaveScopeScreen
      title="Snapshots"
      description="Copies Waystone took on this PC before replacing a save. They never leave this PC."
      scope={scope}
      loadingText="Loading snapshots"
      emptyText="No snapshots of this save on this PC."
    >
      <RestoreTable columns={COLUMNS} rows={scope.rows} rowKey={(s) => s.timestamp} busy={restore.busy} onRestore={restore.ask} />
      <ConfirmDialog
        {...restore.dialog}
        title="Restore this snapshot?"
        description={
          picked
            ? `Your save of ${scope.saveName} on this PC will be replaced with the snapshot from ${formatTime(picked.timestamp)}.`
            : ""
        }
      />
    </SaveScopeScreen>
  );
}
