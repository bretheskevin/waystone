import { vi } from "vitest";
import type {
  AppInfo,
  DetectedLayout,
  DetectedSource,
  FolderLayout,
  LichiiProfile,
  SaveRow,
  Settings,
  SourceCatalog,
  Target,
  TargetInput,
  TargetScan,
  User,
} from "@/lib/types";

export const user = (name: string, slug = name.toLowerCase()): User => ({ slug, name });

export const appInfo = (over: Partial<AppInfo> = {}): AppInfo => ({
  version: "0.8.0",
  deviceId: "desk-pc",
  configured: true,
  serverUrl: "https://saves.example.test",
  username: "player",
  user: user("Kevin"),
  unlocked: true,
  logDir: "/logs",
  ...over,
});

export const target = (over: Partial<Target> = {}): Target => ({
  id: 1,
  name: "RetroArch",
  path: "/roms",
  adapter: "rom_keyed",
  system: "gba",
  preset: "retroarch",
  saveDir: "/saves",
  ...over,
});

export const detected = (over: Partial<DetectedSource> = {}, targetOver: Partial<TargetInput> = {}): DetectedSource => ({
  emulator: "retroarch",
  emulatorLabel: "RetroArch",
  origin: "config",
  originLabel: "RetroArch's settings (retroarch.cfg)",
  configPath: "/home/player/.config/retroarch/retroarch.cfg",
  target: {
    name: "RetroArch",
    path: "/home/player/roms",
    adapter: "rom_keyed",
    system: "",
    preset: "retroarch",
    saveDir: "/home/player/.config/retroarch/saves",
    ...targetOver,
  },
  romFolders: ["/home/player/roms"],
  saveCount: 3,
  alreadyAdded: false,
  notes: [],
  ...over,
});

export const row = (over: Partial<SaveRow> = {}): SaveRow => ({
  targetId: 1,
  groupKey: "gba/EMERALD/battery",
  name: "Pokémon Emerald",
  slot: "battery",
  system: "gba",
  status: { kind: "inSync" },
  remoteOnly: false,
  localMtime: "2026-12-25T21:14:00Z",
  remoteMtime: "2026-12-24T18:02:00Z",
  remoteDevice: "switch-oled",
  ...over,
});

export const scan = (rows: SaveRow[], over: Partial<TargetScan> = {}): TargetScan => ({
  targetId: rows[0]?.targetId ?? 1,
  rows,
  conflicts: [],
  error: null,
  ...over,
});

// What `detect_folder_layout` returns for a folder it recognized.
export const foundLayout = (adapter: string, systems: string[], savesBesideRoms = false): DetectedLayout => ({
  kind: "detected",
  adapter,
  systems,
  savesBesideRoms,
});

export const catalog: SourceCatalog = {
  adapters: [
    { id: "rom_keyed", label: "Emulator saves next to ROMs", needsSystem: false, fixedSystem: null, usesPresets: true, systems: [] },
  ],
  presets: [{ id: "retroarch", label: "RetroArch", needsSaveDir: true }],
};

export const settings = (over: Partial<Settings> = {}): Settings => ({
  serverUrl: "https://saves.example.test",
  username: "player",
  conflictPolicy: "prompt",
  safetyBackup: true,
  autoSync: true,
  startAtLogin: false,
  user: user("Kevin"),
  conflictPolicies: [
    { id: "prompt", label: "Ask me" },
    { id: "newestWins", label: "Newest save wins (older one kept in history)" },
  ],
  ...over,
});

export function makeApi() {
  return {
    appInfo: vi.fn().mockResolvedValue(appInfo()),
    sessionRestore: vi.fn().mockResolvedValue({ unlocked: true, offline: null }),
    signInInfo: vi.fn().mockResolvedValue({ needsWebdavPassword: false, offline: null }),
    signIn: vi.fn().mockResolvedValue(undefined),
    checkServerUrl: vi.fn().mockResolvedValue(undefined),
    setup: vi.fn().mockResolvedValue(undefined),
    listUsers: vi.fn().mockResolvedValue([user("Bob"), user("Kevin")]),
    chooseUser: vi.fn().mockImplementation(async (name: string) => user(name.trim())),
    lichiiProfiles: vi.fn().mockResolvedValue([] as LichiiProfile[]),
    listTargets: vi.fn().mockResolvedValue([target()]),
    upsertTarget: vi.fn().mockResolvedValue([target()]),
    removeTarget: vi.fn().mockResolvedValue([]),
    sourceCatalog: vi.fn().mockResolvedValue(catalog),
    scanTarget: vi.fn().mockResolvedValue(scan([row()])),
    scanAll: vi.fn().mockResolvedValue([scan([row()])]),
    startSync: vi.fn().mockResolvedValue(undefined),
    cancelSync: vi.fn().mockResolvedValue(undefined),
    scanConflicts: vi.fn().mockResolvedValue({ conflicts: [], error: null }),
    resolveConflict: vi.fn().mockResolvedValue(undefined),
    loadHistory: vi.fn().mockResolvedValue([]),
    restoreHistory: vi.fn().mockResolvedValue(undefined),
    loadSnapshots: vi.fn().mockResolvedValue([]),
    restoreSnapshot: vi.fn().mockResolvedValue(undefined),
    getSettings: vi.fn().mockResolvedValue(settings()),
    saveSettings: vi.fn().mockResolvedValue({ effect: "none" }),
    logout: vi.fn().mockResolvedValue(undefined),
    gameArt: vi.fn().mockResolvedValue(null),
    openPath: vi.fn().mockResolvedValue(undefined),
    pickFolder: vi.fn().mockResolvedValue(null),
    detectSources: vi.fn().mockResolvedValue([] as DetectedSource[]),
    pickEmulatorApp: vi.fn().mockResolvedValue(null as string | null),
    detectFromExecutable: vi.fn().mockResolvedValue(detected()),
    detectFolderLayout: vi.fn().mockResolvedValue(foundLayout("rom_keyed", []) as FolderLayout),
    logUi: vi.fn().mockResolvedValue(undefined),
    listen: vi.fn().mockResolvedValue(() => {}),
    checkUpdate: vi.fn().mockResolvedValue({ available: false, currentVersion: "0.8.0" }),
    installUpdate: vi.fn().mockResolvedValue(undefined),
    relaunch: vi.fn().mockResolvedValue(undefined),
  };
}

export type MockApi = ReturnType<typeof makeApi>;

// Shared instance swapped into `@/lib/api` by `vi.mock` in each spec.
export const mockApi: MockApi = makeApi();

export function resetApi() {
  Object.assign(mockApi, makeApi());
}

export const apiModule = {
  api: mockApi,
  logUi: vi.fn(),
  onLocked: vi.fn(() => () => {}),
  isTauri: () => false,
};
