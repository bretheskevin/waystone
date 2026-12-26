import { useQuery } from "@tanstack/react-query";
import { api } from "./api";

// Query keys are the command names, so invalidation reads like the contract.
export const keys = {
  appInfo: ["app_info"] as const,
  sessionRestore: ["session_restore"] as const,
  unlockInfo: ["unlock_info"] as const,
  targets: ["list_targets"] as const,
  scans: ["scan_all"] as const,
  catalog: ["source_catalog"] as const,
  conflicts: ["scan_conflicts"] as const,
  settings: ["get_settings"] as const,
  history: (id: number) => ["load_history", id] as const,
  snapshots: (id: number) => ["load_snapshots", id] as const,
  gameArt: (id: number, groupKey: string) => ["game_art", id, groupKey] as const,
};

export const useAppInfo = () => useQuery({ queryKey: keys.appInfo, queryFn: api.appInfo });
export const useTargets = () => useQuery({ queryKey: keys.targets, queryFn: api.listTargets });
export const useScans = () => useQuery({ queryKey: keys.scans, queryFn: api.scanAll });
export const useCatalog = () => useQuery({ queryKey: keys.catalog, queryFn: api.sourceCatalog, staleTime: Infinity });
export const useConflicts = () => useQuery({ queryKey: keys.conflicts, queryFn: api.scanConflicts });
export const useSettings = () => useQuery({ queryKey: keys.settings, queryFn: api.getSettings });

export const useGameArt = (id: number, groupKey: string) =>
  useQuery({ queryKey: keys.gameArt(id, groupKey), queryFn: () => api.gameArt(id, groupKey), staleTime: Infinity });
