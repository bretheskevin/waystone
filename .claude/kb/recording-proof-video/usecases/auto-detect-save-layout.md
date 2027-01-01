# Auto-detected save layout (desktop Add source: folder read, hint under Folder)

Applies when: the PR changes folder-layout detection or how the source form shows it (`core/src/folder_detect.rs`, `detect_folder_layout` in `desktop/src/detect.rs` and `app/src/commands.rs`, `app/ui/src/features/library/{SourceForm,FolderField,useFolderLayout}.tsx`, `app/ui/src/lib/layouts.ts`).
Last proven: PR #16 · e86e8b0 · 31/12/2026 · 55 s video

## Fast path
1. `scripts/build.sh <worktree>` (3 min cold); copy the binary out.
2. `PROOF_CALIBRATE=1 PROOF_SKIP_BUILD=1 PROOF_APP=<bin> bash scripts/record.sh <worktree> templates/auto-detect-save-layout/scenario.mjs <out> "<badge>"`, read calib/*.png, then the same without PROOF_CALIBRATE.

## Notes
- seed.sh makes four folders under the run's saves dir: a JKSV tree (3 games), loose mGBA `.sav` files, a `.gba` ROM with its `.sav` beside it, and an empty folder. before() runs `init` with no targets; the scenario signs in.
- Folders are typed into Folder, not browsed: the hint appears 300 ms after typing stops, and the submit stays disabled until the folder is read (wait for the hint before clicking it).
- Each scenario step fails with FeatureMismatch when a hint, the System or Emulator field, or the disabled submit is not as expected.
