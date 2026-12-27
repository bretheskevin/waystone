import { ChevronDown } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SYNC_MODES, useSyncStore, useSyncing } from "@/features/sync/syncStore";
import type { SyncMode } from "@/lib/types";

const syncAll = (mode: SyncMode) => useSyncStore.getState().start({ kind: "all" }, mode);

// "Sync all", with Push all and Pull all in its split menu; off while a sync runs.
export function SyncAllButton({ disabled }: { disabled: boolean }) {
  const off = useSyncing() || disabled;
  return (
    <div className="flex">
      <Button className="rounded-r-none px-5" disabled={off} onClick={() => syncAll("sync")}>
        Sync all
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            size="icon"
            aria-label="More sync options"
            disabled={off}
            className="rounded-l-none border-l border-black/20"
          >
            <ChevronDown />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          {SYNC_MODES.map(({ mode, verb }) => (
            <DropdownMenuItem key={mode} onSelect={() => syncAll(mode)}>
              {verb} all
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}
