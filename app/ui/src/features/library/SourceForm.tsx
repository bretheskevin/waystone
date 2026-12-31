import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState, type FormEvent } from "react";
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
import { loggedFetch } from "@/lib/logged";
import { keys, refreshDetected, refreshLibrary, resetPerTargetCaches } from "@/lib/queries";
import { systemLabel } from "@/lib/systems";
import type { DetectedSource, LichiiProfile, SourceCatalog, Target, TargetInput } from "@/lib/types";
import { DetectedNote } from "./DetectedNote";
import { FolderField, type FolderChange } from "./FolderField";
import { RomFolderChoices } from "./RomFolderChoices";
import { useFolderLayout } from "./useFolderLayout";

// A ROM folder without an emulator preset keeps its saves next to the ROMs (preset null).
const NO_PRESET = "none";
const LICHII = "lichii";

const lichiiProfiles = (path: string) =>
  loggedFetch("lichii profiles", () => api.lichiiProfiles(path), (profiles) => `${profiles.length} found`);

// The Lichii profile a source sends: none (the first one) unless the folder holds several, then
// the `wanted` one if listed, else the first. Unread profiles keep the `stored` choice.
function profileToSend(profiles: LichiiProfile[] | undefined, wanted: string | null, stored: string | null): string | null {
  if (!profiles) return stored;
  if (profiles.length <= 1) return null;
  return (profiles.find((p) => p.id === wanted) ?? profiles[0]).id;
}

type Props = {
  catalog: SourceCatalog;
  target: Target | null;
  // A detection that seeds a new source; the form is remounted to apply another one.
  initial?: DetectedSource;
  onDone: () => void;
};

export function SourceForm({ catalog, target, initial, onDone }: Props) {
  const qc = useQueryClient();
  const id = useId();
  const seed = initial?.target ?? target;
  const [name, setName] = useState(seed?.name ?? "");
  const [path, setPath] = useState(seed?.path ?? "");
  const [system, setSystem] = useState(seed?.system ?? "");
  // null until the user picks an emulator.
  const [chosenPreset, setChosenPreset] = useState<string | null>(null);
  const [saveDir, setSaveDir] = useState(seed?.saveDir ?? "");
  // null until the user picks a Lichii profile.
  const [chosenProfile, setChosenProfile] = useState<string | null>(null);
  const [invalid, setInvalid] = useState<string | null>(null);
  // The seed's layout holds until the user types or browses another folder.
  const { check, found, changed, keepSeed } = useFolderLayout(path);

  const adapter = found?.adapter ?? seed?.adapter ?? catalog.adapters[0]?.id ?? "";
  const info = catalog.adapters.find((a) => a.id === adapter);
  const systems = found ? found.systems : seedSystems(info, seed?.system);
  const effectiveSystem = systems.includes(system) ? system : (systems[0] ?? "");
  const preset = chosenPreset ?? (found?.savesBesideRoms ? NO_PRESET : (seed?.preset ?? NO_PRESET));
  const usesPresets = !!info?.usesPresets;
  const presetInfo = usesPresets ? catalog.presets.find((p) => p.id === preset) : undefined;
  const systemOptions = systems.map((s) => ({ value: s, label: systemLabel(s) }));
  const presetOptions = [
    { value: NO_PRESET, label: "None, saves next to the ROMs" },
    ...catalog.presets.map((p) => ({ value: p.id, label: p.label })),
  ];
  const describe = (savesBesideRoms: boolean) =>
    describeLayout(adapter, systems.length === 1 ? systems[0] : null, savesBesideRoms, info?.label);

  const folderNote = (): { hint?: string; error?: string } => {
    switch (check.state) {
      case "seed":
        return { hint: seed ? describe(preset === NO_PRESET) : undefined };
      case "blank":
        return {};
      case "reading":
        return { hint: "Looking at this folder…" };
      case "failed":
        return { error: `Checking this folder failed. ${errorMessage(check.error)}` };
      case "refused":
        return { error: folderRefusal(check.layout) };
      case "detected":
        return { hint: describe(check.layout.savesBesideRoms) };
    }
  };
  const note = folderNote();

  const folderReady = check.state === "seed" || check.state === "detected";
  const folder = path.trim();
  const isLichii = adapter === LICHII;
  const profiles = useQuery({
    queryKey: keys.lichiiProfiles(folder),
    queryFn: () => lichiiProfiles(folder),
    enabled: isLichii && folderReady && folder !== "",
    staleTime: 0,
  });
  const profileList = isLichii ? (profiles.data ?? []) : [];
  const storedProfile = seed?.profile ?? null;
  const profile = isLichii ? profileToSend(profiles.data, chosenProfile ?? storedProfile, storedProfile) : null;
  const profileOptions = profileList.map((p) => ({ value: p.id, label: p.name }));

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
      profile,
    });
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      {initial && <DetectedNote source={initial} />}
      <Field id={`${id}-name`} label="Name">
        <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <FolderField
        id={`${id}-path`}
        label="Folder"
        value={path}
        onChange={changeFolder}
        hint={note.hint}
        error={note.error}
      />
      {initial && <RomFolderChoices folders={initial.romFolders} selected={path} onSelect={pickRomFolder} />}
      {systems.length > 1 && (
        <Field id={`${id}-system`} label="System">
          <OptionSelect id={`${id}-system`} value={effectiveSystem} onChange={setSystem} options={systemOptions} />
        </Field>
      )}
      {profileList.length > 1 && profile && (
        <Field id={`${id}-profile`} label="Profile" hint="The Lichii profile whose saves this source syncs.">
          <OptionSelect id={`${id}-profile`} value={profile} onChange={setChosenProfile} options={profileOptions} />
        </Field>
      )}
      {usesPresets && (
        <Field id={`${id}-preset`} label="Emulator">
          <OptionSelect id={`${id}-preset`} value={preset} onChange={setChosenPreset} options={presetOptions} />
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
