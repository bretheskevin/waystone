import { useEffect, useState } from "react";
import { ConflictsScreen } from "@/features/conflicts/ConflictsScreen";
import { HistoryScreen } from "@/features/history/HistoryScreen";
import { LibraryScreen } from "@/features/library/LibraryScreen";
import { SettingsScreen } from "@/features/settings/SettingsScreen";
import { SnapshotsScreen } from "@/features/snapshots/SnapshotsScreen";
import { SyncStrip } from "@/features/sync/SyncStrip";
import { logUi } from "@/lib/api";
import { useConflicts } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { BrandMark } from "./BrandMark";
import type { Screen } from "./screens";

const NAV: { id: Screen; label: string }[] = [
  { id: "library", label: "Library" },
  { id: "conflicts", label: "Conflicts" },
  { id: "history", label: "History" },
  { id: "snapshots", label: "Snapshots" },
  { id: "settings", label: "Settings" },
];

type Props = { serverUrl: string; onSessionCleared: () => void };

function displayHost(url: string): string {
  try {
    const u = new URL(url);
    return u.host + (u.pathname === "/" ? "" : u.pathname);
  } catch {
    return url;
  }
}

export function MainLayout({ serverUrl, onSessionCleared }: Props) {
  const [screen, setScreen] = useState<Screen>("library");
  const conflicts = useConflicts();
  const conflictCount = conflicts.data?.conflicts.length ?? 0;

  useEffect(() => {
    logUi("info", `screen ${screen}`);
  }, [screen]);

  return (
    <div className="flex h-full">
      <nav aria-label="Main" className="flex w-[216px] shrink-0 flex-col gap-1 border-r border-border bg-panel px-3 py-5">
        <div className="flex items-center gap-3 px-2 pt-1 pb-5">
          <BrandMark />
          <span className="text-[17px] font-semibold">Waystone</span>
        </div>
        {NAV.map((n) => {
          const active = n.id === screen;
          return (
            <button
              key={n.id}
              type="button"
              aria-current={active ? "page" : undefined}
              aria-label={n.id === "conflicts" && conflictCount > 0 ? `Conflicts, ${conflictCount}` : n.label}
              onClick={() => setScreen(n.id)}
              className={cn(
                "flex h-[38px] items-center rounded-md px-3 text-left transition-colors duration-150 outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50",
                active ? "bg-raised font-medium text-white" : "text-muted-foreground hover:bg-raised/60 hover:text-foreground",
              )}
            >
              <span className="flex-1">{n.label}</span>
              {n.id === "conflicts" && conflictCount > 0 && (
                <span className="text-xs text-warning tabular">{conflictCount}</span>
              )}
            </button>
          );
        })}
        <div className="flex-1" />
        <div className="flex flex-col gap-1 border-t border-border px-2 pt-3 pb-1">
          <span className="text-xs text-muted-foreground">Server</span>
          <span className="truncate font-mono text-xs text-[#D4D4D8]" title={serverUrl}>
            {displayHost(serverUrl)}
          </span>
        </div>
      </nav>
      <main className="flex min-w-0 flex-1 flex-col">
        <div className="min-h-0 flex-1">
          {screen === "library" && <LibraryScreen onNavigate={setScreen} />}
          {screen === "conflicts" && <ConflictsScreen />}
          {screen === "history" && <HistoryScreen />}
          {screen === "snapshots" && <SnapshotsScreen />}
          {screen === "settings" && <SettingsScreen onSessionCleared={onSessionCleared} />}
        </div>
        <SyncStrip />
      </main>
    </div>
  );
}
