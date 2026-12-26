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
import { useSelection, sameSave } from "@/features/shell/selection";
import type { Screen } from "@/features/shell/screens";
import { useSync } from "@/features/sync/SyncProvider";
import { logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { keys, useScans, useTargets } from "@/lib/queries";
import type { SaveRow, Target } from "@/lib/types";
import { DetailPanel, primaryAction } from "./DetailPanel";
import { GameTile } from "./GameTile";
import { SourceFormDialog } from "./SourceFormDialog";
import { SourceTabs } from "./SourceTabs";

type Props = { onNavigate: (screen: Screen) => void };

function gridColumns(el: HTMLElement | null): number {
  if (!el) return 1;
  const cols = getComputedStyle(el).gridTemplateColumns.split(" ").filter(Boolean).length;
  return Math.max(1, cols);
}

export function LibraryScreen({ onNavigate }: Props) {
  const qc = useQueryClient();
  const targets = useTargets();
  const scans = useScans();
  const { selected, setSelected } = useSelection();
  const { run, start } = useSync();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<number | "all">("all");
  const [form, setForm] = useState<{ open: boolean; target: Target | null }>({ open: false, target: null });
  const searchRef = useRef<HTMLInputElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);

  const allRows = useMemo(() => (scans.data ?? []).flatMap((s) => s.rows), [scans.data]);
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
    qc.invalidateQueries({ queryKey: keys.scans });
    qc.invalidateQueries({ queryKey: keys.conflicts });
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

  const runPrimary = (r: SaveRow) => {
    const action = primaryAction(r);
    if (!action) return;
    if (action.kind === "resolve") onNavigate("conflicts");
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

  const noSources = targets.isSuccess && targetList.length === 0;
  const loading = scans.isPending && !noSources;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex items-center gap-4 px-7 pt-5 pb-4">
        <h1 className="text-2xl font-semibold">Library</h1>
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
        <Button variant="outline" onClick={() => setForm({ open: true, target: null })}>
          Add source
        </Button>
        <div className="flex">
          <Button
            className="rounded-r-none px-5"
            disabled={!!run || noSources}
            onClick={() => start({ kind: "all" }, "sync")}
          >
            Sync all
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                size="icon"
                aria-label="More sync options"
                disabled={!!run || noSources}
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
      </header>

      {!noSources && (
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
            <p key={s.targetId} className="mb-4 text-[13px] text-destructive">
              {targetList.find((t) => t.id === s.targetId)?.name ?? "A source"} could not be scanned: {s.error}
            </p>
          ))}
          {scans.isError && (
            <p className="mb-4 text-[13px] text-destructive">
              The library could not be scanned. {errorMessage(scans.error)}{" "}
              <button type="button" className="text-link underline-offset-4 hover:underline" onClick={rescan}>
                Try again
              </button>
            </p>
          )}
          {noSources ? (
            <div className="flex flex-col items-start gap-4 pt-2">
              <p className="text-muted-foreground">Add a folder of saves to start syncing.</p>
              <Button variant="outline" onClick={() => setForm({ open: true, target: null })}>
                Add source
              </Button>
            </div>
          ) : loading ? (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(128px,1fr))] gap-x-5 gap-y-6" aria-busy="true">
              {Array.from({ length: 10 }, (_, i) => (
                <div key={i} className="flex flex-col gap-2">
                  <Skeleton className="aspect-square w-full rounded-lg bg-raised" />
                  <Skeleton className="h-4 w-3/4 bg-raised" />
                  <Skeleton className="h-3 w-1/3 bg-raised" />
                </div>
              ))}
            </div>
          ) : rows.length === 0 && allRows.length > 0 ? (
            <p className="text-muted-foreground">No games match “{query.trim()}”.</p>
          ) : rows.length === 0 ? (
            <p className="text-muted-foreground">No saves found in this source yet.</p>
          ) : (
            <div
              ref={gridRef}
              onKeyDown={onGridKey}
              className="grid grid-cols-[repeat(auto-fill,minmax(128px,1fr))] content-start gap-x-5 gap-y-6"
            >
              {rows.map((r) => (
                <GameTile
                  key={`${r.targetId}/${r.groupKey}`}
                  row={r}
                  selected={sameSave(r, selectedRow)}
                  onSelect={() => select(r)}
                />
              ))}
            </div>
          )}
        </section>
        <DetailPanel
          row={selectedRow}
          target={targetList.find((t) => t.id === selectedRow?.targetId) ?? null}
          busy={!!run}
          onPrimary={runPrimary}
          onNavigate={(screen) => {
            if (selectedRow) select(selectedRow);
            onNavigate(screen);
          }}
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
