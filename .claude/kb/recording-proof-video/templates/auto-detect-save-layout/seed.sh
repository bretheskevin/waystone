#!/usr/bin/env bash
set -euo pipefail
run="${1:?}"
bash "$PROOF_FOLDER/scripts/seed-jksv.sh" "$run/saves/jksv-saves" 64 Celeste Hades "Hollow Knight"
mkdir -p "$run/saves/mgba-saves" "$run/saves/gba-roms" "$run/saves/empty-folder"
for g in "Demo Quest" "Sample Adventure"; do head -c 32768 /dev/urandom > "$run/saves/mgba-saves/$g.sav"; done
head -c 1048576 /dev/zero > "$run/saves/gba-roms/Demo Quest.gba"
head -c 32768 /dev/urandom > "$run/saves/gba-roms/Demo Quest.sav"
