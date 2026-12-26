#!/usr/bin/env bash
# Builds the MR's desktop app from its worktree: the frontend (embedded at compile time by
# tauri::generate_context!), then the debug binary. Prints the binary's path last.
#   build.sh <worktree>
# `tauri/custom-protocol` makes the binary serve the embedded app/ui/dist: without it (a plain
# `cargo build`), Tauri builds in dev mode and loads devUrl http://localhost:1420, which shows
# "Could not connect to localhost" (seen on PR #7). The Tauri CLI turns it on by itself. Two jobs only: the VM has 10 GB for
# every session, and other sessions may build at the same time (cargo then waits on its lock).
set -euo pipefail
wt="$(cd "${1:?Usage: build.sh <worktree>}" && pwd)"
cd "$wt"
echo "[proof] build: frontend ($(git rev-parse --short HEAD))" >&2
pnpm --dir app/ui install --frozen-lockfile >&2
pnpm --dir app/ui build >&2
echo "[proof] build: cargo build -p waystone-app --features tauri/custom-protocol" >&2
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build -p waystone-app --features tauri/custom-protocol >&2
bin="$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/debug/waystone"
[ -x "$bin" ] || { echo "ERROR: no binary at $bin" >&2; exit 1; }
echo "$bin"
