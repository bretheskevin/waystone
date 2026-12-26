Language: en-US

# Waystone — proof videos

Instructions to the agent running `kb:recording-proof-video` on a Waystone pull request. Every run
adds to this folder and corrects it where it turned out wrong (step 10 of the skill): what you had to
look up goes in, what you typed by hand twice becomes a script here, a false statement is rewritten
where it stands. Paths below are relative to this folder (`.claude/kb/recording-proof-video/`).

Captions, the PR section and every on-screen text are in English (`Language: en-US`): the repo is
public and the user's rules ask for English PRs. **No narration voice**: the user chose captions
only (`Voice: none`). Never set up a TTS for this project; each scene holds `minMs` long enough to
read its caption (about 3.5 s for one line, 5 s for a Before or After screen).

## 1. Runtime: `desktop-local` (this folder's own, not one of the skill's)

Waystone's proof target is the **Tauri desktop app** (`app/`, binary `waystone`: the GUI without
arguments, the CLI with any argument). It is not a web app, so the skill's two runtimes
(`k8s-ephemeral`, `local-compose`) and its Playwright `proof-kit.js` don't apply. This folder brings
its own, all local on the headless VM:

- the real app runs in a virtual X screen: `vscreen -s 1280x800 -r <raw.mp4> <command>` (Xvfb +
  openbox + an ffmpeg x11grab of the whole screen; it exports `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
  without which WebKitGTK shows a blank window on a VM with no GPU);
- `tauri-driver` (W3C WebDriver, `~/.cargo/bin`) launches the app through `/usr/bin/WebKitWebDriver`
  and drives its webview; `kit/desktop-kit.mjs` talks to it with plain `fetch` (no npm dependency)
  and draws the overlay (caption, badge, frames, pointer) inside the webview;
- the WebDAV server is a throwaway `sigoden/dufs` container on a random `127.0.0.1` port, in-memory;
- each run has its own `HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` under a temp
  run dir, so `config.json`, the log and the device id are the run's, never the developer's.

One command does all of it, cleanup included (trap on EXIT):

```bash
bash scripts/record.sh <worktree> <scenario.mjs> <out-dir> "PR #<n> · <short sha> · local"
```

It builds (section 3), starts dufs, creates the run dir, runs the scenario's `seed.sh`, picks two
free ports for tauri-driver/WebKitWebDriver, runs `kit/run.mjs <scenario>` under `vscreen -r`,
then `kit/cut.mjs` (starts the video at the first caption, drops `rec.wait()` beyond 1.5 s) and the
skill's `contact-sheet`. Out: `<out-dir>/proof.mp4`, `sheet.png`, `timeline.json`, `waystone.log`,
`tauri-driver.log`, `run.log`; on failure `failure.png`, `sheet-raw.png`. Exit codes are the
scenario's: 0, 3 `FEATURE_MISMATCH`, 4 `NO_RESULT`, 1 other; 2 when setup failed.

`PROOF_CALIBRATE=1` runs the same scenario without a video and writes one screenshot per scene to
`<out-dir>/calib/NN-<scene>.png` plus `calib/steps.json` (`visibleBefore` per scene): rehearse with
it and read every screenshot before the take. Calibration and take each start from a fresh run dir
and a fresh dufs, so there is no state to reset between takes.

Run it with the Bash tool's `run_in_background`: a take is about 1 to 2 minutes, a build several.

## 2. MR shapes

Demonstrable: anything a person sees or does in the desktop GUI (`app/ui/`, `app/src/` commands),
and the desktop library behind it (`desktop/`, `sync/`, `core/` adapters) when its effect shows in
the GUI (library statuses, sync result, conflicts, history, snapshots, settings). A CLI-only change
(`desktop/src/cli.rs`) has no terminal scene here yet (the skill's `terminal()` needs Playwright):
UNVERIFIED, open the skill's terminal tab with `startRecording` beside the app, or film its effect
in the GUI after a `before()` that runs the CLI.

Refused, with the line to write:
- Changes only to the console shells: `Pas de vidéo : the change runs on the Switch/3DS console
  shell (switch/, 3ds/), which can't be run or filmed on this VM`.
- Changes only to the Android/mobile shell: `Pas de vidéo : the change is in the Android app
  (android/, mobile/), which has no emulator on this VM`.
- CI, release workflow, updater signing, packaging (`.github/`, `deploy/`, bundles): `Pas de vidéo :
  release/CI change, nothing to show in the app`.
- The self-update flow (Settings, update section): `Pas de vidéo : the updater needs a signed
  release on GitHub; the debug build has no update feed to reach` (UNVERIFIED: a local
  `latest.json` served next to dufs might work; not tried).
- Native dialogs (the folder picker behind **Browse**, the recovery-key **Save to file** dialog):
  not drivable through WebDriver; film the typed path instead (the Folder fields accept typing) and
  say so in the caption.

## 3. Setup: building the MR's code

`scripts/build.sh <worktree>` (record.sh calls it unless `PROOF_SKIP_BUILD=1`):
`pnpm --dir app/ui install --frozen-lockfile && pnpm --dir app/ui build`, then
`CARGO_BUILD_JOBS=2 cargo build -p waystone-app`, from the MR's worktree; prints the binary
(`<target-dir>/debug/waystone`). About 20 s when only the app crate changed.
- `tauri::generate_context!` embeds `app/ui/dist` at compile time: build the frontend first, or
  the app shows the previous UI.
- A plain `cargo build` binary serves the embedded frontend: no `pnpm dev`, no `cargo tauri` needed
  (checked: it shows the setup screen with no dev server on 1420).
- Two cargo jobs only: 10 GB for the whole VM, and other sessions build too (cargo waits on the
  target dir's lock when one does). One build at a time.
- When other agents are editing the same worktree, copy the binary out
  (`cp target/debug/waystone <workdir>/waystone`) and pass `PROOF_SKIP_BUILD=1 PROOF_APP=<copy>`, so
  a rebuild in the middle of a take doesn't swap it.
- Fix MRs: the base SHA builds the same way from a second worktree of the base commit
  (`git worktree add <dir> <base>`), with its own target dir (`CARGO_TARGET_DIR=<dir>/target`, a
  full build: about 10 min with 2 jobs, UNVERIFIED). Record the bug chapter as its own take with
  the base binary, then the fix take; deliver them as two videos or concatenate them with ffmpeg.

## 4. Accounts and login

No accounts: dufs runs with `-A` (no auth, every method allowed). The setup wizard still requires a
username and a password: type `proof` / `proof` (fill the password with `rec.fill`, never echoed).
The server URL is the run's `ctx.davUrl`, the dufs root (`http://127.0.0.1:<port>`), never a
sub-path: see « Open defects ».

Session: there is no secret service on this VM, so the keychain write only logs a warning and the
session lives in memory. An app started on an already set-up config opens on **Unlock** ("Unlock
Waystone", the server URL, a "WebDAV password" field): fill `proof` and submit
(`ctx.devices.unlockMain(rec)`), proven on the rehearsal.

## 5. Test data and reaching each state

Run layout (`<run>` = `${TMPDIR:-/tmp}/waystone-proof.XXXXXX`, deleted at cleanup):
`<run>/home` (the GUI device's HOME, config at `home/.config/waystone/config.json`, log
`waystone.log` next to it), `<run>/saves/` (seeded folders), `<run>/devices/<name>/home` (other
fake devices).

- **Saves**: `scripts/seed-jksv.sh <dir> [kib] [game…]` writes a JKSV tree
  `<dir>/<Game name>/main/{save.dat,meta.json}` (the `jksv` adapter groups by
  `<title dir>/<slot>/`; a name folder is a weak match, a 16-hex title id folder a strong one).
  Default games: Celeste, Hades, Hollow Knight, Stardew Valley, Super Mario Odyssey. Use invented or
  real game titles only, never anyone's real saves: the repo and its PR media are public.
- A scenario's own seed is `templates/<name>/seed.sh <run-dir>`, run by record.sh before the app.
- **First run (setup wizard)**: the default: the run's HOME has no config.
- **Already set up**: set up in the GUI on camera (library-sync does), or in `before(ctx)`:
  `ctx.devices.configure(ctx, 'main', { saves })` (`waystone init` through the CLI, then the
  source written into `config.json`). The app then opens on Unlock: `ctx.devices.unlockMain(rec)`.
- **Push needed / Pull needed / Conflict, all at once** (`kit/devices.mjs`, proven on the rehearsal:
  Celeste "Pull needed", Hades "Conflict" with "Conflicts 1" in the nav, Hollow Knight "Push
  needed"):
  `await ctx.devices.twoDevices(ctx, { games: ['Celeste', 'Hades', 'Hollow Knight'], theirs:
  ['Celeste', 'Hades'], mine: ['Hades', 'Hollow Knight'] })` in `before(ctx)`: main seeds, inits and
  syncs; device `deck` (its own HOME and device id) joins and pushes its copy of `theirs`; main then
  rewrites `mine`. Each write waits 1.5 s: a head's mtime is the save files' mtime in whole seconds,
  and two copies written in the same second tie (the GUI shows "In sync": cost two checks).
- A local change mid-take: `ctx.devices.seed(dir, kib, game)` rewrites the save (new hash), then a
  rescan (Ctrl+R in the library, or the source chip's menu; UNVERIFIED on camera: `rec.key` sends
  single keys, not chords).
- `scripts/device.sh <run> <device> <waystone args…>` runs the same CLI from a shell (`PROOF_APP`
  set; `PROOF_KEEP=1` keeps the run to poke at it).

## 6. UI notes (copy labels from `app/ui/src`, never from memory)

- Window 1280x800 (`app/tauri.conf.json`), maximized by openbox in the 1280x800 screen: its title
  bar ("Waystone") takes ~22 px at the top, the webview gets the rest.
- Screens: Setup (`features/setup/SetupWizard.tsx`: "Connect your server" → "Encryption" →
  "You're connected" or "Save your recovery key"), Unlock, then the main layout with a left nav
  (Library, Conflicts, History, Snapshots, Settings) and the sync strip at the bottom.
- Library (`features/library/`): header "Add source", **Sync all** split button (menu: Sync all,
  Push all, Pull all); source chips; the grid of `[data-tile]` buttons (name span, status span); the
  detail panel on the right (`aria-label="Selected game"`, primary action "Push this save" / "Pull
  this save" / "Resolve conflict").
- Statuses (`lib/status.ts`): In sync, Push needed, Pull needed, Conflict, Error, Not checked,
  Checking, On server only.
- Sync strip (`features/sync/SyncStrip.tsx`, `role=status` inside `main`): "Checking saves against
  the server", then "Syncing i of n: <game>" + Uploading/Downloading. Result: a sonner toast
  (bottom right) with the engine's headline `Done — 5 uploaded` (`sync/src/engine.rs`, em dash).
- Source form (`SourceFormDialog.tsx`): Name, Folder (typable input + Browse), Save layout (Radix
  select, default "JKSV (Switch)"), System (default Switch), submit "Add source" (the header has a
  button with the same text: target the dialog's `button[type=submit]`).
- Confirmations are the app's own Radix alert dialogs (`role=alertdialog`): click their buttons.
- Overlay placement: the badge sits bottom left, above the nav's Server line (toasts are bottom
  right, the header is full); captions bottom centre by default, `{ place: 'raised' }` (96 px up)
  when the bottom holds the result (sync strip, toast), `{ place: 'top' }` over the header.
- The real X cursor: WebDriver clicks never move it, and x11grab films it idle at the screen's
  centre. `rec.overlay()` parks it in the bottom-right corner with `xdotool`; the drawn blue pointer
  shows the clicks. CSS `cursor: none` does not hide it (tried).
- After setup, the library flashes a skeleton grid and an "All 0" chip for a moment before the
  empty state (targets still loading): wait for "Add a folder of saves to start syncing." before
  the next caption.

### Kit API (`kit/desktop-kit.mjs`, passed to scenarios as `rec` and `ctx.kit`)

A scenario is an ES module: `export default async function (rec, ctx)`, optional
`export async function before(ctx)` (runs before the app starts; `ctx.cli(device, args)` runs the
CLI as a fake device). `ctx`: `run`, `out`, `app`, `davUrl`, `saves`, `kit`, `devices`,
`calibrating`.
Targets are specs: a CSS string or `{css}`, `{button: '<text or aria-label>'}`,
`{label: '<label text>'}` (the control it names), `{text: '<visible text>'}`, `{tile: '<game>'}`.
- `rec.overlay()` once the first screen is up (pointer + badge), `caption(step, text, {place})`,
  `badge(text)`, `highlight(spec, 'before'|'after'|'neutral')` → count, `clearHighlights()`.
- `click(spec)` (moves the drawn pointer, then a real WebDriver click), `type(spec, text)` (key by
  key, on camera), `fill(spec, secret)`, `key('\uE007')`.
- `waitFor/find(spec, {timeout})`, `waitGone`, `exists`, `text(spec)`, `exec(js, ...args)`;
  `ctx.kit.tiles(rec)` → `[{name, status}]`; `ctx.kit.until(fn, what, {timeout})`.
- `scene(id, {minMs})` holds a scene (calibration: screenshot instead); `wait(fn)` wraps any wait
  on the app (sync, scan): the video keeps 1.5 s of it.
- Throw `new ctx.kit.FeatureMismatch(msg)` (exit 3) when the app shows the wrong thing; a
  `find`/`until` timeout throws `NO_RESULT` (exit 4).

## 7. Cleanup

`scripts/cleanup.sh <run-dir>` (record.sh's EXIT trap; idempotent, safe to call by hand after a
crash): stops every process whose environment carries `PROOF_RUN=<run-dir>` (the app,
tauri-driver, WebKitWebDriver, CLI devices), `docker rm -f` the run's dufs container (name in
`<run-dir>/dufs.name`), deletes the run dir, prints `LEFT: …` for anything that stayed. Nothing
else is created: no image is built (dufs is pulled once and kept), no port stays open. Check after a
run: `docker ps -a --filter name=waystone-proof` and `ls -d /tmp/waystone-proof.*` are empty.
`PROOF_KEEP=1` keeps the run for inspection: clean it with `scripts/cleanup.sh <run-dir>` after.

## 8. Publishing on GitHub

The repo is on GitHub (`bretheskevin/waystone`, public). The skill's `publish <pr> <section.md>
<video>` works there through `gh pr edit --attach` (gh 2.99+), or the machine's
`pr-media <pr> "<text>" <video>` posts it as a PR comment (it shrinks videos under GitHub's 10 MB).
The skill's section heading is the French `## Preuve`; keep it (the callers look for it) and write
its bullets in English. No real personal data in captures: test names, `proof` credentials and
`127.0.0.1` URLs only.

## Scripts

- `scripts/record.sh <worktree> <scenario.mjs> <out-dir> [badge]`: the whole take (section 1).
- `scripts/build.sh <worktree>`: frontend + debug binary, prints its path.
- `scripts/seed-jksv.sh <dir> [kib] [game…]`: fake JKSV tree.
- `scripts/device.sh <run> <device> <waystone args…>`: the CLI as a fake device (`main` = the GUI's).
- `scripts/cleanup.sh <run-dir>`: everything a run created.
- `kit/run.mjs` (in the virtual screen: tauri-driver, `before()`, the session, the scenario),
  `kit/desktop-kit.mjs` (the API above), `kit/devices.mjs` (starting states, `ctx.devices`),
  `kit/cut.mjs <raw> <timeline> <video-start> <out>`.

## Open defects

- **A server URL with a path never reaches "In sync"** (app bug, in `sync/src/orchestration.rs`
  `read_remote_heads`, same in the history listing; also on `main`): PROPFIND returns full hrefs
  (`/waystone/switch/<game>/main/heads/<device>.json`), the code GETs that href as a path relative
  to the server URL, so `http://host/waystone` + `/waystone/...` → 404, the own head is never read
  and every sync re-uploads ("Push needed" forever). Evidence: rehearsal 26/12/2026, with
  `…:port/waystone` the toast said `Done — 5 uploaded` and the rescan planned `Push` again
  (`own=-`); the CLI alone (`push` then `sync --dry-run`) does the same; with the root URL it is
  `in-sync`. Until fixed, record.sh uses the root URL. Once fixed, switch `PROOF_DAV_URL` back to
  `…/waystone` (more realistic: real servers always have a path) and delete this line.

## Files read on demand

- `usecases/INDEX.md`: the playbooks; read only the ones whose « applies when » matches.
