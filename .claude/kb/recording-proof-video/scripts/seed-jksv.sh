#!/usr/bin/env bash
# Writes a fake JKSV tree (Switch saves dumped by JKSV): <dir>/<Game name>/<slot>/<files>.
# The jksv adapter groups by the first two levels (core/src/adapters/folder_layout.rs): a name
# folder gives a weak match, a 16-hex title id folder a strong one. Contents are random bytes.
#   seed-jksv.sh <dir> [kib per save, default 2048] [game...]
# Without games: five, slot "main" each. Size sets how long the sync strip stays on screen: with
# the debug build a 4096 KiB save takes ~0.46 s to plan and ~0.49 s to upload to the local dufs.
set -euo pipefail
dir="${1:?Usage: seed-jksv.sh <dir> [kib] [game...]}"; kib="${2:-2048}"; shift 2 2>/dev/null || shift $#
games=("$@")
[ ${#games[@]} -gt 0 ] || games=("Celeste" "Hades" "Hollow Knight" "Stardew Valley" "Super Mario Odyssey")
for g in "${games[@]}"; do
  mkdir -p "$dir/$g/main"
  head -c "$((kib * 1024))" /dev/urandom > "$dir/$g/main/save.dat"
  printf '{"game":"%s","slot":"main"}\n' "$g" > "$dir/$g/main/meta.json"
done
echo "[proof] seeded ${#games[@]} JKSV game(s) in $dir (${kib} KiB each)" >&2
