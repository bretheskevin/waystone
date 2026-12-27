import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
import { toast } from "sonner";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { OptionSelect } from "@/components/OptionSelect";
import { Button } from "@/components/ui/button";
import { DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { reportFailure } from "@/lib/notify";
import { keys, refreshDetected, refreshLibrary, resetPerTargetCaches } from "@/lib/queries";
import { systemLabel } from "@/lib/systems";
import type { DetectedSource, SourceCatalog, Target, TargetInput } from "@/lib/types";
import { DetectedNote } from "./DetectedNote";
import { FolderField } from "./FolderField";

// A ROM folder without an emulator preset keeps its saves next to the ROMs (preset null).
const NO_PRESET = "none";

type Props = {
  catalog: SourceCatalog;
  target: Target | null;
  // A detection that seeds a new source; the form is remounted to apply another one.
  initial?: DetectedSource;
  // Set when adding: offers to recognize an emulator from its app.
  onDetected?: (d: DetectedSource) => void;
  onDone: () => void;
};

export function SourceForm({ catalog, target, initial, onDetected, onDone }: Props) {
  const qc = useQueryClient();
  const id = useId();
  const seed = initial?.target ?? target;
  const [name, setName] = useState(seed?.name ?? "");
  const [path, setPath] = useState(seed?.path ?? "");
  const [adapter, setAdapter] = useState(seed?.adapter ?? catalog.adapters[0]?.id ?? "");
  // A ROM folder has no system (""): switching it to a layout that needs one starts on the first.
  const [system, setSystem] = useState(seed?.system || catalog.systems[0] || "");
  const [preset, setPreset] = useState(seed?.preset ?? NO_PRESET);
  const [saveDir, setSaveDir] = useState(seed?.saveDir ?? "");
  const [invalid, setInvalid] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);

  const info = catalog.adapters.find((a) => a.id === adapter);
  const usesPresets = !!info?.usesPresets;
  const presetInfo = usesPresets ? catalog.presets.find((p) => p.id === preset) : undefined;
  const showSystem = !!info && info.needsSystem && !info.fixedSystem;
  const adapterOptions = catalog.adapters.map((a) => ({ value: a.id, label: a.label }));
  const systemOptions = catalog.systems.map((s) => ({ value: s, label: systemLabel(s) }));
  const presetOptions = [
    { value: NO_PRESET, label: "None, saves next to the ROMs" },
    ...catalog.presets.map((p) => ({ value: p.id, label: p.label })),
  ];

  const save = useMutation({
    mutationFn: (input: TargetInput) => api.upsertTarget(target?.id ?? null, input),
    onSuccess: (list) => {
      logUi("info", `source saved (id=${target?.id ?? "new"})`);
      qc.setQueryData(keys.targets, list);
      refreshLibrary(qc);
      refreshDetected(qc);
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

  const pickApp = async () => {
    if (!onDetected) return;
    setInvalid(null);
    setPicking(true);
    try {
      const app = await api.pickEmulatorApp();
      if (!app) {
        logUi("info", "detect: emulator app picker closed");
        return;
      }
      onDetected(await api.detectFromExecutable(app));
    } catch (err) {
      const e = toCommandError(err);
      if (e.code === "invalid") {
        logUi("warn", `detect: executable not recognized: ${e.message}`);
        setInvalid(errorMessage(e));
      } else {
        reportFailure("emulator app detection", e);
      }
    } finally {
      setPicking(false);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setInvalid(null);
    save.mutate({
      name: name.trim(),
      path: path.trim(),
      adapter,
      system: showSystem ? system : "",
      preset: presetInfo?.id ?? null,
      saveDir: presetInfo ? saveDir.trim() || null : null,
    });
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      {onDetected && (
        <div className="flex items-center justify-between gap-3">
          <span className="text-caption text-muted-foreground">Not listed? Point to the emulator itself.</span>
          <Button type="button" variant="outline" size="sm" onClick={pickApp} disabled={picking}>
            Choose emulator app…
          </Button>
        </div>
      )}
      {initial && <DetectedNote source={initial} />}
      <Field id={`${id}-name`} label="Name">
        <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <FolderField id={`${id}-path`} label="Folder" value={path} onChange={setPath} />
      {initial && initial.romFolders.length > 1 && (
        <div className="-mt-2 flex flex-col gap-1">
          <span className="text-caption text-muted-foreground">Other ROM folders found</span>
          <div className="flex flex-wrap gap-1">
            {initial.romFolders.map((f) => (
              <Button
                key={f}
                type="button"
                variant="ghost"
                size="xs"
                aria-pressed={f === path}
                className="font-mono"
                onClick={() => setPath(f)}
              >
                {f}
              </Button>
            ))}
          </div>
        </div>
      )}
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
      {presetInfo && (
        <FolderField
          id={`${id}-savedir`}
          label={
            presetInfo.needsSaveDir ? "Emulator save folder" : "Emulator save folder (optional, empty = next to the ROMs)"
          }
          value={saveDir}
          onChange={setSaveDir}
        />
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
