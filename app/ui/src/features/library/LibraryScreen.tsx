import { useQueryClient } from "@tanstack/react-query";
import { ChevronDown, Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Skeleton } from "@/components/ui/skeleton";
import { PageHeader } from "@/components/PageHeader";
import { useSelection, sameSave } from "@/features/shell/selection";
import type { Screen } from "@/features/shell/screens";
import { useSyncStore } from "@/features/sync/syncStore";
import { logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { refreshLibrary, useScans, useTargets } from "@/lib/queries";
import { findTarget, scanRows } from "@/lib/scans";
import type { SaveRow, Target } from "@/lib/types";
import { cn } from "@/lib/utils";
import { DetailPanel } from "./DetailPanel";
import { GameTile } from "./GameTile";
import { primaryAction } from "./primaryAction";
import { SourceFormDialog } from "./SourceFormDialog";
import { SourceTabs } from "./SourceTabs";

type Props = { onNavigate: (screen: Screen) => void };

const TILE_GRID = "grid grid-cols-[repeat(auto-fill,minmax(128px,1fr))] gap-x-5 gap-y-6";

function gridColumns(el: HTMLElement | null): number {
  if (!el) return 1;
  const cols = getComputedStyle(el).gridTemplateColumns.split(" ").filter(Boolean).length;
  return Math.max(1, cols);
}

export function LibraryScreen({ onNavigate }: Props) {
  const qc = useQueryClient();
  const targets = useTargets();
  const scans = useScans();
  const selected = useSelection((s) => s.selected);
  const setSelected = useSelection((s) => s.setSelected);
  const syncing = useSyncStore((s) => s.run !== null);
  const start = useSyncStore((s) => s.start);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<number | "all">("all");
  const [form, setForm] = useState<{ open: boolean; target: Target | null }>({ open: false, target: null });
  const searchRef = useRef<HTMLInputElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);

  const allRows = useMemo(() => scanRows(scans.data), [scans.data]);
  const targetList = useMemo(() => targets.data ?? [], [targets.data]);
  const activeFilter = filter !== "all" && targetList.some((t) => t.id === filter) ? filter : "all";

  const rows = useMemo(() => {
    const q = query.trim().toLocaleLowerCase();
    return allRows.filter(
      (r) => (activeFilter === "all" || r.targetId === activeFilter) && (!q || r.name.toLocaleLowerCase().includes(q)),
    );
  }, [allRows, activeFilter, query]);

  // Nothing picked yet (or the pick was filtered out): the first visible tile acts as selected.
  const selectedRow = rows.find((r) => sameSave(r, selected)) ?? rows[0] ?? null;
  const scanErrors = (scans.data ?? []).filter((s) => s.error);

  const rescan = useCallback(() => {
    logUi("info", "library rescan requested");
    refreshLibrary(qc);
  }, [qc]);

  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && e.target.closest("input, textarea, [role=dialog]");
      if (e.key === "/" && !typing) {
        e.preventDefault();
        searchRef.current?.focus();
      } else if (e.key.toLowerCase() === "r" && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        rescan();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [rescan]);

  const select = (r: SaveRow) => setSelected({ targetId: r.targetId, groupKey: r.groupKey });

  // Leaving for another screen pins the implicit selection, so that screen opens on this save.
  const navigateFrom = (r: SaveRow, screen: Screen) => {
    select(r);
    onNavigate(screen);
  };

  const runPrimary = (r: SaveRow) => {
    const action = primaryAction(r);
    if (!action) return;
    if (action.kind === "resolve") navigateFrom(r, "conflicts");
    else start({ kind: "save", id: r.targetId, groupKey: r.groupKey }, action.kind);
  };

  const onGridKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (rows.length === 0) return;
    const idx = Math.max(0, rows.findIndex((r) => sameSave(r, selectedRow)));
    const cols = gridColumns(gridRef.current);
    const moves: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols };
    if (e.key in moves) {
      e.preventDefault();
      const next = Math.min(rows.length - 1, Math.max(0, idx + moves[e.key]));
      select(rows[next]);
      gridRef.current?.querySelectorAll<HTMLButtonElement>("[data-tile]")[next]?.focus();
    } else if (e.key === "Enter" && selectedRow) {
      e.preventDefault();
      runPrimary(selectedRow);
    }
  };

  // Until the sources are known nothing is drawn: no skeleton, no source chips, no empty state.
  const sourcesKnown = targets.isSuccess;
  const noSources = sourcesKnown && targetList.length === 0;
  const loading = sourcesKnown && !noSources && scans.isPending;
  const syncDisabled = syncing || noSources;
  const addSourceButton = (
    <Button variant="outline" onClick={() => setForm({ open: true, target: null })}>
      Add source
    </Button>
  );

  const games = () => {
    if (!sourcesKnown) return null;
    if (noSources) {
      return (
        <div className="flex flex-col items-start gap-4 pt-2">
          <p className="text-muted-foreground">Add a folder of saves to start syncing.</p>
          {addSourceButton}
        </div>
      );
    }
    if (loading) {
      return (
        <div className={TILE_GRID} aria-busy="true">
          {Array.from({ length: 10 }, (_, i) => (
            <div key={i} className="flex flex-col gap-2">
              <Skeleton className="aspect-square w-full rounded-lg bg-raised" />
              <Skeleton className="h-4 w-3/4 bg-raised" />
              <Skeleton className="h-3 w-1/3 bg-raised" />
            </div>
          ))}
        </div>
      );
    }
    if (rows.length === 0) {
      const q = query.trim();
      if (q) return <p className="text-muted-foreground">No games match “{q}”.</p>;
      return <p className="text-muted-foreground">No saves found{activeFilter === "all" ? "" : " in this source"} yet.</p>;
    }
    return (
      <div ref={gridRef} onKeyDown={onGridKey} className={cn(TILE_GRID, "content-start")}>
        {rows.map((r) => (
          <GameTile key={`${r.targetId}/${r.groupKey}`} row={r} selected={sameSave(r, selectedRow)} onSelect={() => select(r)} />
        ))}
      </div>
    );
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <PageHeader title="Library">
        <label className="ml-2 flex h-9 w-[260px] items-center gap-2 rounded-md border border-input bg-field px-3 text-muted-foreground focus-within:border-ring">
          <Search className="size-4 shrink-0" aria-hidden="true" />
          <input
            ref={searchRef}
            type="search"
            aria-label="Search games"
            placeholder="Search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            className="min-w-0 flex-1 bg-transparent text-foreground outline-none placeholder:text-muted-foreground"
          />
        </label>
        <div className="flex-1" />
        {addSourceButton}
        <div className="flex">
          <Button
            className="rounded-r-none px-5"
            disabled={syncDisabled}
            onClick={() => start({ kind: "all" }, "sync")}
          >
            Sync all
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                size="icon"
                aria-label="More sync options"
                disabled={syncDisabled}
                className="rounded-l-none border-l border-black/20"
              >
                <ChevronDown />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem onSelect={() => start({ kind: "all" }, "sync")}>Sync all</DropdownMenuItem>
              <DropdownMenuItem onSelect={() => start({ kind: "all" }, "push")}>Push all</DropdownMenuItem>
              <DropdownMenuItem onSelect={() => start({ kind: "all" }, "pull")}>Pull all</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </PageHeader>

      {sourcesKnown && !noSources && (
        <SourceTabs
          targets={targetList}
          rows={allRows}
          active={activeFilter}
          onChange={setFilter}
          onEdit={(t) => setForm({ open: true, target: t })}
        />
      )}

      <div className="flex min-h-0 flex-1">
        <section aria-label="Games" className="min-w-0 flex-1 overflow-y-auto px-7 py-6">
          {scanErrors.map((s) => (
            <p key={s.targetId} className="mb-4 text-caption text-destructive">
              {findTarget(targetList, s.targetId)?.name ?? "A source"} could not be scanned: {s.error}
            </p>
          ))}
          {targets.isError && (
            <p className="mb-4 text-caption text-destructive">
              Your sources could not be loaded. {errorMessage(targets.error)}
            </p>
          )}
          {scans.isError && (
            <p className="mb-4 text-caption text-destructive">
              The library could not be scanned. {errorMessage(scans.error)}{" "}
              <button type="button" className="text-link underline-offset-4 hover:underline" onClick={rescan}>
                Try again
              </button>
            </p>
          )}
          {games()}
        </section>
        <DetailPanel
          row={selectedRow}
          target={findTarget(targetList, selectedRow?.targetId) ?? null}
          busy={syncing}
          onPrimary={runPrimary}
          onNavigate={navigateFrom}
          onError={(err) => toast.error(errorMessage(err))}
        />
      </div>

      <SourceFormDialog
        open={form.open}
        target={form.target}
        onOpenChange={(open) => setForm((f) => ({ ...f, open }))}
      />
    </div>
  );
}
