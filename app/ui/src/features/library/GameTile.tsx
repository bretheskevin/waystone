import { TileArt } from "@/components/TileArt";
import { TONE_CLASS, statusLabel, statusTone } from "@/lib/status";
import type { SaveRow } from "@/lib/types";
import { cn } from "@/lib/utils";

type Props = { row: SaveRow; selected: boolean; onSelect: () => void };

export function GameTile({ row, selected, onSelect }: Props) {
  const tone = statusTone(row.status, row.remoteOnly);
  return (
    <button
      type="button"
      data-tile
      aria-pressed={selected}
      onClick={onSelect}
      className="group flex min-w-0 flex-col gap-2 rounded-lg text-left outline-none"
    >
      <TileArt
        targetId={row.targetId}
        groupKey={row.groupKey}
        name={row.name}
        system={row.system}
        size="grid"
        className={cn(
          "outline-offset-[3px] transition-[outline-color,opacity] duration-150",
          selected
            ? "outline-[3px] outline-primary outline-solid"
            : "outline-[3px] outline-transparent outline-solid group-hover:opacity-90 group-focus-visible:outline-ring/60",
        )}
      />
      <span className="w-full truncate font-medium">{row.name}</span>
      <span className={cn("min-h-4 text-xs", TONE_CLASS[tone])}>
        {row.status.kind === "inSync" && !row.remoteOnly ? null : statusLabel(row.status, row.remoteOnly)}
      </span>
    </button>
  );
}
