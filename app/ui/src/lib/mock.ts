// In-memory backend for previewing the UI in a plain browser (`pnpm dev` without Tauri).
// `?mock=setup` starts on the setup wizard, `?mock=locked` on the sign-in screen, `?mock=nouser` on
// the user step.
import type { SyncEvents, Unlisten } from "./api";
import { countOf } from "./format";
import { shiftedTargetId } from "./scans";
import type {
  AppInfo,
  ConflictEntry,
  DetectedSource,
  FolderLayout,
  HistoryView,
  LichiiProfile,
  SaveRow,
  Settings,
  SnapshotView,
  SourceCatalog,
  SyncMode,
  SyncSelection,
  Target,
  TargetInput,
  TargetScan,
  User,
} from "./types";

type Listener = (payload: unknown) => void;

const DEVICE = "desk-pc";
const hoursAgo = (h: number) => new Date(Date.now() - h * 3_600_000).toISOString();
// History versions and snapshots are named by a compact UTC time (`20260907T143100Z`, snapshots
// with milliseconds), as the backend lists them.
const compactHoursAgo = (h: number, millis = false) =>
  hoursAgo(h).replace(millis ? /[-:]/g : /[-:]|\.\d+/g, "");

function seedTargets(): Target[] {
  return [
    { id: 0, name: "Switch", path: "/home/player/switch/JKSV", adapter: "jksv", system: "switch", preset: null, saveDir: null },
    { id: 1, name: "Lichii", path: "/home/player/.local/share/lichii", adapter: "lichii", system: "switch", preset: null, saveDir: null },
    { id: 2, name: "RetroArch", path: "/home/player/roms", adapter: "rom_keyed", system: "gba", preset: "retroarch", saveDir: "/home/player/.config/retroarch/saves" },
    { id: 3, name: "melonDS", path: "/home/player/roms/nds", adapter: "rom_keyed", system: "nds", preset: "melonds", saveDir: null },
  ];
}

type Seed = [targetId: number, groupKey: string, name: string, system: string, kind: SaveRow["status"]["kind"], remoteOnly?: boolean];

const SEEDS: Seed[] = [
  [2, "gba/POKEMON EMER/battery", "Pokémon Emerald", "gba", "ahead"],
  [0, "0100152000022000", "Mario Kart 8 Deluxe", "switch", "inSync"],
  [0, "01006F8002326000", "Animal Crossing: New Horizons", "switch", "conflict"],
  [3, "nds/POKEMON HG/battery", "Pokémon HeartGold", "nds", "inSync"],
  [2, "gba/METROID4/battery", "Metroid Fusion", "gba", "behind"],
  [0, "010074F013262000", "Xenoblade Chronicles 3", "switch", "inSync"],
  [2, "gba/ZELDA MINISH/battery", "The Minish Cap", "gba", "inSync"],
  [1, "0100A6301214E000", "Fire Emblem Engage", "switch", "inSync"],
  [2, "gba/GOLDEN SUN/battery", "Golden Sun", "gba", "behind", true],
  [1, "0100C2500FC20000", "Splatoon 3", "switch", "ahead"],
  [0, "01007EF00011E000", "The Legend of Zelda: Breath of the Wild", "switch", "inSync"],
  [3, "nds/MARIO KART DS/battery", "Mario Kart DS", "nds", "error"],
];

function seedRows(): SaveRow[] {
  return SEEDS.map(([targetId, groupKey, name, system, kind, remoteOnly = false], i) => ({
    targetId,
    groupKey,
    name,
    slot: system === "switch" ? "main" : "battery",
    system,
    status: kind === "error" ? { kind, message: "The save file could not be read. Check that the folder still exists." } : { kind },
    remoteOnly,
    localMtime: remoteOnly ? null : hoursAgo(2 + i * 5),
    remoteMtime: hoursAgo(20 + i * 7),
    remoteDevice: i % 2 === 0 ? "switch-oled" : "steamdeck",
  }));
}

const CATALOG: SourceCatalog = {
  adapters: [
    { id: "jksv", label: "JKSV (Switch)", needsSystem: true, fixedSystem: null, usesPresets: false, systems: ["switch"] },
    { id: "mgba", label: "mGBA", needsSystem: true, fixedSystem: null, usesPresets: false, systems: ["gba", "gbc", "gb"] },
    { id: "rom_keyed", label: "ROM folder", needsSystem: false, fixedSystem: null, usesPresets: true, systems: [] },
    { id: "twilight", label: "TWiLight Menu++", needsSystem: false, fixedSystem: null, usesPresets: false, systems: [] },
    { id: "checkpoint", label: "Checkpoint (3DS)", needsSystem: true, fixedSystem: null, usesPresets: false, systems: ["3ds", "switch"] },
    { id: "lichii", label: "Lichii (Switch emulator)", needsSystem: true, fixedSystem: "switch", usesPresets: false, systems: ["switch"] },
  ],
  presets: [
    { id: "retroarch", label: "RetroArch", needsSaveDir: true },
    { id: "melonds", label: "melonDS", needsSaveDir: false },
    { id: "drastic", label: "DraStic", needsSaveDir: true },
  ],
};

