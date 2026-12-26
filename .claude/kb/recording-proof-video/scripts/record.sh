#!/usr/bin/env bash
# Records one scenario of the Waystone desktop app, end to end, on this headless VM:
# build check, throwaway WebDAV server (dufs), isolated HOME, seed, the real app in a virtual screen
# driven through tauri-driver, edit (boot and waits cut), contact sheet, cleanup (always, on EXIT).
#   record.sh <worktree> <scenario.mjs> <out-dir> [badge text]
# Out: <out-dir>/proof.mp4, sheet.png, timeline.json, waystone.log, tauri-driver.log, run.log
#      (failure: failure.png, raw.mp4 and sheet-raw.png when a video was being recorded).
# Env: PROOF_CALIBRATE=1  no video; one screenshot per scene in <out-dir>/calib/ + calib/steps.json
#      PROOF_APP=<binary> with PROOF_SKIP_BUILD=1  reuse a binary already built from <worktree>
#      PROOF_KEEP=1  keep the run dir (HOME, saves) and the dufs container for inspection;
#                    remove them afterwards with scripts/cleanup.sh <run-dir>
#      PROOF_SIZE=1280x800  virtual screen size (the app's window is 1280x800, openbox maximizes it)
# Exit codes: the scenario's (0 ok, 3 FEATURE_MISMATCH, 4 NO_RESULT, 1 other), 2 setup failure.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PROOF_FOLDER="$here"
wt="$(cd "${1:?Usage: record.sh <worktree> <scenario.mjs> <out-dir> [badge]}" && pwd)"
scenario="$(cd "$(dirname "${2:?scenario.mjs required}")" && pwd)/$(basename "$2")"
mkdir -p "${3:?out-dir required}"; out="$(cd "$3" && pwd)"
badge="${4:-$(git -C "$wt" rev-parse --short HEAD) · local}"
skill_dir="${PROOF_SKILL_DIR:-$(ls -d "$HOME"/.claude/plugins/cache/kb-plugins/kb/*/skills/recording-proof-video 2>/dev/null | sort -V | tail -1)}"
[ -f "$scenario" ] || { echo "ERROR: no scenario at $scenario" >&2; exit 2; }
for tool in vscreen tauri-driver WebKitWebDriver docker ffmpeg node jq; do
  command -v "$tool" >/dev/null || { echo "ERROR: $tool not found" >&2; exit 2; }
done

run="$(mktemp -d "${TMPDIR:-/tmp}/waystone-proof.XXXXXX")"
# PROOF_RUN is never exported here: cleanup.sh stops every process that carries it, record.sh included.
finish() {
  local rc=$?
  for f in home/.config/waystone/waystone.log tauri-driver.log; do [ -f "$run/$f" ] && cp "$run/$f" "$out/" ; done
  if [ -n "${PROOF_KEEP:-}" ]; then echo "[proof] kept $run (container $(cat "$run/dufs.name" 2>/dev/null)): scripts/cleanup.sh $run" >&2
  else bash "$here/scripts/cleanup.sh" "$run"; fi
  exit "$rc"
}
trap finish EXIT
exec > >(tee -a "$out/run.log") 2>&1
echo "[proof] run $run, scenario $scenario, out $out"

# 1. The MR's binary
if [ -n "${PROOF_SKIP_BUILD:-}" ]; then
  app="${PROOF_APP:?PROOF_SKIP_BUILD needs PROOF_APP}"
else
  app="$(bash "$here/scripts/build.sh" "$wt" | tail -1)" || { echo "ERROR: build failed" >&2; exit 2; }
fi
[ -x "$app" ] || { echo "ERROR: $app is not executable" >&2; exit 2; }
export PROOF_APP="$app"
echo "[proof] app $app"

# 2. Throwaway WebDAV server: in-memory /data (dufs exits when /data is missing), random localhost port
name="waystone-proof-$(basename "$run" | cut -d. -f2 | tr '[:upper:]' '[:lower:]')"
echo "$name" > "$run/dufs.name"
docker run -d --rm --name "$name" --tmpfs /data -p 127.0.0.1::5000 sigoden/dufs /data -A >/dev/null
port="$(docker port "$name" 5000/tcp | head -1 | sed 's/.*://')"
for _ in $(seq 50); do curl -fsS -o /dev/null "http://127.0.0.1:$port/" && break; sleep 0.2; done
curl -fsS -o /dev/null "http://127.0.0.1:$port/" || { echo "ERROR: dufs did not answer on $port" >&2; exit 2; }
# A URL with a path, as real servers have: it exercises the PROPFIND href handling.
curl -fsS -o /dev/null -X MKCOL "http://127.0.0.1:$port/waystone/" || { echo "ERROR: MKCOL /waystone failed" >&2; exit 2; }
export PROOF_DAV_URL="http://127.0.0.1:$port/waystone"
echo "[proof] dufs $name on $PROOF_DAV_URL"

# 3. Isolated HOME (config.json, the log, snapshots): the developer's own config is never touched
mkdir -p "$run/home/.config" "$run/home/.local/share" "$run/home/.cache" "$run/saves" "$run/devices"

# 4. Seed: the scenario's own seed.sh, next to it
if [ -f "$(dirname "$scenario")/seed.sh" ]; then
  PROOF_RUN="$run" bash "$(dirname "$scenario")/seed.sh" "$run"
fi

# 5. Ports for tauri-driver and WebKitWebDriver (parallel runs never share one)
read -r driver_port native_port < <(node -e '
  const net = require("net"); const free = () => new Promise(r => { const s = net.createServer().listen(0, "127.0.0.1", () => { const p = s.address().port; s.close(() => r(p)); }); });
  Promise.all([free(), free()]).then(p => console.log(p.join(" ")));')

# 6. The take (or the calibration): the app in a virtual screen, recorded by vscreen
video=""
[ "${PROOF_CALIBRATE:-}" = 1 ] || video="$out/raw.mp4"
rm -f "$out/raw.mp4" "$out/proof.mp4" "$out/failure.png"
set +e
env PROOF_RUN="$run" HOME="$run/home" XDG_CONFIG_HOME="$run/home/.config" XDG_DATA_HOME="$run/home/.local/share" XDG_CACHE_HOME="$run/home/.cache" \
  PROOF_OUT="$out" PROOF_BADGE="$badge" PROOF_DRIVER_PORT="$driver_port" PROOF_NATIVE_PORT="$native_port" \
  vscreen -s "${PROOF_SIZE:-1280x800}" ${video:+-r "$video"} \
  bash -c 'date +%s%3N > "$PROOF_RUN/video-start"; exec node "$0" "$1"' "$here/kit/run.mjs" "$scenario" 2>&1 \
  | grep -v -E 'dbus-daemon|xdg-desktop-portal|Openbox-Message|fusermount3|fuse init|pw.conf|SpiRegistry|^$'
rc=${PIPESTATUS[0]}
set -e
echo "[proof] scenario exit $rc"

# 7. Edit and contact sheet
if [ -n "$video" ] && [ -f "$video" ]; then
  if [ "$rc" = 0 ]; then
    node "$here/kit/cut.mjs" "$video" "$out/timeline.json" "$run/video-start" "$out/proof.mp4"
    bash "$skill_dir/recording-proof-video.sh" contact-sheet "$out/proof.mp4" "$out/sheet.png"
    rm -f "$video"
  else
    bash "$skill_dir/recording-proof-video.sh" contact-sheet "$video" "$out/sheet-raw.png" || true
  fi
fi
exit "$rc"
