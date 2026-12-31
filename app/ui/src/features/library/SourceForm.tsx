import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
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
import { describeLayout } from "@/lib/layouts";
import { reportRejection } from "@/lib/notify";
import { keys, refreshDetected, refreshLibrary, resetPerTargetCaches } from "@/lib/queries";
import { systemLabel } from "@/lib/systems";
import { useDebounced } from "@/lib/useDebounced";
import type { AdapterInfo, DetectedSource, FolderLayout, SourceCatalog, Target, TargetInput } from "@/lib/types";
import { DetectedNote } from "./DetectedNote";
import { FolderField, type FolderChange } from "./FolderField";
import { RomFolderChoices } from "./RomFolderChoices";

// A ROM folder without an emulator preset keeps its saves next to the ROMs (preset null).
const NO_PRESET = "none";
// A typed folder is read once typing stops; a browsed one at once.
const TYPING_PAUSE_MS = 300;

type Props = {
  catalog: SourceCatalog;
  target: Target | null;
  // A detection that seeds a new source; the form is remounted to apply another one.
  initial?: DetectedSource;
  onDone: () => void;
};

// The systems a stored or proposed source can hold: its layout's, plus the one it already has.
// A ROM-keyed layout has none (system "").
function seedSystems(info: AdapterInfo | undefined, stored: string | undefined): string[] {
  if (info && !info.needsSystem) return [];
  const base = info?.systems ?? [];
  return stored && !base.includes(stored) ? [...base, stored] : base;
}

async function detectFolderLayout(path: string): Promise<FolderLayout> {
  try {
    const layout = await api.detectFolderLayout(path);
    if (layout.kind === "detected") {
      logUi("info", `folder layout: detected ${layout.adapter} systems=${layout.systems.join(",")}`);
    } else {
      logUi("info", `folder layout: ${layout.kind}`);
    }
    return layout;
  } catch (err) {
    logUi("warn", `folder layout: check failed: ${errorMessage(err)}`);
    throw err;
  }
}

const muted = (text: string) => <span className="text-caption text-muted-foreground">{text}</span>;

function refusal(layout: Exclude<FolderLayout, { kind: "detected" }>): string {
  switch (layout.kind) {
    case "empty":
      return "No saves or ROMs found in this folder. Choose the folder that holds them.";
    case "missing":
      return "Waystone can't find this folder.";
    case "unreadable":
      return `Waystone can't open this folder: ${layout.error}`;
  }
}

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
  const [detecting, setDetecting] = useState(false);
  const [folderChange, setFolderChange] = useState<FolderChange>("typed");

  const folder = path.trim();
  const checked = useDebounced(folder, folderChange === "picked" ? 0 : TYPING_PAUSE_MS);
  const layout = useQuery({
    queryKey: keys.folderLayout(checked),
    queryFn: () => detectFolderLayout(checked),
    // Not before the pause: the debounced value still holds the folder from before the change.
    enabled: detecting && checked !== "" && checked === folder,
    placeholderData: keepPreviousData,
  });
  const reading = detecting && folder !== "";
  const settled = reading && checked === folder && !layout.isPlaceholderData && !layout.isFetching;
  const result = settled ? layout.data : undefined;
  // The last folder read keeps its fields while the next one is being read.
  const latest = detecting ? layout.data : undefined;
  const found = latest?.kind === "detected" ? latest : undefined;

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
    if (!detecting) return seed ? describe(preset === NO_PRESET) : null;
    if (!reading) return null;
    if (settled && layout.isError) return <FormError message={`Checking this folder failed. ${errorMessage(layout.error)}`} />;
    if (!result) return muted("Looking at this folder…");
    if (result.kind !== "detected") return <FormError message={refusal(result)} />;
    return describe(result.savesBesideRoms);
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
    setDetecting(false);
  };

  const changeFolder = (value: string, how: FolderChange) => {
    setPath(value);
    setFolderChange(how);
    setDetecting(true);
  };

  const choosePreset = (value: string) => {
    setPresetTouched(true);
    setChosenPreset(value);
  };

  const blocked = !folder || (detecting && result?.kind !== "detected");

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
