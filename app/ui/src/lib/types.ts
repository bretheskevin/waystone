// Mirrors the Tauri command contract implemented by the Rust crate in `app/src`.
// Field names are camelCase (serde `rename_all = "camelCase"` on the Rust side).

export type OfflineInfo = { headline: string; detail: string };

// A person's save space on the shared server (`users/<slug>/`).
export type User = { slug: string; name: string };

export type AppInfo = {
  version: string;
  deviceId: string;
  configured: boolean;
  serverUrl: string;
  username: string | null;
  // The save space this install syncs; null until one is picked.
  user: User | null;
  unlocked: boolean;
  logDir: string;
};

export type SessionState = { unlocked: boolean; offline: OfflineInfo | null };

export type SignInInfo = {
  needsWebdavPassword: boolean;
  offline: OfflineInfo | null;
};

export type SignInArgs = {
  webdavPassword: string | null;
};

export type SetupArgs = {
  serverUrl: string;
  username: string;
  webdavPassword: string;
};

export type Target = {
  id: number;
  name: string;
  path: string;
  adapter: string;
  system: string;
  preset: string | null;
  saveDir: string | null;
  // Lichii only: the profile synced (raw id); null or absent = the first profile.
  profile?: string | null;
};

export type TargetInput = Omit<Target, "id">;

// A Lichii profile of the data folder's profiles.dat.
export type LichiiProfile = { id: string; name: string };

// `list_users` without arguments lists the configured server with the session's login.
export type ListUsersArgs = { serverUrl?: string; username?: string | null; webdavPassword?: string | null };

export type DetectedSource = {
  emulator: string;
  emulatorLabel: string;
  origin: string;
  originLabel: string;
  configPath: string | null;
  target: TargetInput;
  romFolders: string[];
  saveCount: number | null;
  alreadyAdded: boolean;
  notes: string[];
};

export type AdapterInfo = {
  id: string;
  label: string;
  needsSystem: boolean;
  fixedSystem: string | null;
  usesPresets: boolean;
  // Systems this layout can hold, the usual one first; empty for ROM-keyed layouts (system "").
  systems: string[];
};

// A folder `detect_folder_layout` recognized. `systems`: plausible systems, best guess first
// (one = settled, empty = ROM-keyed layout).
export type DetectedLayout = { kind: "detected"; adapter: string; systems: string[]; savesBesideRoms: boolean };
// A folder the source form refuses.
export type FolderRefusal = { kind: "empty" } | { kind: "missing" } | { kind: "unreadable"; error: string };
// What `detect_folder_layout` read from a folder.
export type FolderLayout = DetectedLayout | FolderRefusal;

export type PresetInfo = { id: string; label: string; needsSaveDir: boolean };

export type SourceCatalog = {
  adapters: AdapterInfo[];
  presets: PresetInfo[];
};

export type StatusKind = "inSync" | "ahead" | "behind" | "conflict" | "error";

export type TargetStatus = { kind: StatusKind; message?: string };

export type SaveRow = {
  targetId: number;
  groupKey: string;
  name: string;
  slot: string;
  system: string;
  status: TargetStatus;
  remoteOnly: boolean;
  localMtime: string | null;
  remoteMtime: string | null;
  remoteDevice: string | null;
};

export type HeadInfo = { hash: string; mtime: string; deviceId: string | null };

export type ConflictEntry = {
  targetId: number;
  label: string;
  saveKey: string;
  local: HeadInfo;
  remote: HeadInfo;
  remoteHash: string;
  headMtime: string;
};

export type HistoryView = {
  targetId: number;
  saveKey: string;
  label: string;
  timestamp: string;
  deviceId: string;
  hash: string;
  mtime: string;
};

export type SnapshotView = {
  targetId: number;
  saveKey: string;
  label: string;
  timestamp: string;
  fileCount: number;
  totalBytes: number;
};

export type TargetScan = {
  targetId: number;
  rows: SaveRow[];
  conflicts: ConflictEntry[];
  error: string | null;
};

export type SyncSelection =
  | { kind: "all" }
  | { kind: "target"; id: number }
  | { kind: "save"; id: number; groupKey: string };

export type SyncMode = "sync" | "push" | "pull";

export type ConflictScan = { conflicts: ConflictEntry[]; error: string | null };

export type ResolveArgs = {
  targetId: number;
  groupKey: string;
  keep: "local" | "remote";
  remoteHash: string;
  headMtime: string;
};

export type Settings = {
  serverUrl: string;
  username: string | null;
  conflictPolicy: string;
  safetyBackup: boolean;
  autoSync: boolean;
  startAtLogin: boolean;
  user: User | null;
  conflictPolicies: { id: string; label: string }[];
};

export type SettingsInput = {
  serverUrl: string;
  username: string | null;
  webdavPassword: string | null;
  conflictPolicy: string;
  safetyBackup: boolean;
  autoSync: boolean;
  startAtLogin: boolean;
};

export type SettingsEffect = "none" | "clearSession" | "rebuildCreds" | "passwordNotApplied";

export type SaveSettingsResult = { effect: SettingsEffect };

export type LogLevel = "info" | "warn" | "error";

export type SyncPhase = "pushing" | "pulling" | "restoring";

export type SyncStarted = { total: number };

export type SyncItem = { index: number; total: number; name: string; phase: SyncPhase };

export type SyncSummary = {
  pushed: number;
  pulled: number;
  inSync: number;
  conflicts: number;
  errors: number;
  errorMessages: string[];
  cancelled: boolean;
  headline: string;
  // True for a run the backend's auto-sync service started on its own.
  auto: boolean;
};

export type ErrorCode =
  | "locked"
  | "offline"
  | "invalid"
  | "notFound"
  // Signed in, but no user picked on the server yet.
  | "no_user"
  | "failed";

export type CommandError = { code: ErrorCode; message: string };

export type UpdateInfo = { available: false; currentVersion: string } | {
  available: true;
  currentVersion: string;
  version: string;
  notes: string | null;
};

export type UpdateProgress = { downloaded: number; total: number | null };
