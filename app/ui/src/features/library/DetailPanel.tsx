/* eslint-disable react-refresh/only-export-components */
import { TileArt } from "@/components/TileArt";
import { Button } from "@/components/ui/button";
import type { Screen } from "@/features/shell/screens";
import { api } from "@/lib/api";
import { formatTime } from "@/lib/format";
import { statusSentence } from "@/lib/status";
import { systemLabel } from "@/lib/systems";
import type { SaveRow, Target } from "@/lib/types";

export type PrimaryAction = { kind: "push" | "pull" | "resolve"; label: string };

export function primaryAction(row: SaveRow): PrimaryAction | null {
  if (row.remoteOnly || row.status.kind === "behind") return { kind: "pull", label: "Pull this save" };
  if (row.status.kind === "ahead") return { kind: "push", label: "Push this save" };
  if (row.status.kind === "conflict") return { kind: "resolve", label: "Resolve conflict" };
  return null;
}

type Props = {
  row: SaveRow | null;
  target: Target | null;
  busy: boolean;
  onPrimary: (row: SaveRow) => void;
  onNavigate: (screen: Screen) => void;
  onError: (err: unknown) => void;
};

export function DetailPanel({ row, target, busy, onPrimary, onNavigate, onError }: Props) {
  if (!row) {
    return (
      <aside
        aria-label="Selected game"
        className="w-[312px] shrink-0 border-l border-border bg-panel p-6 text-muted-foreground"
      >
        Select a game to see how its save compares with the server.
      </aside>
    );
  }

  const action = primaryAction(row);
  const folder = target?.saveDir ?? target?.path ?? null;
  const server = row.remoteMtime
    ? `${formatTime(row.remoteMtime)}${row.remoteDevice ? ` from ${row.remoteDevice}` : ""}`
    : "Not on the server yet";

  return (
    <aside
      aria-label="Selected game"
      className="flex w-[312px] shrink-0 flex-col gap-5 overflow-y-auto border-l border-border bg-panel p-6"
    >
      <TileArt targetId={row.targetId} groupKey={row.groupKey} name={row.name} system={row.system} size="wide" />
      <div className="flex flex-col gap-1">
        <h2 className="text-xl font-semibold">{row.name}</h2>
        <span className="text-muted-foreground">
          {target?.name ?? "Unknown source"}, {systemLabel(row.system)}
        </span>
      </div>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-3 text-[13px]">
        <dt className="text-muted-foreground">This PC</dt>
        <dd className="tabular">{row.remoteOnly ? "Not on this PC" : formatTime(row.localMtime)}</dd>
        <dt className="text-muted-foreground">Server</dt>
        <dd className="tabular">{server}</dd>
        <dt className="text-muted-foreground">Slot</dt>
        <dd>{row.slot}</dd>
      </dl>
      <p className="text-[#D4D4D8]">{statusSentence(row.status, row.remoteOnly)}</p>
      <div className="flex flex-col gap-2">
        {action && (
          <Button
            size="lg"
            disabled={busy && action.kind !== "resolve"}
            onClick={() => (action.kind === "resolve" ? onNavigate("conflicts") : onPrimary(row))}
          >
            {action.label}
          </Button>
        )}
        <div className="flex gap-2">
          <Button variant="outline" className="flex-1 bg-transparent" onClick={() => onNavigate("history")}>
            History
          </Button>
          <Button variant="outline" className="flex-1 bg-transparent" onClick={() => onNavigate("snapshots")}>
            Snapshots
          </Button>
        </div>
        {folder && (
          <Button
            variant="ghost"
            className="justify-start px-2 text-muted-foreground"
            onClick={() => api.openPath(folder).catch(onError)}
          >
            Open save folder
          </Button>
        )}
      </div>
    </aside>
  );
}
