#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DISPLAY="${DISPLAY:-:5}"
export WGPU_BACKEND="${WGPU_BACKEND:-gl}"
export LIBGL_ALWAYS_SOFTWARE="${LIBGL_ALWAYS_SOFTWARE:-1}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
OUT="${1:-/workspace/character-platform-preview-p001}"
mkdir -p "$OUT"
exec cargo run -p character-desktop -- p001 --out "$OUT"
