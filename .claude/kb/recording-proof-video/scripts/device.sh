#!/usr/bin/env bash
# Runs the Waystone CLI as one fake device of a run, never with the developer's own config.
#   device.sh <run-dir> <device> <waystone args...>
# <device> 'main' is the GUI's device (the run's HOME, same config.json and device id); any other
# name gets <run-dir>/devices/<name>/ as HOME, so its own config and a fresh device id.
# The binary is $PROOF_APP (record.sh exports it). The WebDAV password comes from
# WAYSTONE_WEBDAV_PASSWORD (dufs runs with -A: any value works).
# Example, a second device pushing its own copy of a save (conflict or "Pull needed" on main):
#   device.sh "$run" deck init --server "$PROOF_DAV_URL" --username proof
#   device.sh "$run" deck push --source "$run/devices/deck/saves/JKSV" --adapter jksv --system switch
set -euo pipefail
run="${1:?Usage: device.sh <run-dir> <device> <waystone args...>}"; device="${2:?device name required}"; shift 2
app="${PROOF_APP:?PROOF_APP (the waystone binary) is not set}"
if [ "$device" = main ]; then home="$run/home"; else home="$run/devices/$device/home"; fi
mkdir -p "$home/.config" "$home/.local/share" "$home/.cache"
echo "[proof] device $device: waystone $*" >&2
HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" XDG_CACHE_HOME="$home/.cache" \
  WAYSTONE_WEBDAV_PASSWORD="${WAYSTONE_WEBDAV_PASSWORD:-proof}" PROOF_RUN="$run" \
  "$app" "$@"
