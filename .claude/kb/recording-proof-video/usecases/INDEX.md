# Use cases

One line per playbook; each run adds its use case and updates « last proven ».

- [library-sync](library-sync.md) — desktop GUI first run, add a source, Sync all, statuses to In sync (setup, library, sync strip, `desktop/` actions, `sync/`) · last proven: PR #7, 131770d, 27/12/2026
- [detect-emulators](detect-emulators.md) — desktop Add source: detected emulators banner and list, emulator app picker (`app/ui/src/features/library` detection components, `desktop/` detection) · last proven: PR #8, 072b3df, 27/12/2026
- [auto-detect-save-layout](auto-detect-save-layout.md) — desktop Add source: the folder is read and the detected layout shown under Folder, System/Emulator only when needed, empty folder refused (`core/src/folder_detect.rs`, `detect_folder_layout`, `SourceForm`) · last proven: PR #16, e86e8b0, 31/12/2026
