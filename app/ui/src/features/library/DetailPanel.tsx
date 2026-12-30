import { TileArt } from "@/components/TileArt";
import { Button } from "@/components/ui/button";
import type { Screen } from "@/features/shell/screens";
import { useSyncing } from "@/features/sync/syncStore";
import { deviceName, formatTime } from "@/lib/format";
import { openFolder } from "@/lib/openFolder";
import { statusSentence } from "@/lib/status";
import { slotLabel, sourceLine } from "@/lib/systems";
import type { SaveRow, Target } from "@/lib/types";
import { primaryAction } from "./primaryAction";

type Props = {
  row: SaveRow | null;
  target: Target | null;
  onPrimary: (row: SaveRow) => void;
  onNavigate: (row: SaveRow, screen: Screen) => void;
};

export function DetailPanel({ row, target, onPrimary, onNavigate }: Props) {
  const busy = useSyncing();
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
  const slot = slotLabel(row.slot);
  const folder = target?.saveDir ?? target?.path ?? null;
  const server = row.remoteMtime
    ? `${formatTime(row.remoteMtime)} from ${deviceName(row.remoteDevice)}`
    : "Not on the server yet";

  return (
    <aside
      aria-label="Selected game"
      className="flex w-[312px] shrink-0 flex-col gap-5 overflow-y-auto border-l border-border bg-panel p-6"
    >
      <TileArt targetId={row.targetId} groupKey={row.groupKey} name={row.name} system={row.system} size="wide" />
      <div className="flex flex-col gap-1">
        <h2 className="text-xl font-semibold">{row.name}</h2>
        <span className="text-muted-foreground">{sourceLine(target?.name ?? "", row.system)}</span>
      </div>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-3 text-caption">
        <dt className="text-muted-foreground">This PC</dt>
        <dd className="tabular">{row.remoteOnly ? "Not on this PC" : formatTime(row.localMtime)}</dd>
        <dt className="text-muted-foreground">Server</dt>
        <dd className="tabular">{server}</dd>
        {slot && (
          <>
            <dt className="text-muted-foreground">Slot</dt>
            <dd>{slot}</dd>
          </>
        )}
      </dl>
      <p className="text-soft-foreground">{statusSentence(row.status, row.remoteOnly)}</p>
      <div className="flex flex-col gap-2">
        {action && (
          <Button
            size="lg"
            variant="outline"
            className="bg-transparent"
            disabled={busy && action.kind !== "resolve"}
            onClick={() => onPrimary(row)}
          >
            {action.label}
          </Button>
        )}
        <div className="flex gap-2">
          <Button variant="outline" className="flex-1 bg-transparent" onClick={() => onNavigate(row, "history")}>
            History
          </Button>
          <Button variant="outline" className="flex-1 bg-transparent" onClick={() => onNavigate(row, "snapshots")}>
            Snapshots
          </Button>
        </div>
        {folder && (
          <Button
            variant="ghost"
            className="-mx-2 justify-start px-2 text-muted-foreground"
            onClick={() => openFolder(folder)}
          >
            Open save folder
          </Button>
        )}
      </div>
    </aside>
  );
}