// The demo reads a folder's layout from its name ("…/jksv", "…/empty"); anything else is a ROM folder
// with its saves beside the ROMs. A layout holds the systems its catalog entry lists.
const detectedLayout = (adapter: string, savesBesideRoms = false): FolderLayout => ({
  kind: "detected",
  adapter,
  systems: CATALOG.adapters.find((a) => a.id === adapter)?.systems ?? [],
  savesBesideRoms,
});

const FOLDER_LAYOUTS: [needle: string, layout: FolderLayout][] = [
  ...["lichii", "twilight", "checkpoint", "jksv", "mgba"].map((id): [string, FolderLayout] => [id, detectedLayout(id)]),
  ["empty", { kind: "empty" }],
  ["missing", { kind: "missing" }],
];

function folderLayout(path: string): FolderLayout {
  const lower = path.toLowerCase();
  const hit = FOLDER_LAYOUTS.find(([needle]) => lower.includes(needle));
  return hit?.[1] ?? detectedLayout("rom_keyed", true);
}

const DETECTED: DetectedSource[] = [
  {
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
    },
    romFolders: ["/home/player/roms", "/home/player/Games/gba"],
    saveCount: 4,
    alreadyAdded: false,
    notes: [],
  },
  {
    emulator: "melonds",
    emulatorLabel: "melonDS",
    origin: "flatpak",
    originLabel: "Flatpak install",
    configPath: "/home/player/.var/app/net.kuribo64.melonDS/config/melonDS/melonDS.toml",
    target: { name: "melonDS", path: "", adapter: "rom_keyed", system: "", preset: "melonds", saveDir: null },
    romFolders: [],
    saveCount: null,
    alreadyAdded: false,
    notes: ["No ROM folder in melonDS's recent games: choose the folder holding your ROMs."],
  },
];

function hash(seed: string): string {
  let h = 2166136261;
  for (const c of seed) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  return ((h >>> 0).toString(16) + "a3f09c1d77e2b4").slice(0, 16);
}

const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));

