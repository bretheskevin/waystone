#!/usr/bin/env bash
# Removes everything one run created; idempotent, so record.sh's trap and a manual call after a
# crash are both safe.
#   cleanup.sh <run-dir>
# Stops every process started with PROOF_RUN=<run-dir> in its environment (app, tauri-driver,
# WebKitWebDriver, CLI devices), removes the run's dufs container (name in <run-dir>/dufs.name),
# then deletes the run dir. Prints what is left, if anything.
set -uo pipefail
# Its own helpers must not carry the marker it looks for.
[ -z "${PROOF_RUN:-}" ] || exec env -u PROOF_RUN bash "$0" "$@"
run="${1:?Usage: cleanup.sh <run-dir>}"
[ -d "$run" ] || { echo "[proof] cleanup: $run already gone" >&2; exit 0; }
pids=()
for env in /proc/[0-9]*/environ; do
  pid="${env#/proc/}"; pid="${pid%/environ}"
  [ "$pid" = "$$" ] || [ ! -O "$env" ] && continue
  if { tr '\0' '\n' < "$env"; } 2>/dev/null | grep -qxF "PROOF_RUN=$run"; then pids+=("$pid"); fi
done
if [ ${#pids[@]} -gt 0 ]; then
  echo "[proof] cleanup: stopping ${#pids[@]} process(es): $(ps -o comm= -p "$(IFS=,; echo "${pids[*]}")" | sort | uniq -c | tr -s ' \n' ' ')" >&2
  kill "${pids[@]}" 2>/dev/null; sleep 1; kill -9 "${pids[@]}" 2>/dev/null
fi
if [ -f "$run/dufs.name" ]; then
  name="$(cat "$run/dufs.name")"
  docker rm -f "$name" >/dev/null 2>&1 && echo "[proof] cleanup: removed container $name" >&2
  docker ps -a --format '{{.Names}}' | grep -qxF "$name" && echo "LEFT: container $name"
fi
rm -rf "$run"
[ -e "$run" ] && echo "LEFT: $run"
echo "[proof] cleanup done" >&2
