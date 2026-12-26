import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import type { SyncPhase } from "@/lib/types";
import { useSyncStore } from "./syncStore";

const PHASE: Record<SyncPhase, string> = {
  pushing: "Uploading",
  pulling: "Downloading",
  restoring: "Restoring",
};

export function SyncStrip() {
  const run = useSyncStore((s) => s.run);
  const cancel = useSyncStore((s) => s.cancel);
  if (!run) return null;
  const done = run.item ? run.item.index : 0;
  const pct = run.total > 0 ? Math.round((done / run.total) * 100) : 0;
  const line = run.item
    ? `Syncing ${run.item.index + 1} of ${run.total}: ${run.item.name}`
    : "Checking saves against the server";

  return (
    <div
      role="status"
      aria-live="polite"
      className="flex shrink-0 items-center gap-4 border-t border-border bg-panel px-7 py-3"
    >
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex items-baseline gap-3 text-caption">
          <span className="truncate">{line}</span>
          {run.item && <span className="shrink-0 text-sync">{PHASE[run.item.phase]}</span>}
          {run.cancelling && <span className="shrink-0 text-muted-foreground">Stopping after this save</span>}
        </div>
        <Progress value={pct} aria-label="Sync progress" className="h-1.5" />
      </div>
      <Button variant="outline" size="sm" onClick={cancel} disabled={run.cancelling}>
        Cancel
      </Button>
    </div>
  );
}
