# Waystone — Architecture

> Cross-platform game-save sync: back up and share saves across Nintendo Switch,
> Android, and 3DS, spanning emulator saves (mGBA, TWiLight++) and native
> installed-game saves. Public open-source, self-hosted backend.

---

## 1. Locked decisions

| Dimension | Decision |
|---|---|
| Audience | Public open-source from day one |
| Core job | Backup **and** cross-device sync, both core in v1 |
| v1 sources | Native Switch + mGBA (emulator) together |
| v1 devices | Switch + Android + 3DS on-device apps, + desktop app (GUI + CLI) |
| Backend model | Self-hosted (BYO server), shared by several users: one save space per user (`users/<slug>/`), one WebDAV login |
| Backend impl | **Dumb WebDAV** (`dufs`) on Dokploy; no custom server logic |
| Stack | **Rust pure core (no I/O) + native shells per platform** |
| Extraction | On-device homebrew does its own save extraction |
| Transport | On-device apps sync over WiFi directly to WebDAV |
| Conflict policy | Configurable; default **newest-wins + archive loser** |
| Game matching | Strong IDs auto-group; **filename-only matches confirmed once** |
| Save states | **Backed up per-device, never cross-shared** |
| Encryption | **None**: saves are stored as plain zips; confidentiality relies on the WebDAV login + HTTPS |
| Design language | Premium, **native to each platform**, one shared design system |
| Desktop form | Tauri app: GUI + CLI in one `waystone` binary (`app/`), over the UI-agnostic `desktop` library |

---

## 2. Architecture

```
                 ┌─────────────────────────────────────────┐
                 │  core/  (Rust, no_std + alloc, ZERO I/O) │
                 │  • normalized model (SaveId, SaveEntry…) │
                 │  • canonical deterministic ZIP           │
                 │  • sha256 content hashing                │
                 │  • conflict / heads three-way algebra    │
                 │  • adapter FORMAT logic (parse/emit)     │
                 │  exposed: C ABI (cbindgen) + UniFFI      │
                 └─────────────────────────────────────────┘
                     ▲          ▲          ▲          ▲
   native shells own ALL I/O + networking + UI + extraction:
   ┌──────────────┐ ┌──────────┐ ┌────────────┐ ┌─────────────┐
   │ switch/      │ │ 3ds/     │ │ mobile/    │ │ app/        │
   │ C++/libnx    │ │ C++/     │ │ Kotlin +   │ │ Tauri: GUI  │
   │ calls ffi/   │ │ libctru  │ │ Compose,   │ │ (React) +   │
   │ via waystone │ │ calls    │ │ SAF+OkHttp │ │ CLI, one    │
   │ .h C ABI     │ │ ffi/ too │ │ →core via  │ │ `waystone`  │
   │              │ │          │ │ UniFFI     │ │ binary      │
   │              │ │          │ │            │ ├─────────────┤
   │              │ │          │ │            │ │ desktop/    │
   │              │ │          │ │            │ │ Rust library│
   │              │ │          │ │            │ │ (via sync/; │
   │              │ │          │ │            │ │  no C FFI)  │
   └──────────────┘ └──────────┘ └────────────┘ └─────────────┘
                     │ WiFi / HTTPS
                     ▼
        ┌────────────────────────────────────┐
        │ dumb WebDAV (dufs) on user's Dokploy│
        │ Traefik → automatic Let's Encrypt   │
        └────────────────────────────────────┘
```

**Principle:** the correctness-critical logic (packaging, hashing, path slugs,
conflict) is written **once** in Rust and must behave byte-identically on every
platform. It does **no I/O** — bytes in, decisions out — so it compiles cleanly
to every target (no networking / no_std headaches). Everything with I/O
(networking, filesystem, save extraction, UI) lives in the platform-native shell.

The FFI boundary passes **byte buffers and decisions**, never sockets or handles.

**FFI crate (`ffi/`):** `waystone-ffi` wraps `core` in a stable C ABI surface.
Every correctness-critical function is exposed as `extern "C"`, with JSON
strings for structured data and `{ptr,len}` byte buffers for binary. A cbindgen-generated header (`ffi/include/waystone.h`) is
committed and tested for freshness. The Switch and 3DS C++ shells link against
this staticlib.

**Sync crate (`sync/`):** `waystone-sync` is the shared, I/O-free sync
orchestration layer consumed by **both** `desktop` and `mobile` (single source
of truth — DRY). It defines a synchronous `WebDav` trait
(`get`/`put`/`exists`/`propfind`/`mkdir_p`) and provides the top-level
orchestration functions (`push_one`, `pull_one`, `read_remote_heads`,
`fetch_blob`) on top of `core`'s packaging/conflict logic. `desktop`
implements this trait via `BlockingWebDav` (reqwest blocking); async callers
wrap it in `tokio::task::spawn_blocking`. Tested with an in-memory mock
(5 round-trip and conflict tests).

