import { PageHeader } from "@/components/PageHeader";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { sameSave } from "@/features/shell/selection";
import { errorMessage } from "@/lib/errors";
import { useConflicts, useScans, useTargets } from "@/lib/queries";
import { findTarget, scanRows } from "@/lib/scans";
import { ConflictRow } from "./ConflictRow";

export function ConflictsScreen() {
  const conflicts = useConflicts();
  const scans = useScans();
  const targets = useTargets();
  const rows = scanRows(scans.data);
  const list = conflicts.data?.conflicts ?? [];

  const body = () => {
    if (conflicts.isPending) {
      return (
        <div className="flex flex-col gap-3">
          {[0, 1].map((i) => (
            <Skeleton key={i} className="h-16 w-full bg-raised" />
          ))}
        </div>
      );
    }
    if (conflicts.isError) return null;
    if (list.length === 0) {
      return <p className="text-muted-foreground">No conflicts. Every save either matches the server or can sync on its own.</p>;
    }
    return (
      <ul className="flex flex-col">
        {list.map((c) => {
          const row = rows.find((r) => sameSave(r, { targetId: c.targetId, groupKey: c.saveKey }));
          return (
            <ConflictRow
              key={`${c.targetId}/${c.saveKey}`}
              conflict={c}
              name={row?.name ?? c.label}
              system={row?.system ?? ""}
              source={findTarget(targets.data, c.targetId)?.name}
            />
          );
        })}
      </ul>
    );
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <PageHeader title="Conflicts">
        <div className="flex-1" />
        <Button variant="outline" disabled={conflicts.isFetching} onClick={() => conflicts.refetch()}>
          Rescan
        </Button>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-border px-6 py-6">
        {conflicts.data?.error && <p className="mb-4 text-caption text-destructive">{conflicts.data.error}</p>}
        {conflicts.isError && <p className="mb-4 text-caption text-destructive">{errorMessage(conflicts.error)}</p>}
        {body()}
      </div>
    </div>
  );
}
