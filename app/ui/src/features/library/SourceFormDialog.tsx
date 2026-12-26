import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { keys, useCatalog } from "@/lib/queries";
import { systemLabel } from "@/lib/systems";
import type { SourceCatalog, Target, TargetInput } from "@/lib/types";

const ROM_KEYED = "rom_keyed";

type Props = { open: boolean; target: Target | null; onOpenChange: (open: boolean) => void };

export function SourceFormDialog({ open, target, onOpenChange }: Props) {
  const catalog = useCatalog();
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-[480px]">
        <DialogHeader>
          <DialogTitle>{target ? `Edit ${target.name}` : "Add source"}</DialogTitle>
          <DialogDescription>A source is a folder on this PC where a console tool or emulator keeps its saves.</DialogDescription>
        </DialogHeader>
        {catalog.data ? (
          <SourceForm
            key={target?.id ?? "new"}
            catalog={catalog.data}
            target={target}
            onDone={() => onOpenChange(false)}
          />
        ) : (
          <p className="text-muted-foreground">{catalog.isError ? errorMessage(catalog.error) : "Loading"}</p>
        )}
      </DialogContent>
    </Dialog>
  );
}

function FolderField({
  id,
  label,
  value,
  onChange,
}: {
  id: string;
  label: string;
  value: string;
  onChange: (v: string) => void;
}) {
  const pick = async () => {
    try {
      const path = await api.pickFolder();
      if (path) onChange(path);
    } catch (err) {
      toast.error(errorMessage(err));
    }
  };
  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={id}>{label}</Label>
      <div className="flex gap-2">
        <Input id={id} value={value} onChange={(e) => onChange(e.target.value)} className="font-mono text-[13px]" />
        <Button type="button" variant="outline" onClick={pick}>
          Browse
        </Button>
      </div>
    </div>
  );
}

function SourceForm({ catalog, target, onDone }: { catalog: SourceCatalog; target: Target | null; onDone: () => void }) {
  const qc = useQueryClient();
  const id = useId();
  const [name, setName] = useState(target?.name ?? "");
  const [path, setPath] = useState(target?.path ?? "");
  const [adapter, setAdapter] = useState(target?.adapter ?? catalog.adapters[0]?.id ?? "");
  const [system, setSystem] = useState(target?.system ?? catalog.systems[0] ?? "");
  const [preset, setPreset] = useState(target?.preset ?? catalog.presets[0]?.id ?? "");
  const [saveDir, setSaveDir] = useState(target?.saveDir ?? "");
  const [invalid, setInvalid] = useState<string | null>(null);

  const info = catalog.adapters.find((a) => a.id === adapter);
  const romKeyed = adapter === ROM_KEYED;
  const presetInfo = romKeyed ? catalog.presets.find((p) => p.id === preset) : undefined;
  const showSystem = !!info && info.needsSystem && !info.fixedSystem;

  const save = useMutation({
    mutationFn: (input: TargetInput) => api.upsertTarget(target?.id ?? null, input),
    onSuccess: (list) => {
      logUi("info", `source saved (id=${target?.id ?? "new"})`);
      qc.setQueryData(keys.targets, list);
      qc.invalidateQueries({ queryKey: keys.scans });
      toast.success(target ? "Source updated." : "Source added. Scanning its saves.");
      onDone();
    },
    onError: (err) => {
      const e = toCommandError(err);
      logUi("warn", `source save rejected (code=${e.code}): ${e.message}`);
      if (e.code === "invalid") setInvalid(errorMessage(e));
      else toast.error(errorMessage(e));
    },
  });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setInvalid(null);
    save.mutate({
      name: name.trim(),
      path: path.trim(),
      adapter,
      system: info?.fixedSystem ?? (showSystem ? system : (target?.system ?? "")),
      preset: romKeyed ? preset || null : null,
      saveDir: presetInfo?.needsSaveDir ? saveDir.trim() || null : null,
    });
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-name`}>Name</Label>
        <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} />
      </div>
      <FolderField id={`${id}-path`} label="Folder" value={path} onChange={setPath} />
      <div className="flex flex-col gap-2">
        <Label htmlFor={`${id}-adapter`}>Save layout</Label>
        <Select value={adapter} onValueChange={setAdapter}>
          <SelectTrigger id={`${id}-adapter`} className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {catalog.adapters.map((a) => (
              <SelectItem key={a.id} value={a.id}>
                {a.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      {showSystem && (
        <div className="flex flex-col gap-2">
          <Label htmlFor={`${id}-system`}>System</Label>
          <Select value={system} onValueChange={setSystem}>
            <SelectTrigger id={`${id}-system`} className="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {catalog.systems.map((s) => (
                <SelectItem key={s} value={s}>
                  {systemLabel(s)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      )}
      {romKeyed && (
        <div className="flex flex-col gap-2">
          <Label htmlFor={`${id}-preset`}>Emulator</Label>
          <Select value={preset} onValueChange={setPreset}>
            <SelectTrigger id={`${id}-preset`} className="w-full">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {catalog.presets.map((p) => (
                <SelectItem key={p.id} value={p.id}>
                  {p.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      )}
      {presetInfo?.needsSaveDir && (
        <FolderField id={`${id}-savedir`} label="Emulator save folder" value={saveDir} onChange={setSaveDir} />
      )}
      {invalid && (
        <p role="alert" className="text-[13px] text-destructive">
          {invalid}
        </p>
      )}
      <DialogFooter>
        <Button type="button" variant="outline" onClick={onDone}>
          Cancel
        </Button>
        <Button type="submit" disabled={save.isPending}>
          {target ? "Save source" : "Add source"}
        </Button>
      </DialogFooter>
    </form>
  );
}
