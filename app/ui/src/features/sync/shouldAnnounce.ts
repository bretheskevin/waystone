import type { SyncSummary } from "@/lib/types";

// An automatic run fires on every game save: it only speaks up when it did or hit something.
export function shouldAnnounce(summary: SyncSummary): boolean {
  if (!summary.auto || summary.cancelled) return true;
  return summary.pushed + summary.pulled + summary.conflicts + summary.errors > 0;
}
