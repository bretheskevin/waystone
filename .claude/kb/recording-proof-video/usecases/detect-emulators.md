# Detect emulators (desktop Add source: found list, banner, emulator app picker)

Applies when: the PR changes emulator detection or the Add source dialog (`app/ui/src/features/library/{DetectedBanner,DetectedList,DetectedNote,EmulatorAppPicker,AddSource,SourceForm}.tsx`, detect commands in `app/src/commands.rs`, `desktop/` detection).
Last proven: PR #8 · 072b3df · 27/12/2026 · take 1 after 2 calibrations (77 s video)

## Fast path
1. `scripts/build.sh <worktree>` (3 min cold); copy the binary out.
2. `PROOF_CALIBRATE=1 PROOF_SKIP_BUILD=1 PROOF_APP=<bin> bash scripts/record.sh <worktree> templates/detect-emulators/scenario.mjs <out> "<badge>"`, read calib/*.png, then the same without PROOF_CALIBRATE.

## Notes
- seed.sh fakes a Linux PC under the run's HOME (RetroArch cfg + playlist + srm, mGBA config.ini, portable melonDS, notes.txt); before() runs `init` with no targets, the scenario signs in.
- The native GTK file chooser is drivable under vscreen: click "Choose emulator app…", wait 2.5 s, `xdotool key ctrl+l`, `xdotool type <path>`, Return.
- The Add source dialog is taller than the window: scrollIntoView the target (`reveal`) before clicking submit or filming lower fields ("element not interactable" otherwise).
- After a rejected app the previous found-note stays in the form (app behaviour).
