import { useQuery, type QueryClient } from "@tanstack/react-query";
import { api } from "./api";
import type { DetectedSource } from "./types";

// Caches keyed by a target id; ids are config indexes, so any target change can make them stale.
const PER_TARGET = { history: "load_history", snapshots: "load_snapshots", gameArt: "game_art" } as const;

// Query keys are the command names, so invalidation reads like the contract.
export const keys = {
  appInfo: ["app_info"] as const,
  sessionRestore: ["session_restore"] as const,
  signInInfo: ["sign_in_info"] as const,
  targets: ["list_targets"] as const,
  scans: ["scan_all"] as const,
  catalog: ["source_catalog"] as const,
  conflicts: ["scan_conflicts"] as const,
  settings: ["get_settings"] as const,
  detected: ["detect_sources"] as const,
  users: ["list_users"] as const,
  lichiiProfiles: (path: string) => ["lichii_profiles", path] as const,
  folderLayout: (path: string) => ["detect_folder_layout", path] as const,
  history: (id: number | null) => [PER_TARGET.history, id] as const,
  snapshots: (id: number | null) => [PER_TARGET.snapshots, id] as const,
  gameArt: (id: number, groupKey: string) => [PER_TARGET.gameArt, id, groupKey] as const,
};

export const useAppInfo = () => useQuery({ queryKey: keys.appInfo, queryFn: api.appInfo });
export const useTargets = () => useQuery({ queryKey: keys.targets, queryFn: api.listTargets });
// While the app is on screen the library follows the disk and the server on its own (paused when hidden).
const LIBRARY_POLL_MS = 5 * 60_000;

export const useScans = () =>
  useQuery({ queryKey: keys.scans, queryFn: api.scanAll, refetchInterval: LIBRARY_POLL_MS });
export const useCatalog = () => useQuery({ queryKey: keys.catalog, queryFn: api.sourceCatalog, staleTime: Infinity });
export const useConflicts = () =>
  useQuery({ queryKey: keys.conflicts, queryFn: api.scanConflicts, refetchInterval: LIBRARY_POLL_MS });
// Emulators found on this PC that no source syncs yet: one scan per app start, refetched on demand.
const notAdded = (found: DetectedSource[]) => found.filter((d) => !d.alreadyAdded);
export const useDetected = () =>
  useQuery({ queryKey: keys.detected, queryFn: api.detectSources, staleTime: Infinity, select: notAdded });
export const useSettings = () => useQuery({ queryKey: keys.settings, queryFn: api.getSettings });

export const useGameArt = (id: number, groupKey: string) =>
  useQuery({ queryKey: keys.gameArt(id, groupKey), queryFn: () => api.gameArt(id, groupKey), staleTime: Infinity });

// The library rows and the conflict inbox both compare local saves with the server.
export function refreshLibrary(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: keys.scans });
  qc.invalidateQueries({ queryKey: keys.conflicts });
}

// Back on the window: rescan only what is older than the stale time, and only on a screen showing it.
export function refreshStaleLibrary(qc: QueryClient): void {
  for (const queryKey of [keys.scans, keys.conflicts]) qc.refetchQueries({ queryKey, stale: true, type: "active" });
}

// Which emulators found on this PC are already sources follows the source list.
export function refreshDetected(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: keys.detected });
}

// Another user's space has other saves, conflicts and history: nothing cached for the old one holds.
export function resetUserCaches(qc: QueryClient): void {
  for (const queryKey of [keys.scans, keys.conflicts]) qc.resetQueries({ queryKey });
  resetPerTargetCaches(qc);
  qc.invalidateQueries({ queryKey: keys.appInfo });
  qc.invalidateQueries({ queryKey: keys.settings });
}

// After a source is edited or removed, what was cached under a target id may describe another one.
export function resetPerTargetCaches(qc: QueryClient): void {
  Object.values(PER_TARGET).forEach((key) => qc.resetQueries({ queryKey: [key] }));
}