export function createMockBackend() {
  const mode = new URLSearchParams(window.location.search).get("mock");
  const state = {
    configured: mode !== "setup",
    unlocked: mode !== "setup" && mode !== "locked",
    serverUrl: "https://saves.home.example",
    username: "player" as string | null,
    users: [
      { slug: "player", name: "Player" },
      { slug: "sam", name: "Sam" },
    ] as User[],
    user: (mode === "setup" || mode === "nouser" ? null : { slug: "player", name: "Player" }) as User | null,
    targets: seedTargets(),
    rows: seedRows(),
    settings: { conflictPolicy: "prompt", safetyBackup: true, autoSync: true, startAtLogin: false },
    syncTimer: 0 as number | ReturnType<typeof setTimeout>,
    cancelled: false,
  };
  const listeners = new Map<string, Set<Listener>>();
  const emit = (event: string, payload: unknown) => listeners.get(event)?.forEach((cb) => cb(payload));

  const conflicts = (): ConflictEntry[] =>
    state.rows
      .filter((r) => r.status.kind === "conflict")
      .map((r) => ({
        targetId: r.targetId,
        label: r.name,
        saveKey: r.groupKey,
        local: { hash: hash(r.groupKey + "l"), mtime: r.localMtime ?? hoursAgo(1), deviceId: DEVICE },
        remote: { hash: hash(r.groupKey + "r"), mtime: r.remoteMtime ?? hoursAgo(3), deviceId: r.remoteDevice },
        remoteHash: hash(r.groupKey + "r"),
        headMtime: r.remoteMtime ?? hoursAgo(3),
      }));

  const scan = (id: number): TargetScan => ({
    targetId: id,
    rows: state.rows.filter((r) => r.targetId === id),
    conflicts: conflicts().filter((c) => c.targetId === id),
    error: null,
  });

  const requireUnlocked = () => {
    if (!state.unlocked) throw { code: "locked", message: "Sign in to Waystone first." };
  };

  const runSync = (selection: SyncSelection, mode: SyncMode) => {
    const picked = state.rows.filter((r) => {
      if (selection.kind === "target") return r.targetId === selection.id;
      if (selection.kind === "save") return r.targetId === selection.id && r.groupKey === selection.groupKey;
      return true;
    });
    const work = picked.filter((r) =>
      mode === "push" ? r.status.kind === "ahead" : mode === "pull" ? r.status.kind === "behind" : ["ahead", "behind"].includes(r.status.kind),
    );
    state.cancelled = false;
    emit("sync://started", { total: work.length });
    let i = 0;
    let pushed = 0;
    let pulled = 0;
    const step = () => {
      if (state.cancelled || i >= work.length) {
        const conflictCount = picked.filter((r) => r.status.kind === "conflict").length;
        const errorRows = picked.filter((r) => r.status.kind === "error");
        emit("sync://finished", {
          pushed,
          pulled,
          inSync: picked.length - pushed - pulled - conflictCount - errorRows.length,
          conflicts: conflictCount,
          errors: errorRows.length,
          errorMessages: errorRows.map((r) => `${r.name}: ${r.status.message ?? "failed"}`),
          cancelled: state.cancelled,
          headline: state.cancelled
            ? "Sync cancelled."
            : `Pushed ${pushed}, pulled ${pulled}, ${countOf(conflictCount, "conflict")}.`,
          auto: false,
        });
        return;
      }
      const row = work[i];
      const phase = row.status.kind === "ahead" ? "pushing" : "pulling";
      emit("sync://item", { index: i, total: work.length, name: row.name, phase });
      state.syncTimer = setTimeout(() => {
        if (phase === "pushing") {
          pushed++;
          row.remoteDevice = null;
        } else pulled++;
        row.status = { kind: "inSync" };
        row.remoteOnly = false;
        row.localMtime = row.remoteMtime = new Date().toISOString();
        i++;
        step();
      }, 900);
    };
    setTimeout(step, 50);
  };

  const commands: Record<string, (args: Record<string, unknown>) => unknown> = {
    app_info: (): AppInfo => ({
      version: "0.8.0",
      deviceId: DEVICE,
      configured: state.configured,
      serverUrl: state.configured ? state.serverUrl : "",
      username: state.username,
      user: state.user,
      unlocked: state.unlocked,
      logDir: "/home/player/.local/state/waystone/logs",
    }),
    session_restore: () => ({ unlocked: state.unlocked, offline: null }),
    sign_in_info: () => ({ needsWebdavPassword: !!state.username, offline: null }),
    sign_in: (a) => {
      if (a.webdavPassword === "wrong") throw { code: "failed", message: "PROPFIND / returned 401 Unauthorized" };
      state.unlocked = true;
    },
    check_server_url: (a) => {
      if (!/^https?:\/\//.test(String(a.serverUrl).trim())) {
        throw { code: "invalid", message: "Server URL must start with http:// or https://" };
      }
    },
    setup: (a) => {
      if (a.webdavPassword === "wrong") throw { code: "failed", message: "PROPFIND / returned 401 Unauthorized" };
      state.configured = true;
      state.unlocked = true;
      state.serverUrl = String(a.serverUrl);
      state.username = String(a.username);
    },
    list_users: () => (requireUnlocked(), state.users),
    choose_user: (a) => {
      requireUnlocked();
      const name = String(a.name).trim();
      if (!name) throw { code: "invalid", message: "Name the user." };
      const slug = name.toLowerCase().replace(/[^a-z0-9_-]/g, "-");
      const user = state.users.find((u) => u.slug === slug) ?? { slug, name };
      if (!state.users.includes(user)) state.users = [...state.users, user];
      state.user = user;
      return user;
    },
    lichii_profiles: (): LichiiProfile[] => [
      { id: "00112233445566778899aabbccddeeff", name: "Player" },
      { id: "42424242424242424242424242424242", name: "Guest" },
    ],
    list_targets: () => (requireUnlocked(), state.targets),
    upsert_target: (a) => {
      const submitted = a.target as TargetInput;
      if (!submitted.name.trim()) throw { code: "invalid", message: "Give this source a name." };
      const fixed = CATALOG.adapters.find((ad) => ad.id === submitted.adapter)?.fixedSystem;
      const input = { ...submitted, system: fixed ?? submitted.system };
      if (a.id == null) state.targets.push({ ...input, id: state.targets.length });
      else state.targets = state.targets.map((t) => (t.id === a.id ? { ...input, id: t.id } : t));
      return state.targets;
    },
    // Target ids are indexes, as in the real backend: the later ones shift down.
    remove_target: (a) => {
      const removed = Number(a.id);
      state.targets = state.targets.filter((t) => t.id !== removed).map((t, id) => ({ ...t, id }));
      state.rows = state.rows.flatMap((r) => {
        const targetId = shiftedTargetId(r.targetId, removed);
        return targetId == null ? [] : [{ ...r, targetId }];
      });
      return state.targets;
    },
    source_catalog: () => CATALOG,
    scan_target: (a) => scan(Number(a.id)),
    scan_all: () => (requireUnlocked(), state.targets.map((t) => scan(t.id))),
    start_sync: (a) => runSync(a.selection as SyncSelection, a.mode as SyncMode),
    cancel_sync: () => {
      state.cancelled = true;
    },
    scan_conflicts: () => ({ conflicts: conflicts(), error: null }),
    resolve_conflict: (a) => {
      const row = state.rows.find((r) => r.targetId === a.targetId && r.groupKey === a.groupKey);
      if (row) row.status = { kind: "inSync" };
    },
    load_history: (a): HistoryView[] =>
      state.rows
        .filter((r) => r.targetId === a.id && !r.remoteOnly)
        .flatMap((r, i) =>
          [0, 1, 2].map((n) => ({
            targetId: r.targetId,
            saveKey: r.groupKey,
            label: r.name,
            timestamp: compactHoursAgo(6 + n * 30 + i),
            deviceId: n % 2 ? "switch-oled" : DEVICE,
            hash: hash(`${r.groupKey}${n}`),
            mtime: hoursAgo(6 + n * 30 + i),
          })),
        ),
    restore_history: () => undefined,
    load_snapshots: (a): SnapshotView[] =>
      state.rows
        .filter((r) => r.targetId === a.id && !r.remoteOnly)
        .flatMap((r, i) =>
          [0, 1].map((n) => ({
            targetId: r.targetId,
            saveKey: r.groupKey,
            label: r.name,
            timestamp: compactHoursAgo(12 + n * 48 + i, true),
            fileCount: r.system === "switch" ? 3 + n : 1,
            totalBytes: r.system === "switch" ? 1_843_200 + n * 4096 : 131_072,
          })),
        ),
    restore_snapshot: () => undefined,
    get_settings: (): Settings => ({
      serverUrl: state.serverUrl,
      username: state.username,
      conflictPolicy: state.settings.conflictPolicy,
      safetyBackup: state.settings.safetyBackup,
      autoSync: state.settings.autoSync,
      startAtLogin: state.settings.startAtLogin,
      user: state.user,
      conflictPolicies: [
        { id: "prompt", label: "Ask me" },
        { id: "newestWins", label: "Newest save wins (older one kept in history)" },
      ],
    }),
    save_settings: (a) => {
      const urlChanged = a.serverUrl !== state.serverUrl;
      state.serverUrl = String(a.serverUrl);
      state.username = (a.username as string | null) ?? null;
      state.settings = {
        conflictPolicy: String(a.conflictPolicy),
        safetyBackup: Boolean(a.safetyBackup),
        autoSync: Boolean(a.autoSync),
        startAtLogin: Boolean(a.startAtLogin),
      };
      if (urlChanged) state.unlocked = false;
      return { effect: urlChanged ? "clearSession" : a.webdavPassword ? "rebuildCreds" : "none" };
    },
    logout: () => {
      state.unlocked = false;
    },
    game_art: () => null,
    open_path: () => undefined,
    pick_folder: () => "/home/player/roms/gba",
    detect_folder_layout: (a) => folderLayout(String(a.path)),
    detect_sources: () => DETECTED,
    pick_emulator_app: () => "/home/player/Applications/RetroArch.AppImage",
    detect_from_executable: (a) => {
      if (!/retroarch/i.test(String(a.path))) {
        const file = String(a.path).split(/[\\/]/).pop();
        throw {
          code: "invalid",
          message: `${file} is not an emulator Waystone knows. Supported: RetroArch, mGBA, melonDS, Lichii.`,
        };
      }
      return { ...DETECTED[0], origin: "portable", originLabel: "Portable install next to the app" };
    },
    log_ui: () => undefined,
  };

  return {
    invoke: async <T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> => {
      await delay(cmd === "scan_all" ? 400 : 60);
      const fn = commands[cmd];
      if (!fn) throw { code: "failed", message: `Unknown command ${cmd}` };
      return fn(args) as T;
    },
    listen: async <K extends keyof SyncEvents>(event: K, cb: (payload: SyncEvents[K]) => void): Promise<Unlisten> => {
      const set = listeners.get(event) ?? new Set();
      listeners.set(event, set);
      set.add(cb as Listener);
      return () => set.delete(cb as Listener);
    },
    checkUpdate: async () => {
      await delay(500);
      return { available: true as const, currentVersion: "0.8.0", version: "0.8.1", notes: null };
    },
    installUpdate: async (onProgress: (p: { downloaded: number; total: number | null }) => void) => {
      const total = 8_000_000;
      for (let d = 0; d <= total; d += 1_000_000) {
        onProgress({ downloaded: d, total });
        await delay(150);
      }
    },
    relaunch: async () => {
      window.location.reload();
    },
  };
}