**Desktop library + app (`desktop/`, `app/`):** `waystone-desktop` is a
UI-agnostic library (config, sync runs, adapters, CLI commands, keychain
session). `waystone-app` is the Tauri v2 shell on top of it: one `waystone`
binary that opens the window when started without arguments and runs the CLI
when given some. Its React frontend lives in `app/ui/`. Releases ship it as
installers (`.dmg`, `-setup.exe`, `.AppImage`, `.deb`); the app updates itself
through the Tauri updater (signed bundles listed in the release's `latest.json`).

**Mobile crate (`mobile/`):** `waystone-mobile` is the Android UniFFI 0.32
(proc-macro) binding foundation. It exposes a vertical slice to Kotlin: a
records, a `SyncDecision` enum, `WaystoneError`, a foreign
`WebDav` trait (Kotlin implements it via OkHttp, bridged to
`waystone_sync::WebDav` by a `WebDavBridge` newtype), and free functions
`jksv_normalize`/`push_one`/`pull_one`. Committed generated Kotlin bindings are
kept honest by an up-to-date freshness test. **Host-verified (compile+link
only)** — the Kotlin/Compose app and SAF/OkHttp implementations are not yet
built (require Android SDK/NDK).

---

## 3. Data model (core)

```rust
enum SystemId { Switch, ThreeDS, Nds, Gba, Gbc, Gb, /* extensible */ }

enum SaveKind {
    Battery,    // raw SRAM/.sav → cross-device sync
    SaveState,  // emulator snapshot → per-device backup only
    Native,     // console save archive (folder) → switch↔switch etc. only
}

struct GameRef {
    key: String,              // canonical grouping key
    display_name: String,
    confidence: Confidence,   // Strong | Weak(filename)
    title_id: Option<String>, // Switch/3DS
    serial:   Option<String>, // cart gamecode, e.g. "AGB-BPEE"
    rom_crc:  Option<String>, // from ROM header when present
}

struct SaveId { source: String, system: SystemId, game: GameRef, slot: String, kind: SaveKind }

struct ContentRef {            // metadata only, no bytes
    hash: String,              // sha256 of the canonical (plaintext) zip
    size: u64,
    files: Vec<FileRef>,       // { path, size, hash }
}

struct SaveEntry {
    id: SaveId,
    group_key: String,         // `${system}/${game.key}/${slot}`
    portable: bool,            // battery/native = true, savestate = false
    content: ContentRef,
    mtime: String,             // ISO 8601
}
```

**Grouping key = `system/game.key/slot`** — `source` deliberately excluded so the
same game converges across sources/devices; `system` included so incompatible
saves can never cross-load. Non-portable entries (save states) are namespaced by
`deviceId` in the slot so they back up but never cross-share.

**`game.key` resolution (strongest first):** `title_id` (native) → ROM
`serial`/`rom_crc` (emulator, when ROM present) → normalized filename (**Weak**).
Weak matches across devices are grouped only after a **one-time user confirmation**
("these are the same game"), remembered thereafter.

---

## 4. Canonical packaging + hashing

- Every save (single file or folder) is normalized to a **deterministic ZIP**:
  entries sorted by path, timestamps zeroed, fixed compression settings — so
  identical content yields an identical archive and hash on any platform.
- `ContentRef.hash = sha256(canonical_plaintext_zip)`.
- Content-addressed: blobs are immutable; the plaintext hash is the identity used
  for dedup and change detection (see §6 for its server-side name in each mode).

---

## 5. Server data format (no encryption)

Saves are stored as they are: confidentiality relies on the WebDAV credentials + HTTPS
(an optional client-side encryption mode existed before the first deployment and was
removed). There is no `keys.json`: a device needs only the WebDAV login. The layout is
human-readable: blobs are the plain canonical zip (`blobs/<sha256>.zip`), heads/history are
plain JSON, and path segments go through a readable slug rule
(`core::path::path_segment`, FFI `ws_path_segment`, cross-device contract):

- a name that is non-empty, at most 64 bytes, not `.`/`..`, and only `[A-Za-z0-9._-]` is kept as is;
- otherwise: each other char → `_`, collapse `_` runs, trim `_`/`.` at both ends,
  truncate to 64 chars (empty → `x`), then append `-<first 8 hex of sha256(name)>`
  (e.g. `Pokemon Emerald (U)` → `Pokemon_Emerald_U-3531057c`).

---

## 6. Backend layout (dumb WebDAV)

Race-safety by data model (no server logic, no shared-file writes):

```
webdav:/waystone/
  users/<slug>/                       # one save space per user (slug = path_segment(name))
    user.json                         # {"name": "Kévin"}: the display name
    <sys>/<game>/<slot>/              # path_segment slugs
      heads/<deviceId>.json           # each device writes ONLY its own file
      blobs/<sha256>.zip              # canonical zip, content-addressed
      history/<ts>-<deviceId>.json     # append-only pointers
    <sys>/_titles/<deviceId>.json     # title id -> game name, one per device, plain JSON
                                      # (written by the Switch app, read by `lichii` targets)
```

**Users.** A device syncs under the WebDAV base `<server_url>/users/<slug>`
(`core::users::user_base_url`), so every sync path above is relative to the user's
space; only the login check and the user picker (PROPFIND `users/`, create or join a
user) talk to the server root. The WebDAV login is shared: the split keeps saves
apart, it does not stop a configured device from reading another user's space.
Desktop, 3DS and Android hold one user each (config); the Switch maps each console
account to a user (`sdmc:/waystone/accounts.tsv`), chosen once.

Every mutable pointer is **per-device** (`heads/<deviceId>.json`); blobs and
history are **immutable/append-only**. No two clients ever write the same path →
no lost-update race on plain WebDAV, no `LOCK` needed.

---

## 7. Sync algorithm (three-way detection, never byte-merge)

Per group, per device:

```
local  = hash of the local entry
merged = fold(all heads/<deviceId>.json)  → current head + set of device heads
base   = heads/<thisDevice>.json           # what this device last agreed to

local == head        → in sync            (write base = local)
local == base        → remote advanced    → PULL head → unzip → write() to device
head  == base        → local advanced     → PUSH local blob, update this device head
else                 → CONFLICT (both moved since base)
                        default policy: newest mtime wins as head,
                        loser archived in history/ (never deleted).
                        policy is configurable → {newest-wins+archive | prompt}
```

Nothing is ever destroyed (append-only blobs + history) → "restore previous
version" is always possible. This invariant is the trust anchor of the tool.

---

## 8. Adapters (source plugins)

Pure **format** logic in core (parse/emit); the shell supplies bytes + does I/O.

```rust
trait Adapter {
    fn id(&self) -> &str;                 // "jksv" | "mgba" | "twilight"
    fn systems(&self) -> &[SystemId];
    fn capabilities(&self) -> Caps;       // { writable, multiple_slots, emits }
    // shell calls these with in-memory file trees, not filesystem handles:
    fn normalize(&self, raw: RawTree) -> Vec<SaveEntry>;
    fn to_native(&self, entry: &SaveEntry, blob: Bytes) -> RawTree;
}
```

v1 adapters:
- **jksv** — reads/writes JKSV's on-disk backup layout (`JKSV/<Title>/<backup>/…`);
  system = switch/3ds, key = titleId, kind = native.
- **mgba** — one `.sav` battery per ROM; system = gba/gbc/gb, key = ROM
  serial/CRC (or weak filename), kind = battery/savestate.
- **twilight** — TWiLight++/nds-bootstrap `.sav`, `.pub`/`.prv` (DSiWare), and
  numbered slot saves; system = nds, kind = battery. Core + FFI complete.
- **checkpoint** ([FlagBrew/Checkpoint](https://github.com/FlagBrew/Checkpoint)) —
  Switch folder: `0x<16 UPPERCASE hex titleID> <Name>`; 3DS folder: `0x<5 UPPERCASE hex uniqueID> <Name>`;
  backup subfolder = slot (default `YYYYMMDD-HHMMSS`, or any user-chosen name);
  system = switch/3ds, key = titleID hex (Strong) or folder name (Weak), kind = native.
  Core + FFI complete.
- **lichii** ([zortos293/Lichii](https://github.com/zortos293/Lichii), Switch emulator) —
  target path = Lichii's data dir. Saves live under `nand/user/save/`, in the legacy
  layout (`0000000000000000/<profile id>/<TID>/`, device saves under a zero user) or the
  newer one (`account/<uuid hex>/<TID & ~0xFF>/0/`, `device/<TID>/0/`), which wins when it
  exists. Each source syncs one profile of `nand/system/save/8000000000000010/su/avators/profiles.dat`:
  the one picked in the source (`profile`), else the first. Lichii keys saves by title id while the console keys group keys by game name:
  the desktop fetches and merges every `switch/_titles/<deviceId>.json` (merged into
  `<config dir>/titles/switch.json`, which keeps names the server dropped), overridden per
  target by its `titles` map; saves whose title id has no name, or whose name normalizes like
  another local title's, are skipped with a warning. Group key `switch/<game>/<main|device>`,
  kind = native. A pull replaces the save dir (keeping Lichii's `.yuzu_save_size`) and
  creates it for titles never launched in Lichii. Desktop only.

### Adapter source references
- **JKSV**: https://github.com/J-D-K/JKSV
- **mGBA**: https://github.com/mgba-emu/mgba
- **TWiLight Menu++**: https://github.com/DS-Homebrew/TWiLightMenu
- **nds-bootstrap**: https://github.com/DS-Homebrew/nds-bootstrap
- **Checkpoint**: https://github.com/FlagBrew/Checkpoint
- **Lichii**: https://github.com/zortos293/Lichii (never lichii.org)

---

## 9. Design system

One token set (typography scale, palette, spacing, radii, motion curves, icon
set) → implemented natively per shell. "Same design DNA, platform-appropriate"
(the Apple multi-device approach), **not** a forced iOS skin.

| Shell | UI framework | Notes |
|---|---|---|
| Android | Jetpack Compose, custom theme (not default Material) | closest to premium/iOS-ish |
| Switch | `borealis` (or custom deko3d) | polished, console-native |
| 3DS | `citro2d`/`citro3d` | clean & on-brand; hardware-bounded (400×240 dual) |
| Desktop | Tauri + React (shadcn/ui, Tailwind) | game-library look; `app/ui/src/index.css` mirrors the tokens (checked by `app/ui/src/tokens.test.ts`) |

Design-system tokens live in `design/tokens.json` — a shared, framework-agnostic
source consumed/ported by each shell.

---

## 10. Phased roadmap

**Milestone 1 — buildable & testable on desktop NOW (no console toolchains/hardware):**
- Cargo workspace scaffold; `core` crate with model, canonical zip, sha256,
  conflict/heads, jksv + mgba format adapters — with unit tests + **golden test
  vectors** (input → exact zip bytes → exact hash) that all shells must later pass.
- `desktop` CLI shell (since split into the `desktop` library and the Tauri `app`): WebDAV client, exercises the full pipeline end-to-end
  (extract-format → zip → hash → push/pull → conflict → unzip →
  restore) and acts as a "second device" to validate sync.
- `deploy/`: `dufs` + `docker-compose.yml` for Dokploy; setup README.
- Repo hygiene: `README`, `LICENSE` (GPL-3.0), `CONTRIBUTING`, `ARCHITECTURE.md`,
  `design/tokens.json`.

**M2 — Switch shell** (C++/libnx + borealis; save-mount extraction; core via C ABI).
**Done (host-verified):** two-way sync engine (push + pull + verified HTTPS/TLS)
is complete; a borealis GUI vertical slice (title list + live sync, deko3d
backend) compiles and links with romfs embedded. **Not yet run on hardware**
(UI unverifiable without a display; save-mount requires administrator permissions
at runtime on real hardware).

**M3 — Android shell** (Kotlin/Compose; core via UniFFI; SAF + OkHttp).
**UniFFI binding foundation done (host-verified):** `waystone-sync` and
`waystone-mobile` crates landed; Kotlin bindings generated and kept current by a
freshness test. Kotlin/Compose app, SAF storage, and OkHttp `WebDav`
implementation **not yet built** (require Android SDK/NDK).

**M4 — 3DS shell** (C++/libctru + citro2d; core via C ABI). Not started.

Every shell targets the same server format + golden vectors, so they interoperate
the moment they land.

---

## 11. Pattern references

- **JKSV** (GPL-3.0) — on-disk backup layout to stay compatible with; save-mount
  reference. `github.com/J-D-K/JKSV`
- **Checkpoint** (GPL-3.0) — 3DS+Switch homebrew save-manager patterns.
- **dufs** — the WebDAV backend container. `github.com/sigoden/dufs`
- **ctru-rs / cargo-3ds**, **aarch64-switch-rs / cargo-nx** — console Rust (if any
  shell code goes Rust); **libnx / libctru** (devkitPro) for the C++ shells.
- **UniFFI** — Rust↔Kotlin bindings for Android.
- **borealis** — Switch homebrew UI library.

---

## 12. Deferred / open

- Network transport ergonomics (FTP fallback, LAN discovery) — v1 is direct WebDAV.
- Per-user isolation on the server (one WebDAV login per user) and a hosted service — out of scope.
- GC/pruning policy for `history/` growth.
