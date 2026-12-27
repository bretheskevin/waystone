#!/usr/bin/env bash
# detect-emulators seed: a fake Linux PC with RetroArch, mGBA and a portable melonDS; no sources yet.
#   seed.sh <run-dir>
set -euo pipefail
run="${1:?Usage: seed.sh <run-dir>}"
H="$run/home"
gba() { # <file> <title> <code>: minimal 0xC0-byte GBA header
  python3 - "$1" "$2" "$3" <<'PY'
import sys
p,title,code=sys.argv[1:4]
h=bytearray(0xC0)
h[0xA0:0xA0+len(title)]=title.encode()
h[0xAC:0xB0]=code.encode()
h[0xB0:0xB2]=b"01"
h[0xB2]=0x96
h[0xBD]=(-(sum(h[0xA0:0xBD])+0x19))&0xFF
open(p,"wb").write(h+bytes(0x400))
PY
}
mkdir -p "$H/.config/retroarch/playlists" "$H/.config/retroarch/saves/mGBA" "$H/Games/GBA" "$H/Games/DS" \
  "$H/.config/mgba" "$H/mgba-saves" "$H/Emu/melonDS/portable"
cat > "$H/.config/retroarch/retroarch.cfg" <<CFG
savefile_directory = "~/.config/retroarch/saves"
playlist_directory = "~/.config/retroarch/playlists"
CFG
cat > "$H/.config/retroarch/playlists/Game Boy Advance.lpl" <<LPL
{"version":"1.5","items":[{"path":"$H/Games/GBA/Golden Sun.gba","label":"Golden Sun"}]}
LPL
gba "$H/Games/GBA/Golden Sun.gba" "GOLDEN_SUN" AGSE
head -c 32768 /dev/urandom > "$H/.config/retroarch/saves/mGBA/Golden Sun.srm"
printf '[ports.qt]\nsavegamePath=%s/mgba-saves\n' "$H" > "$H/.config/mgba/config.ini"
head -c 32768 /dev/urandom > "$H/mgba-saves/Pokemon Emerald.sav"
: > "$H/Emu/melonDS/melonDS"; chmod +x "$H/Emu/melonDS/melonDS"
printf 'LastROMFolder = "%s/Games/DS"\n' "$H" > "$H/Emu/melonDS/portable/melonDS.toml"
head -c 4096 /dev/urandom > "$H/Games/DS/Mario Kart DS.nds"
head -c 8192 /dev/urandom > "$H/Games/DS/Mario Kart DS.sav"
echo "my shopping list" > "$H/notes.txt"
