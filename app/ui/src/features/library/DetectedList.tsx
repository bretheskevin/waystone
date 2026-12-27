import { Button } from "@/components/ui/button";
import type { DetectedSource } from "@/lib/types";

const saveCountLabel = (n: number | null) =>
  n === null ? "Choose a ROM folder" : `${n} ${n === 1 ? "save" : "saves"}`;

type ListProps = {
  items: DetectedSource[];
  rescanning: boolean;
  error: string | null;
  onPick: (d: DetectedSource) => void;
  onRescan: () => void;
};

// Emulators found on this PC; picking one only pre-fills the form below.
export function DetectedList({ items, rescanning, error, onPick, onRescan }: ListProps) {
  return (
    <section aria-label="Found on this PC" className="flex flex-col gap-2">
      <div className="flex items-center justify-between gap-3">
        <h3 className="text-sm font-medium">Found on this PC</h3>
        <Button type="button" variant="ghost" size="sm" onClick={onRescan} disabled={rescanning}>
          Detect again
        </Button>
      </div>
      {error && <p className="text-caption text-destructive">Looking for emulators failed. {error}</p>}
      {items.length === 0 ? (
        <p className="text-caption text-muted-foreground">
          {rescanning ? "Looking for emulators" : "No other emulator found. Pick a folder or the emulator's app below."}
        </p>
      ) : (
        <ul className="flex flex-col gap-1">
          {items.map((d) => (
            <li key={`${d.emulator}/${d.origin}/${d.target.saveDir ?? d.target.path}`}>
              <button
                type="button"
                onClick={() => onPick(d)}
                className="flex w-full items-center gap-3 rounded-md border border-border bg-field px-3 py-2 text-left hover:bg-raised focus-visible:border-ring focus-visible:outline-none"
              >
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="font-medium">{d.emulatorLabel}</span>
                  <span className="text-caption text-muted-foreground"> {d.originLabel}</span>
                  <span className="truncate font-mono text-caption text-muted-foreground"> {d.target.saveDir ?? d.target.path}</span>
                </span>
                <span className="shrink-0 text-caption text-muted-foreground"> {saveCountLabel(d.saveCount)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

// What a detection found, shown above the form it pre-filled.
export function DetectedNote({ source }: { source: DetectedSource }) {
  return (
    <div className="flex flex-col gap-1 rounded-md border border-border bg-panel px-3 py-2 text-caption">
      <p>
        Found {source.emulatorLabel}: {source.originLabel}
      </p>
      {source.configPath && <p className="font-mono break-all text-muted-foreground">{source.configPath}</p>}
      {source.notes.map((n) => (
        <p key={n} className="text-muted-foreground">
          {n}
        </p>
      ))}
    </div>
  );
}
