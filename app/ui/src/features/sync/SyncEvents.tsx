import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { toast } from "sonner";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { refreshLibrary } from "@/lib/queries";
import type { SyncSummary } from "@/lib/types";
import { shouldAnnounce } from "./shouldAnnounce";
import { useSyncStore } from "./syncStore";

function SummaryErrors({ messages }: { messages: string[] }) {
  return (
    <details className="mt-1">
      <summary className="cursor-pointer text-muted-foreground">
        {messages.length === 1 ? "Show the error" : `Show ${messages.length} errors`}
      </summary>
      <ul className="mt-2 flex flex-col gap-1">
        {messages.map((m, i) => (
          // The same error can repeat for several saves: the position keys this static list.
          <li key={i} className="text-destructive">
            {m}
          </li>
        ))}
      </ul>
    </details>
  );
}

function announce(summary: SyncSummary) {
  if (!shouldAnnounce(summary)) {
    logUi("info", `auto sync finished quietly (inSync=${summary.inSync})`);
    return;
  }
  const description = summary.errorMessages.length ? <SummaryErrors messages={summary.errorMessages} /> : undefined;
  if (summary.errors > 0) toast.error(summary.headline, { description, duration: 12_000 });
  else if (summary.cancelled || summary.conflicts > 0) toast.warning(summary.headline, { description });
  else toast.success(summary.headline);
}

// Feeds the backend's `sync://*` events into the sync store; renders nothing.
export function SyncEvents(): null {
  const qc = useQueryClient();

  useEffect(() => {
    const { started, progressed, finished } = useSyncStore.getState();
    const unlisteners = [
      api.listen("sync://started", (p) => started(p.total)),
      api.listen("sync://item", progressed),
      api.listen("sync://finished", (summary) => {
        finished();
        announce(summary);
        refreshLibrary(qc);
      }),
    ];
    return () => {
      unlisteners.forEach((p) =>
        p.then((off) => off()).catch((err) => logUi("warn", `sync listener cleanup failed: ${errorMessage(err)}`)),
      );
    };
  }, [qc]);

  return null;
}
