#!/usr/bin/env bash
# library-sync seed: a fresh PC (no config yet) with a JKSV folder of five Switch saves.
#   seed.sh <run-dir>   (record.sh calls it before the app starts)
set -euo pipefail
run="${1:?Usage: seed.sh <run-dir>}"
# PROOF_FOLDER (set by record.sh) finds the shared scripts when this template is copied to a workdir.
bash "${PROOF_FOLDER:-$(dirname "${BASH_SOURCE[0]}")/../..}/scripts/seed-jksv.sh" "$run/saves/JKSV" "${PROOF_SAVE_KIB:-4096}"
