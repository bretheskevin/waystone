# Desktop library + Tauri app

- `desktop/` (`waystone-desktop`) is a UI-agnostic **library**: `actions` return values (DTOs in
  `model`, camelCase serde), `settings::apply_settings` is pure (caller saves the config). The GUI
  owns transient UI state (queued conflict resolutions, offline banners, selection).
- `app/` (`waystone-app`) is the only binary, `waystone`: the Tauri GUI without arguments (or with
  exactly `--background`, the login item's flag: started hidden, `main.rs` `launch_of`), the CLI
  (`waystone_desktop::cli::run_from`) with any other argument. Release builds use the Windows GUI
  subsystem; `main.rs` `attach_parent_console` attaches the parent console only when stdout has
  no handle, so piped output (`waystone.exe --version | ...`) still reaches the pipe.
- **Gotcha:** the last `SessionCreds` / `BlockingWebDav` must be dropped on a blocking thread
  (reqwest's blocking client panics when dropped inside the tokio runtime): `desktop::actions`
  `drop_off_runtime` / `HeldSession` (whose `Drop` does the same), shared by the app
  (`AppState::replace_session` / `forget_session`, commands, auto sync) and `waystone watch`.
- `app/tauri.conf.json` `version` must equal the repo-root `VERSION`: `app/build.rs` fails the
  build otherwise (and a unit test in `main.rs` checks it). Bump both on release.
- Tauri CLI layout: `tauri.conf.json` sits directly in `app/` (no `src-tauri`); the CLI runs
  `beforeDevCommand` / `beforeBuildCommand` in the discovered frontend dir `app/ui` (where
  `package.json` is), hence plain `pnpm dev` / `pnpm build`. Run `cargo tauri build|dev` from `app/`.
- `tauri::generate_context!` needs `app/ui/dist` to exist at compile time (a placeholder
  `index.html` is enough for `cargo test`/`clippy`).
- Command args are the contract keys at top level (Tauri maps camelCase JS args to snake_case
  params); errors are `{code, message}` from `app/src/error.rs` `CmdError`.
- Smoke test: `dufs` image is distroless and needs an existing dir:
  `docker run -d --rm -p 5055:5000 --tmpfs /data sigoden/dufs /data -A`. No secret service in
  `vscreen`, so the keychain write only warns.
- **Target ids are config list positions** (`targets[i]`), in the CLI and the GUI. Removing a
  source shifts every later id: the frontend shifts its cached scans, conflicts and selection
  (`app/ui/src/lib/scans.ts` `shiftedTargetId`), cancels and reruns an in-flight library scan,
  and drops a single-source rescan that answers after the source list changed (`SourceTabs.tsx`).
  Any new per-target cache or late async result needs the same care. Game art is cached by
  adapter + folder + save, not by id, for this reason.
- Emulator detection (`detect_sources`, `detect_from_executable`) only **proposes** a source: the
  UI pre-fills `SourceForm` (remounted with a `key` + `initial`), nothing is added until the user
  submits. `useDetected` has `staleTime: Infinity` (one scan per app start, "Detect again"
  refetches). Adding or removing a source calls `refreshDetected`, since `alreadyAdded` follows the
  source list; `useDetected` selects only the not-yet-added ones. The banner's "Dismiss" lives in
  `features/library/detectedBannerStore.ts` so it survives screen changes (reset in
  `renderWithClient`). An unknown picked app is `NotAnEmulator` → `invalid`, shown under
  `EmulatorAppPicker` (above the form); forms route a rejected command through
  `lib/notify.ts` `reportRejection` (`invalid` inline, anything else as a toast). The form's
  fields are `waystone_desktop::model::TargetInput` both ways: what `upsert_target` takes and what
  a detection proposes (`target_from_input` builds the `SyncTarget`).
- `SourceForm` has no layout select: the adapter comes from `detect_folder_layout`
  (`features/library/useFolderLayout.ts`), run only once the user types (300 ms debounce,
  `lib/useDebounced.ts`) or browses a folder. Until then a seed (edited `target` or a proposal's
  `initial`) keeps its stored adapter/preset, and a `RomFolderChoices` pick returns to the seed.
  The user chose: empty/missing/unreadable folders are refused (submit disabled), System shows
  only for > 1 plausible system. **Gotchas:** the query runs only when the debounced path equals
  the current one, else a cleared field re-reads the old folder; its results are never fresh
  (`staleTime: 0`, against the app's 30 s), so a folder typed again is read again, and browsing
  the same folder again invalidates its cached result (the user may have just filled it), as the
  path does not change.
- One busy slot (`AppState::claim_busy` → `BusyGuard`, freed on drop) covers sync, conflict
  resolve and history/snapshot restore: they all write the same local save and server head. The
  guard also holds the cross-process `desktop::sync_lock` (a claim fails while `waystone watch`
  syncs; a lock-file I/O error only warns and the claim proceeds without it: `sync_lock::claim`,
  shared by the GUI, watch and the writing CLI commands). `BusyGuard` closes the lock before it
  frees the slot, else a claim in between finds the lock still held. The
  updater's relaunch waits until nothing is writing (`features/settings/writing.ts`).
- `sync_run::RunMode::AutoPush` (automatic sync) plans like `Sync` but never pulls (the user's
  choice: a running emulator could write its in-memory save over a pulled one): plain pulls are
  dropped (left for a manual sync), a conflict the server won under NewestWins becomes
  `PlanAction::Conflict` (counted, skipped). `RunMode::Push` is a forced push (ignores the server
  head), so never use it for automatic pushes.
- An unreadable `config.json` is renamed `config.json.unreadable-<unix secs>` before the GUI starts
  from defaults (`app/src/main.rs` `set_aside`), else the first save would overwrite the sources.
- PROPFIND hrefs are absolute paths (`/<base path>/…`): build child URLs from the collection path
  plus the href's last segment (`waystone_sync::orchestration::json_children`), never by joining
  the href to the server URL, which breaks on a server URL with a path.
- Auto sync is a service, not the UI: the engine in `desktop/src/auto_sync.rs`, which the GUI
  runs through `app/src/auto_sync.rs` (`GuiHost`, `start`/`reconfigure`/`retry_now`): a
  `notify` watcher on what each target reads (its `path` narrowed to the adapter's
  `waystone_core::adapters::watched_paths`, and its `save_dir`) feeds a pure `Scheduler` keyed by the target's **folder**
  (never its id); a folder is pushed (`RunMode::AutoPush`, one run per target of that folder:
  several sources may share one, nothing enforces unique paths) once quiet for 8 s; one full
  `RunMode::Sync` runs when the service starts. Event paths map back through `root_map` (each
  read path, plus its folder's and its own canonical path: macOS FSEvents reports
  symlink-resolved paths) to **every** target folder whose read path holds them (`folders_of`:
  nested sources may all read the changed save); an event outside every read path (Lichii's
  log/, shader/) is dropped, so it never resets the quiet timer. It shares
  the busy slot (retries after 5 s) and backs off 30 s doubling to 10 min when locked/offline; the
  slot is freed before a batch's last `sync://finished`, including a cancelled or offline early
  end. Any command that saves the sources or server must call `auto_sync::reconfigure` (it
  rebuilds the watches off the async workers, one call at a time, and lifts the backoff); `sign_in`
  calls `auto_sync::retry_now`. `sync://finished` carries `auto: true` for its runs. The window
  starts invisible (`tauri.conf.json` `visible: false`) and `setup` shows it unless hidden;
  closing it hides to the tray only while auto sync is on (`main.rs` `on_window_event`).
  `commands::restore_into` (behind `AppState::restore_lock`) is the one keychain restore path;
  `forget_session` takes the same lock, so a logout never races a background restore.
- The UI-agnostic auto sync engine lives in `desktop/src/auto_sync.rs` (`AutoSync::run` generic
  over `AutoSyncHost`: the shell gives session, busy claim, sink, `finished`, `notice`); the
  watcher callback holds a `Weak<AutoSync>` (no cycle). Shells update the watches through
  `AutoSync::follow` (off the async workers); watch installs its first watches before its config
  reloader starts, so a reload never loses to the older startup config. The host's `Session`
  type is dropped inside the async runner, so it must drop `SessionCreds` off the runtime (GUI
  and watch: `HeldSession`).
  `desktop::sync_lock` is the cross-process sync lock (`<config dir>/sync.lock`, std
  `File::try_lock`, flock on Linux: two opens in the same process also conflict), held per run
  by every writing operation. `desktop::sources` holds the source list edits shared by the app
  and `waystone source` (`add_source` auto-detects the adapter via `detect_folder_layout` and
  stores absolute folders: the config is read by processes started in other folders).
- `waystone watch` is `desktop/src/watch.rs` `CliHost` over the same engine (user's choices: it
  ignores the config's `auto_sync`; never prompts). Its session comes from
  `cli_session::open_headless`: keychain session, else `WAYSTONE_WEBDAV_PASSWORD` (`secret_from`:
  `NAME` or `NAME_FILE`; tests inject the env through `open_headless_with` and a local stub HTTP
  server, `logged_stub_server` also records the request lines);
  `Ok(None)` = offline or `is_transient` (no answer, HTTP 408/429/5xx: matched on the WebDAV
  error text, which carries no typed status), retried; `Err` = fatal, exit 1 (an unreadable or
  empty `_FILE` too, where the other commands only warn about an unreadable WebDAV password
  file). `--no-keychain` /
  `WAYSTONE_NO_KEYCHAIN` is a global `Cli` flag (user's choice: every CLI command, not the GUI):
  `cli::run` builds the store (`keychain::store`, the only place `OsKeychain` is built for the
  CLI) and the prompt (`cli_session::prompt_for`: without the keychain it prompts only when stdin
  is a terminal, else fails naming the password variables) once, passed as `cli::Login` (the
  store itself moves into `watch::run`). A
  sign-in's remember then fails in `NoKeychain::set` and is only warned. Its bool needs clap's
  `FalseyValueParser`: SetTrue's default parser refuses `1`; tests parse through `parse_cli`,
  which drops the arg's `env` so a WAYSTONE_NO_KEYCHAIN in the test process can't flake them.
  A second `notify` watcher on the config dir reloads `config.json` (500 ms
  debounce, `config_change`); another server, WebDAV login or user drops the cached session. Its callback must
  not log for other files: `waystone.log` lives in the same dir. The writing CLI commands
  (`run_planned` unless dry run, history/snapshot restore) take `sync_lock` and refuse with
  `AnotherSyncRunning` when it is held.
- Saves are not encrypted: a session is the WebDAV login only. `actions::setup` (GUI setup,
  `waystone init`) runs `mkdir_p("/")` then a PROPFIND of the root (`check_login`) and remembers
  the session; `actions::sign_in` (GUI sign-in screen, CLI `open_with` without a keychain session,
  `open_headless`) only the PROPFIND. Nothing reads or writes `/keys.json`. An old keychain entry
  carrying `mdk_hex` still loads (serde ignores the field). The GUI's "not signed in" error code is
  still `locked`, and `AppInfo`/`SessionState` still say `unlocked` (= signed in).
- **Users (shared server):** one user per install, `WaystoneConfig.user: Option<waystone_core::users::User>`
  (config only; the keychain stays keyed by server URL + WebDAV login). Every sync client is built on
  `user_base_url(server, slug)` (`actions::session_base_url`), so sync paths are unchanged; only
  the login check (`PROPFIND /`), `list_users`, `create_user` and `ensure_user_space` use a root
  client (`actions::with_root_dav`). No user = no sync: `config::require_user` fails with the typed
  `NoUser` (the app's `ErrorCode::NoUser`, code `no_user`; `require_session` checks it; the GUI
  auto sync host returns no session; `open_with`/`open_headless` refuse). `actions::setup`
  signs in on the root (no user yet); `sign_in`/`open_session` ensure the user space once
  (failure only logged), `restore_session` does it in the background (an offline start must not
  wait). A user switch keeps the password and moves the clients (`actions::rebase_creds`);
  `watch::config_change` treats a user change as `Session`. Rule "another server has other
  users": `WaystoneConfig::user_for(server)` keeps the user on the same server URL only, used by
  the app's `with_server` (setup), `settings::apply_settings` and CLI `init` (`cli_session::init_user`:
  `--user`, else the user kept for that server, else refused before any request). GUI:
  `choose_user` claims the busy slot (a running sync writes to the old space), saves, rebases,
  `auto_sync::reconfigure`; `list_users` lists the configured server with the session's login.
  Frontend: `UserStep` (setup's second step, and App routing when signed in with
  `AppInfo.user` null) and Settings' `UserSection` share `features/setup/UserPicker.tsx`; every
  pick (setup, user step after a server change, Settings) calls `lib/queries.ts` `resetUserCaches`
  and clears the selection. `SourceForm` keeps Save disabled while `useLichiiProfile` reads the
  folder's profiles (else the previous folder's stored profile id could be saved).
