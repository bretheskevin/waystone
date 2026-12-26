import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { OptionSelect } from "@/components/OptionSelect";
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
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { keys, refreshLibrary, resetPerTargetCaches, useCatalog } from "@/lib/queries";
import { systemLabel } from "@/lib/systems";
import type { SourceCatalog, Target, TargetInput } from "@/lib/types";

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
      logUi("error", `folder picker failed: ${errorMessage(err)}`);
      toast.error(errorMessage(err));
    }
  };
  return (
    <Field id={id} label={label}>
      <div className="flex gap-2">
        <Input id={id} value={value} onChange={(e) => onChange(e.target.value)} className="font-mono text-caption" />
        <Button type="button" variant="outline" onClick={pick}>
          Browse
        </Button>
      </div>
    </Field>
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
  const usesPresets = !!info?.usesPresets;
  const presetInfo = usesPresets ? catalog.presets.find((p) => p.id === preset) : undefined;
  const showSystem = !!info && info.needsSystem && !info.fixedSystem;
  const adapterOptions = catalog.adapters.map((a) => ({ value: a.id, label: a.label }));
  const systemOptions = catalog.systems.map((s) => ({ value: s, label: systemLabel(s) }));
  const presetOptions = catalog.presets.map((p) => ({ value: p.id, label: p.label }));

  const save = useMutation({
    mutationFn: (input: TargetInput) => api.upsertTarget(target?.id ?? null, input),
    onSuccess: (list) => {
      logUi("info", `source saved (id=${target?.id ?? "new"})`);
      qc.setQueryData(keys.targets, list);
      refreshLibrary(qc);
      if (target) resetPerTargetCaches(qc);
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
      system: showSystem ? system : "",
      preset: usesPresets ? preset || null : null,
      saveDir: presetInfo?.needsSaveDir ? saveDir.trim() || null : null,
    });
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      <Field id={`${id}-name`} label="Name">
        <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <FolderField id={`${id}-path`} label="Folder" value={path} onChange={setPath} />
      <Field id={`${id}-adapter`} label="Save layout">
        <OptionSelect id={`${id}-adapter`} value={adapter} onChange={setAdapter} options={adapterOptions} />
      </Field>
      {showSystem && (
        <Field id={`${id}-system`} label="System">
          <OptionSelect id={`${id}-system`} value={system} onChange={setSystem} options={systemOptions} />
        </Field>
      )}
      {usesPresets && (
        <Field id={`${id}-preset`} label="Emulator">
          <OptionSelect id={`${id}-preset`} value={preset} onChange={setPreset} options={presetOptions} />
        </Field>
      )}
      {presetInfo?.needsSaveDir && (
        <FolderField id={`${id}-savedir`} label="Emulator save folder" value={saveDir} onChange={setSaveDir} />
      )}
      <FormError message={invalid} />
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
