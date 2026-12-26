import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Ellipsis } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { keys } from "@/lib/queries";
import type { SaveRow, Target, TargetScan } from "@/lib/types";
import { cn } from "@/lib/utils";

type Props = {
  targets: Target[];
  rows: SaveRow[];
  active: number | "all";
  onChange: (v: number | "all") => void;
  onEdit: (t: Target) => void;
};

const chip = (on: boolean) =>
  cn(
    "h-8 rounded-md px-4 text-[13px] transition-[color,background-color,border-color] duration-150 outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50",
    on ? "bg-foreground font-medium text-background" : "border border-input text-[#D4D4D8] hover:bg-raised",
  );

export function SourceTabs({ targets, rows, active, onChange, onEdit }: Props) {
  const qc = useQueryClient();
  const [removing, setRemoving] = useState<Target | null>(null);
  const count = (id: number | "all") => (id === "all" ? rows.length : rows.filter((r) => r.targetId === id).length);

  const remove = useMutation({
    mutationFn: (t: Target) => api.removeTarget(t.id),
    onSuccess: (list, t) => {
      logUi("info", `source removed (id=${t.id})`);
      qc.setQueryData(keys.targets, list);
      qc.setQueryData<TargetScan[]>(keys.scans, (old) => old?.filter((s) => s.targetId !== t.id));
      if (active === t.id) onChange("all");
      toast.success(`Removed ${t.name}.`);
    },
    onError: (err, t) => {
      logUi("error", `source remove failed (id=${t.id}): ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    },
  });

  const rescan = useMutation({
    mutationFn: (t: Target) => api.scanTarget(t.id),
    onSuccess: (scan) => {
      qc.setQueryData<TargetScan[]>(keys.scans, (old) =>
        old ? old.map((s) => (s.targetId === scan.targetId ? scan : s)) : [scan],
      );
      qc.invalidateQueries({ queryKey: keys.conflicts });
    },
    onError: (err) => toast.error(errorMessage(err)),
  });

  return (
    <>
      <div className="flex flex-wrap items-center gap-2 border-b border-border px-7 pb-4">
        <div role="tablist" aria-label="Sources" className="contents">
          <button
            type="button"
            role="tab"
            aria-selected={active === "all"}
            className={chip(active === "all")}
            onClick={() => onChange("all")}
          >
            All <span className={cn("ml-1 tabular", active === "all" ? "text-background/60" : "text-subtle-foreground")}>{count("all")}</span>
          </button>
          {targets.map((t) => (
            <div key={t.id} role="none" className="flex items-center">
              <button
                type="button"
                role="tab"
                aria-selected={active === t.id}
                className={chip(active === t.id)}
                onClick={() => onChange(t.id)}
              >
                {t.name}{" "}
                <span className={cn("ml-1 tabular", active === t.id ? "text-background/60" : "text-subtle-foreground")}>
                  {count(t.id)}
                </span>
              </button>
              <DropdownMenu>
                <DropdownMenuTrigger
                  aria-label={`Options for ${t.name}`}
                  className="ml-0.5 flex size-8 items-center justify-center rounded-md text-muted-foreground transition-colors duration-150 outline-none hover:bg-raised hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                >
                  <Ellipsis className="size-4" />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuItem onSelect={() => onEdit(t)}>Edit</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => rescan.mutate(t)}>Rescan</DropdownMenuItem>
                  <DropdownMenuItem variant="destructive" onSelect={() => setRemoving(t)}>
                    Remove
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          ))}
        </div>
      </div>

      <AlertDialog open={!!removing} onOpenChange={(open) => !open && setRemoving(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Remove {removing?.name}?</AlertDialogTitle>
            <AlertDialogDescription>
              Waystone stops syncing this folder. The save files stay on this PC and on the server.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep it</AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={() => removing && remove.mutate(removing)}>
              Remove source
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
