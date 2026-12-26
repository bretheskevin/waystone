# Lichii (Switch emulator) save layout — `core/src/adapters/lichii.rs`

Source of truth: github.com/zortos293/Lichii (branch nx2). Never lichii.org (it spread a trojan).

- Paths are relative to Lichii's data dir; `SAVE_ROOT` = `nand/user/save`. `LichiiAdapter` sees paths relative to it.
- Two layouts coexist; Lichii prefers the "future" one when its dir exists, so `LichiiAdapter` reads only it when both exist and writes to it only when `existing` already had it (else legacy):
  - legacy: `0000000000000000/<legacy profile id>/<TID>/` (account) and `0000000000000000/000…0 (32 zeros)/<TID>/` (device)
  - future: `account/<raw uuid hex lowercase>/<TID & ~0xFF>/0/` and `device/<TID>/0/`
- `LichiiAdapter::save_dir_rel` returns `None` for anything but a 16-hex title id and a `main`/`device` slot, so no other string becomes a path.
- Legacy profile id = the two little-endian u64 halves of the uuid swapped (`LichiiProfile::legacy_dir`), not the raw hex.
- `.yuzu_save_size` at a save dir root is emulator metadata: never synced.
- Lichii keys saves by title id; the console keys group keys by NACP game name. The bridge is the per-device title index the Switch app publishes at `switch/_titles/<device_id>.json` (`core/src/title_index.rs`, sealed with purpose `titles`). Saves whose TID has no name are not synced (`unmapped_title_ids` for callers to log).
- Profile choice (user decision): always the first used slot of `profiles.dat`.
- Publisher: the Switch app's `list_titles` (`switch/source/saves.cpp`) collects every ns application record (before the "no local save" filter) and calls `publish_title_index` (`shell-common/title_index_publish.cpp`) once per launch; it skips the PUT when the TSV equals the last successful publish of the process, and a failure never blocks the title list.
- Desktop (`desktop/src/helpers.rs`, `sync_run.rs`): title map = cache `<config dir>/titles/switch.json` ∪ target `titles` (override wins; `lichii_titles` drops keys that are not 16-hex title ids, since they become save dir paths). `sync_run::collect_saves_online` (every run with a session, push included) refreshes the cache before `collect_saves` when a selected target is `lichii`; a failed PROPFIND or an empty server index keeps the old cache. `waystone_sync::title_index::fetch_title_index` returns Err on PROPFIND failure precisely so the cache is not wiped.
- Restore of a lichii save targets only its save dir (`restore_target_for` takes the save: needs `title_id`) with `RestoreTarget.replace`: a pull (`write_save_files`) and a snapshot restore (`restore_from_snapshot_in`) clear that dir first (except `.yuzu_save_size`), after the safety snapshot, because an overwrite-merge would leave stale files Lichii would read. The clear removes symlinks without following them, and `write_save_files` rejects any restored path that is absolute or has `..` before clearing (blob entry names come from the server).
- `collect_saves` reads the title cache once per run and hands it to `collect_saves_with`, which merges it once per target (`lichii_titles`) for both `load_lichii_saves` and the remote-only probe; tests call `collect_saves_with` / `load_lichii_saves` with their own map, so they never read the developer's real cache.
