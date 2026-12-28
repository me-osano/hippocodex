#!/usr/bin/env bash
# Dev launcher: build (incremental) + run the GPUI reader.
# Usage:
#   scripts/dev.sh [pdf-path]          # debug build, default spike fixture
#   scripts/dev.sh --release [pdf]     # release build (fast rendering)
# Examples:
#   scripts/dev.sh
#   scripts/dev.sh tests/fixtures/pdf/spike/07-many-pages.pdf
#   SPIKE_PDF_PASSWORD=spike scripts/dev.sh tests/fixtures/pdf/spike/04-encrypted.pdf
set -euo pipefail
cd "$(dirname "$0")/.."

profile_args=()
profile_dir="debug"
if [[ "${1:-}" == "--release" ]]; then
  profile_args=(--release)
  profile_dir="release"
  shift
fi

pdf="${1:-tests/fixtures/pdf/spike/01-text-outline.pdf}"
cargo build -p hippo-ui "${profile_args[@]}"
exec "target/$profile_dir/hippo-ui" "$pdf"
