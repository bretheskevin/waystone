import { Button } from "@/components/ui/button";

type Props = { folders: string[]; selected: string; onSelect: (folder: string) => void };

// The ROM folders a detection found, offered when there is more than one to pick from.
export function RomFolderChoices({ folders, selected, onSelect }: Props) {
  if (folders.length < 2) return null;
  return (
    <div className="-mt-2 flex flex-col gap-1">
      <span className="text-caption text-muted-foreground">ROM folders found</span>
      <div className="flex flex-wrap gap-1">
        {folders.map((f) => (
          <Button
            key={f}
            type="button"
            variant={f === selected ? "outline" : "ghost"}
            size="xs"
            aria-pressed={f === selected}
            className="font-mono"
            onClick={() => onSelect(f)}
          >
            {f}
          </Button>
        ))}
      </div>
    </div>
  );
}
