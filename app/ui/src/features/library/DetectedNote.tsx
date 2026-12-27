import type { DetectedSource } from "@/lib/types";

// What a detection found, shown above the form it pre-filled.
export function DetectedNote({ source }: { source: DetectedSource }) {
  return (
    <div className="flex flex-col gap-1 rounded-md border border-border bg-panel px-3 py-2 text-caption">
      <p>
        Found {source.emulatorLabel}: {source.originLabel}
      </p>
      {source.configPath && <p className="font-mono break-all text-muted-foreground">{source.configPath}</p>}
      {source.alreadyAdded && <p>One of your sources already syncs these saves.</p>}
      {source.notes.map((n) => (
        <p key={n} className="text-muted-foreground">
          {n}
        </p>
      ))}
    </div>
  );
}
