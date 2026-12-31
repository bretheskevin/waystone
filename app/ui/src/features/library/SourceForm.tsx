import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent, type ReactNode } from "react";
import { toast } from "sonner";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { OptionSelect } from "@/components/OptionSelect";
import { Button } from "@/components/ui/button";
import { DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { describeLayout, folderRefusal, seedSystems } from "@/lib/layouts";
import { reportRejection } from "@/lib/notify";
import { keys, refreshDetected, refreshLibrary, resetPerTargetCaches } from "@/lib/queries";
import { systemLabel } from "@/lib/systems";
import type { DetectedSource, SourceCatalog, Target, TargetInput } from "@/lib/types";
import { DetectedNote } from "./DetectedNote";
import { FolderField, type FolderChange } from "./FolderField";
import { RomFolderChoices } from "./RomFolderChoices";
import { useFolderLayout } from "./useFolderLayout";

// A ROM folder without an emulator preset keeps its saves next to the ROMs (preset null).
const NO_PRESET = "none";

type Props = {
  catalog: SourceCatalog;
  target: Target | null;
  // A detection that seeds a new source; the form is remounted to apply another one.
  initial?: DetectedSource;
  onDone: () => void;
};

const muted = (text: string) => <span className="text-caption text-muted-foreground">{text}</span>;

export function SourceForm({ catalog, target, initial, onDone }: Props) {
  const qc = useQueryClient();
  const id = useId();
  const seed = initial?.target ?? target;
  const [name, setName] = useState(seed?.name ?? "");
  const [path, setPath] = useState(seed?.path ?? "");
  const [system, setSystem] = useState(seed?.system ?? "");
  const [chosenPreset, setChosenPreset] = useState(seed?.preset ?? NO_PRESET);
  const [presetTouched, setPresetTouched] = useState(false);
  const [saveDir, setSaveDir] = useState(seed?.saveDir ?? "");
  const [invalid, setInvalid] = useState<string | null>(null);
  // The seed's layout holds until the user types or browses another folder.
  const { check, found, changed, keepSeed } = useFolderLayout(path);

  const adapter = found?.adapter ?? seed?.adapter ?? catalog.adapters[0]?.id ?? "";
  const info = catalog.adapters.find((a) => a.id === adapter);
  const systems = found ? found.systems : seedSystems(info, seed?.system);
  const effectiveSystem = systems.includes(system) ? system : (systems[0] ?? "");
  const preset =
    !presetTouched && found?.adapter === "rom_keyed" && found.savesBesideRoms ? NO_PRESET : chosenPreset;
  const usesPresets = !!info?.usesPresets;
  const presetInfo = usesPresets ? catalog.presets.find((p) => p.id === preset) : undefined;
  const systemOptions = systems.map((s) => ({ value: s, label: systemLabel(s) }));
  const presetOptions = [
    { value: NO_PRESET, label: "None, saves next to the ROMs" },
    ...catalog.presets.map((p) => ({ value: p.id, label: p.label })),
  ];
  const describe = (savesBesideRoms: boolean) =>
    muted(describeLayout(adapter, systems.length === 1 ? systems[0] : null, savesBesideRoms, info?.label));

  const folderHint = (): ReactNode => {
    switch (check.state) {
      case "seed":
        return seed ? describe(preset === NO_PRESET) : null;
      case "blank":
        return null;
      case "reading":
        return muted("Looking at this folder…");
      case "failed":
        return <FormError message={`Checking this folder failed. ${errorMessage(check.error)}`} />;
      case "read":
        if (check.layout.kind !== "detected") return <FormError message={folderRefusal(check.layout)} />;
        return describe(check.layout.savesBesideRoms);
    }
  };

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
    onError: (err) => reportRejection("source save rejected", err, setInvalid),
  });

  // An emulator saving next to its ROMs has the ROM folder as save folder: it moves along.
  // It is one of the proposal's own folders: its layout holds.
  const pickRomFolder = (folder: string) => {
    logUi("info", "detect: picked another ROM folder");
    if (saveDir && saveDir === path) setSaveDir(folder);
    setPath(folder);
    keepSeed();
  };

  const changeFolder = (value: string, how: FolderChange) => {
    setPath(value);
    changed(value, how);
  };

  const choosePreset = (value: string) => {
    setPresetTouched(true);
    setChosenPreset(value);
  };

  const folderReady = check.state === "seed" || (check.state === "read" && check.layout.kind === "detected");
  const blocked = !path.trim() || !folderReady;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setInvalid(null);
    save.mutate({
      name: name.trim(),
      path: path.trim(),
      adapter,
      system: effectiveSystem,
      preset: presetInfo?.id ?? null,
      saveDir: presetInfo ? saveDir.trim() || null : null,
    });
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      {initial && <DetectedNote source={initial} />}
      <Field id={`${id}-name`} label="Name">
        <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <FolderField id={`${id}-path`} label="Folder" value={path} onChange={changeFolder} hint={folderHint()} />
      {initial && <RomFolderChoices folders={initial.romFolders} selected={path} onSelect={pickRomFolder} />}
      {systems.length > 1 && (
        <Field id={`${id}-system`} label="System">
          <OptionSelect id={`${id}-system`} value={effectiveSystem} onChange={setSystem} options={systemOptions} />
        </Field>
      )}
      {usesPresets && (
        <Field id={`${id}-preset`} label="Emulator">
          <OptionSelect id={`${id}-preset`} value={preset} onChange={choosePreset} options={presetOptions} />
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
        <Button type="submit" disabled={blocked || save.isPending}>
          {target ? "Save source" : "Add source"}
        </Button>
      </DialogFooter>
    </form>
  );
}
