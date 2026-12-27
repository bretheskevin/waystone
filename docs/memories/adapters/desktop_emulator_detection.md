# Desktop emulator detection: pure rules (`core/src/emulators.rs`, `core/src/retroarch.rs`)

User decision: emulator knowledge is pure in `core` (no I/O, no logging); probing the disk and logging live in `desktop`.

- Candidate paths are joined with `/` on every OS (`emulators::join_path`), and env values keep their own `\` (`C:\Users\u\AppData\Roaming/RetroArch/retroarch.cfg`). Windows accepts mixed separators, so desktop can use them as is.
- `executable_candidates` gives every candidate the picked exe's dir as `exe_dir`, except `Origin::InstallDir` (Windows RetroArch install dirs), which keep their own dir: RetroArch's `:` prefix and Windows default `saves`/`playlists` resolve against the dir of the `retroarch.cfg` actually used.
- Lichii's non-portable data dir is `Origin::Default` (it has no config file); `<exe dir>/user` is `Portable`.
- A Flatpak export or `/snap/bin/…` exe gets no portable candidates: the sandbox's candidates come first.
- melonDS: `<exe dir>/portable/` on every OS, and next to the exe only on Windows (official Windows builds are portable).
- `rom_folders` only counts files `rom_systems::rom_system_for_file` knows, so `.zip` playlist entries never yield a folder by themselves. `lpl_content_paths` cuts `#…` only after a `.zip`/`.7z` (RetroArch's archive entry syntax): `Best #1.gba` stays whole.
- `retroarch::desktop_default_dirs` takes the cfg path: Linux defaults (`saves`, `playlists`) sit next to the cfg (a Flatpak/Snap sandbox's own), except the legacy `~/.retroarch.cfg`, whose defaults stay under `$XDG_CONFIG_HOME/retroarch` (`platform_unix.c` `base_path` ignores where the cfg was found).
- File-name facts shared by recognition and candidates are consts in `emulators.rs` (`RETROARCH_CFG`, `MELONDS_CONFIGS`, `SIBLING_SUBDIRS`…); `detect::list_siblings` lists one level into `SIBLING_SUBDIRS`.
- `retroarch::parse_desktop_layout`: a `:`-prefixed value with no exe dir gives `Dir("")` (unresolvable), not the default. It shares `save_layout` (root + sort flags) and `cfg_set` (missing/empty/`default` = unset) with the console `parse_save_layout`, whose results are unchanged.
- One key=value parser for every emulator config: `emulators::ini_entries` + `last_value` (last occurrence wins, optional section filter) back RetroArch's `cfg_value`, mGBA's `config.ini` and melonDS's `melonDS.ini`.

## Probing side (`desktop/src/detect.rs`)

- Tests build their own `HostEnv` under a tempdir (`detect_installed_in`, `detect_from_executable_in`): never `host_env()`, which reads the real home. Windows-layout fixtures run on Linux because core joins with `/`.
- Lichii save count walks `<data>/nand/user/save` for 16-hex dir names, skipping `0000000000000000` (the legacy layout's user dir is itself 16 hex); `load_target_saves` would drop titles without a name in the title cache.
- Save counts read file names only, never contents: rom-keyed via `helpers::rom_pairings`, mGBA via `folder_save_count` (the adapter normalizes a `RawTree` with empty contents; an mGBA source without `savegamePath` sits on a ROM folder), Lichii via `helpers::rel_listing`.
- Auto-detection reads only the first existing candidate per emulator and origin (`Origin::InstallDir` excepted, each is its own install), as the emulators do: a legacy `melonDS.ini` beside `melonDS.toml`, or `~/.retroarch.cfg` beside the XDG cfg, is never proposed. Duplicate proposals and `already_added` share one rule (`detect::same_folders`: same adapter, then two rom-keyed sources with a save dir each by that dir alone, whatever their ROM folders, any other pair by its folder; compared with `helpers::same_path` so symlinks match); two proposals with no folder at all are never merged. `already_added` also matches a source on any of the proposal's offered `rom_folders` (the chip the user picked), so adding a detection silences its suggestion. RetroArch with `savefiles_in_content_dir` is proposed with `save_dir` = its ROM folder; that save dir moves with the picked chip, both in `already_added` and in `SourceForm`'s `pickRomFolder`.
- An executable whose candidates all fail to read falls back to the default-location proposal, carrying a `Could not read …` note per failure; auto-detection just skips such a candidate. That proposal is built from the first non-portable `executable_candidates` entry, so a Flatpak/Snap launcher gets its sandbox's default dirs.
