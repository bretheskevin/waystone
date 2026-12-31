// The only module that talks to Tauri. Everything else imports `api` from here,
// which keeps the command names in one place and lets tests mock a single module.
import { toCommandError } from "./errors";
import type {
  AppInfo,
  ConflictScan,
  DetectedSource,
  FolderLayout,
  HistoryView,
  LichiiProfile,
  ListUsersArgs,
  LogLevel,
  ResolveArgs,
  SaveSettingsResult,
  SessionState,
  Settings,
  SettingsInput,
  SetupArgs,
  SignInArgs,
  SignInInfo,
  SnapshotView,
  SourceCatalog,
  SyncItem,
  SyncMode,
  SyncSelection,
  SyncStarted,
  SyncSummary,
  Target,
  TargetInput,
  TargetScan,
  UpdateInfo,
  UpdateProgress,
  User,
} from "./types";

export type Unlisten = () => void;

export type SyncEvents = {
  "sync://started": SyncStarted;
  "sync://item": SyncItem;
  "sync://finished": SyncSummary;
};

type InvokeFn = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
type ListenFn = <K extends keyof SyncEvents>(event: K, cb: (payload: SyncEvents[K]) => void) => Promise<Unlisten>;

type Backend = {
  invoke: InvokeFn;
  listen: ListenFn;
  checkUpdate: () => Promise<UpdateInfo>;
  installUpdate: (onProgress: (p: UpdateProgress) => void) => Promise<void>;
  relaunch: () => Promise<void>;
};

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function tauriBackend(): Promise<Backend> {
  const [{ invoke }, { listen }, updater, process] = await Promise.all([
    import("@tauri-apps/api/core"),
    import("@tauri-apps/api/event"),
    import("@tauri-apps/plugin-updater"),
    import("@tauri-apps/plugin-process"),
  ]);
  let pending: Awaited<ReturnType<typeof updater.check>> = null;
  return {
    invoke: (cmd, args) => invoke(cmd, args),
    listen: (event, cb) => listen(event, (e) => cb(e.payload as never)),
    checkUpdate: async () => {
      pending = await updater.check();
      if (!pending) {
        const info = await invoke<AppInfo>("app_info");
        return { available: false, currentVersion: info.version };
      }
      return {
        available: true,
        currentVersion: pending.currentVersion,
        version: pending.version,
        notes: pending.body ?? null,
      };
    },
    installUpdate: async (onProgress) => {
      if (!pending) throw { code: "failed", message: "Check for updates first." };
      let downloaded = 0;
      let total: number | null = null;
      await pending.downloadAndInstall((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? null;
        if (e.event === "Progress") downloaded += e.data.chunkLength;
        onProgress({ downloaded, total });
      });
    },
    relaunch: () => process.relaunch(),
  };
}

async function mockBackend(): Promise<Backend> {
  const { createMockBackend } = await import("./mock");
  return createMockBackend();
}

let backendPromise: Promise<Backend> | null = null;

function backend(): Promise<Backend> {
  backendPromise ??= isTauri() ? tauriBackend() : mockBackend();
  return backendPromise;
}

const lockedListeners = new Set<() => void>();

export function onLocked(cb: () => void): Unlisten {
  lockedListeners.add(cb);
  return () => lockedListeners.delete(cb);
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const b = await backend();
  try {
    return await b.invoke<T>(cmd, args);
  } catch (raw) {
    const err = toCommandError(raw);
    if (err.code === "locked") lockedListeners.forEach((cb) => cb());
    throw err;
  }
}

async function wrap<T>(fn: (b: Backend) => Promise<T>): Promise<T> {
  const b = await backend();
  try {
    return await fn(b);
  } catch (raw) {
    throw toCommandError(raw);
  }
}

export const api = {
  appInfo: () => call<AppInfo>("app_info"),
  sessionRestore: () => call<SessionState>("session_restore"),
  signInInfo: () => call<SignInInfo>("sign_in_info"),
  signIn: (args: SignInArgs) => call<void>("sign_in", args),
  checkServerUrl: (serverUrl: string) => call<void>("check_server_url", { serverUrl }),
  setup: (args: SetupArgs) => call<void>("setup", args),
  listUsers: (args: ListUsersArgs = {}) => call<User[]>("list_users", args),
  chooseUser: (name: string) => call<User>("choose_user", { name }),
  lichiiProfiles: (path: string) => call<LichiiProfile[]>("lichii_profiles", { path }),
  listTargets: () => call<Target[]>("list_targets"),
  upsertTarget: (id: number | null, target: TargetInput) => call<Target[]>("upsert_target", { id, target }),
  removeTarget: (id: number) => call<Target[]>("remove_target", { id }),
  sourceCatalog: () => call<SourceCatalog>("source_catalog"),
  scanTarget: (id: number) => call<TargetScan>("scan_target", { id }),
  scanAll: () => call<TargetScan[]>("scan_all"),
  startSync: (selection: SyncSelection, mode: SyncMode) => call<void>("start_sync", { selection, mode }),
  cancelSync: () => call<void>("cancel_sync"),
  scanConflicts: () => call<ConflictScan>("scan_conflicts"),
  resolveConflict: (args: ResolveArgs) => call<void>("resolve_conflict", args),
  loadHistory: (id: number) => call<HistoryView[]>("load_history", { id }),
  restoreHistory: (id: number, saveKey: string, hash: string) => call<void>("restore_history", { id, saveKey, hash }),
  loadSnapshots: (id: number) => call<SnapshotView[]>("load_snapshots", { id }),
  restoreSnapshot: (id: number, saveKey: string, timestamp: string) =>
    call<void>("restore_snapshot", { id, saveKey, timestamp }),
  getSettings: () => call<Settings>("get_settings"),
  saveSettings: (input: SettingsInput) => call<SaveSettingsResult>("save_settings", { ...input }),
  logout: () => call<void>("logout"),
  gameArt: (id: number, groupKey: string) => call<string | null>("game_art", { id, groupKey }),
  openPath: (path: string) => call<void>("open_path", { path }),
  pickFolder: () => call<string | null>("pick_folder"),
  detectSources: () => call<DetectedSource[]>("detect_sources"),
  pickEmulatorApp: () => call<string | null>("pick_emulator_app"),
  detectFromExecutable: (path: string) => call<DetectedSource>("detect_from_executable", { path }),
  detectFolderLayout: (path: string) => call<FolderLayout>("detect_folder_layout", { path }),
  logUi: (level: LogLevel, message: string) => call<void>("log_ui", { level, message }),

  listen: <K extends keyof SyncEvents>(event: K, cb: (payload: SyncEvents[K]) => void) =>
    wrap((b) => b.listen(event, cb)),
  checkUpdate: () => wrap((b) => b.checkUpdate()),
  installUpdate: (onProgress: (p: UpdateProgress) => void) => wrap((b) => b.installUpdate(onProgress)),
  relaunch: () => wrap((b) => b.relaunch()),
};

// Fire-and-forget logging to the Rust log (tagged `[ui]` there). Never throws.
export function logUi(level: LogLevel, message: string): void {
  api.logUi(level, message).catch(() => {});
}
