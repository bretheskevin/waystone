# Lichii (Switch emulator) save layout — `core/src/adapters/lichii.rs`

Source of truth: github.com/zortos293/Lichii (branch nx2). Never lichii.org (it spread a trojan).

- Paths are relative to Lichii's data dir; `SAVE_ROOT` = `nand/user/save`. `LichiiAdapter` sees paths relative to it.
- Two layouts coexist; Lichii prefers the "future" one when its dir exists, so `LichiiAdapter` reads only it when both exist and writes to it only when `existing` already had it (else legacy):
  - legacy: `0000000000000000/<legacy profile id>/<TID>/` (account) and `0000000000000000/000…0 (32 zeros)/<TID>/` (device)
  - future: `account/<raw uuid hex lowercase>/<TID & ~0xFF>/0/` and `device/<TID>/0/`
- Legacy profile id = the two little-endian u64 halves of the uuid swapped (`LichiiProfile::legacy_dir`), not the raw hex.
- `.yuzu_save_size` at a save dir root is emulator metadata: never synced.
- Lichii keys saves by title id; the console keys group keys by NACP game name. The bridge is the per-device title index the Switch app publishes at `switch/_titles/<device_id>.json` (`core/src/title_index.rs`, sealed with purpose `titles`). Saves whose TID has no name are not synced (`unmapped_title_ids` for callers to log).
- Profile choice (user decision): always the first used slot of `profiles.dat`.
- Publisher: the Switch app's `list_titles` (`switch/source/saves.cpp`) collects every ns application record (before the "no local save" filter) and calls `publish_title_index` (`shell-common/title_index_publish.cpp`) once per launch; it skips the PUT when the TSV equals the last successful publish of the process, and a failure never blocks the title list.
- Desktop (`desktop/src/helpers.rs`, `sync_run.rs`): title map = cache `<config dir>/titles/switch.json` ∪ target `titles` (override wins). `sync_run::refresh_titles_for` refreshes the cache before `collect_saves` on every run with a session (push included); a failed PROPFIND or an empty server index keeps the old cache. `waystone_sync::title_index::fetch_title_index` returns Err on PROPFIND failure precisely so the cache is not wiped.
- Restore of a lichii save targets only its save dir (`restore_target_for` takes the save: needs `title_id`); `write_save_files` clears that dir first (except `.yuzu_save_size`) because an overwrite-merge would leave stale files Lichii would read.
- Tests that go through `load_target_saves`/`collect_saves` read (never write) the real title cache; inject names through the target's `titles` instead.
