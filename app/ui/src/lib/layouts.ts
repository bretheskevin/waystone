import { systemShort } from "./systems";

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
