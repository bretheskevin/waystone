import { systemShort } from "./systems";
import type { AdapterInfo, FolderLayout } from "./types";

// A save layout in plain words, shown under a source's folder. `system` is null while the folder
// could hold several; an adapter this table doesn't know shows `label` (its catalog label).
export function describeLayout(
  adapter: string,
  system: string | null,
  savesBesideRoms = false,
  label?: string,
): string {
  const forSystem = system ? ` for ${systemShort(system)}` : "";
  switch (adapter) {
    case "jksv":
      return "JKSV saves for Switch";
    case "lichii":
      return "Lichii saves for Switch";
    case "checkpoint":
      return `Checkpoint saves${forSystem}`;
    case "mgba":
      return `mGBA saves${forSystem}`;
    case "twilight":
      return "TWiLight Menu++ SD card: ROMs and their saves";
    case "rom_keyed":
      return savesBesideRoms ? "ROM folder, saves next to the ROMs" : "ROM folder";
    default:
      return label ?? adapter;
  }
}

// Why the source form refuses a folder it read.
export function folderRefusal(layout: Exclude<FolderLayout, { kind: "detected" }>): string {
  switch (layout.kind) {
    case "empty":
      return "No saves or ROMs found in this folder. Choose the folder that holds them.";
    case "missing":
      return "Waystone can't find this folder.";
    case "unreadable":
      return `Waystone can't open this folder: ${layout.error}`;
  }
}

// The systems a stored or proposed source can hold: its layout's, plus the one it already has.
// A ROM-keyed layout has none (system "").
export function seedSystems(info: AdapterInfo | undefined, stored: string | undefined): string[] {
  if (info && !info.needsSystem) return [];
  const base = info?.systems ?? [];
  return stored && !base.includes(stored) ? [...base, stored] : base;
}
