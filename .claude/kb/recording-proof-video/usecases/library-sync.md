# Library sync (desktop GUI core flow)

Applies when: the PR changes the desktop GUI's first run, sources or sync (`app/ui/src/features/
{setup,library,sync,shell}/`, `app/src/commands.rs` setup/targets/scan/sync commands, `app/src/
progress.rs`), or the library behind them (`desktop/src/actions.rs`, `sync/`) in a way the library
grid shows. Also the starting point for any new desktop playbook.
Last proven: PR #7 · 131770d · 27/12/2026 · 61 s, take 1 after one calibration

## Fast path

1. Binary (from the worktree, or a copy when others edit it, PROJECT.md section 3): ~0 s when
   `target/debug/waystone` is current, several minutes otherwise.
2. Calibrate (about 40 s, no video):
   `PROOF_CALIBRATE=1 [PROOF_SKIP_BUILD=1 PROOF_APP=<bin>] bash scripts/record.sh <worktree>
   templates/library-sync/scenario.mjs <workdir>/calib "<badge>"`, read `calib/*.png` and
   `calib/steps.json`.
3. Take (about 75 s wall for a 58 s raw recording, edited to 55 s; run in background): the same
   without `PROOF_CALIBRATE`, out dir `<workdir>/take`. Read `sheet.png`, and a frame or two at full
   size (`ffmpeg -ss <s> -i proof.mp4 -frames:v 1 f.png`): the 4x4 sheet hides small overlays.
4. Nothing to clean by hand: record.sh's trap removed the container and the run dir; check
   `docker ps -a --filter name=waystone-proof` is empty.

## Scenario (templates/library-sync/scenario.mjs)

1. Setup step 1 "Connect your server": types `ctx.davUrl` (a `/waystone` sub-path), leaves the
   optional username and password empty (frames the hint); Continue.
2. Step 2 "Encryption": left off; **Set up**; asserts "Server set up without encryption."
   ("You're connected" screen); Continue.
3. Empty library ("Add a folder of saves to start syncing."); **Add source** (the header one, the
   first in DOM order); Name `Switch (JKSV)`, Folder typed (`<run>/saves/JKSV`); no layout to pick:
   waits for the hint "JKSV saves for Switch" under Folder (the folder is detected as JKSV, no
   System field) and highlights it; submits the dialog's `button[type=submit]`.
4. Before: waits until the five tiles are scanned, asserts names and "Push needed" on all; selects
   Hollow Knight, detail panel Server line "Not on the server yet".
5. **Sync all**: the strip (`main [role=status]`) "Syncing 1 of 5: Celeste · Uploading"; toast
   asserted `Done — 5 uploaded`.
6. After: all five "In sync"; Hollow Knight's detail panel "This PC and the server have the same
   save.", Server line "<time> from this PC" (the scenario fails on "Not on the server yet").

Seed (`templates/library-sync/seed.sh`): five JKSV games, 4 MiB each (`PROOF_SAVE_KIB`). With the
debug build each save takes ~0.46 s to plan and ~0.49 s to upload, so the strip stays ~5 s on
screen: smaller saves make it flash by.

## Traps

- Tiles: a `[data-tile]` button holds the TileArt (its own spans: the initials, the "Switch"
  label) then two direct `span`s, name and status. Read them with `:scope > span`
  (`ctx.kit.tiles`) and frame statuses with `[data-tile] > span:last-child`: without the `>`, take 1
  framed the "Switch" labels inside the art too.
- A binary built without `--features tauri/custom-protocol` loads the dev server URL and shows
  "Could not connect to localhost": build with `scripts/build.sh` (PROJECT.md section 3).
- The source dialog's submit and the header button are both "Add source".
- Calibration screenshots are taken 600 ms after the scene starts (caption fade, frames, pointer
  move); in a calibration the pointer doesn't wait for its move, so it can lag behind the click.
- The sonner toast slides in: wait ~700 ms after it appears before framing it.
- Captions over the sync strip or the toast: use `{ place: 'raised' }` (96 px from the bottom).

## Files

- `templates/library-sync/scenario.mjs`, `templates/library-sync/seed.sh`.
- Shared: `scripts/record.sh`, `scripts/seed-jksv.sh`, `kit/*` (PROJECT.md « Scripts »).

## Open defects

None known.
