#!/usr/bin/env bash
# Builds the MR's desktop app from its worktree: the frontend (embedded at compile time by
# tauri::generate_context!), then the debug binary. Prints the binary's path last.
#   build.sh <worktree>
# A plain `cargo build` (no tauri-cli) gives a binary that serves the embedded app/ui/dist: no
# vite dev server is needed (proven on the first rehearsal). Two jobs only: the VM has 10 GB for
# every session, and other sessions may build at the same time (cargo then waits on its lock).
set -euo pipefail
wt="$(cd "${1:?Usage: build.sh <worktree>}" && pwd)"
cd "$wt"
echo "[proof] build: frontend ($(git rev-parse --short HEAD))" >&2
pnpm --dir app/ui install --frozen-lockfile >&2
pnpm --dir app/ui build >&2
echo "[proof] build: cargo build -p waystone-app" >&2
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build -p waystone-app >&2
bin="$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/debug/waystone"
[ -x "$bin" ] || { echo "ERROR: no binary at $bin" >&2; exit 1; }
echo "$bin"
