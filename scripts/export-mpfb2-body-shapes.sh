#!/usr/bin/env bash
# Regenerate data/generated/MPFB2-Adult-body-shapes.glb from official
# MPFB2 + CC0 MakeHuman system assets. Does not touch data/samples/.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLENDER="${BLENDER:-/workspace/tools/blender/blender}"
if [ ! -x "$BLENDER" ]; then
  echo "Blender not found at $BLENDER" >&2
  echo "Install official 4.5.17 LTS (see blender/README.md)." >&2
  exit 1
fi
ZIP="${MPFB_ZIP:-$ROOT/tools/blender-cache/mpfb2-latest.zip}"
ASSETS="${MH_ASSETS:-$ROOT/tools/blender-cache/makehuman_system_assets_cc0}"
OUT="${1:-$ROOT/data/generated/MPFB2-Adult-body-shapes.glb}"
USERDATA="${BLENDER_USER_RESOURCES:-$ROOT/tools/blender-userdata}"
if [ ! -f "$ZIP" ]; then
  echo "Missing $ZIP" >&2
  echo "Download: https://files.makehumancommunity.org/plugins/mpfb2-latest.zip" >&2
  exit 1
fi
if [ ! -d "$ASSETS/skins" ]; then
  echo "Missing extracted assets at $ASSETS" >&2
  echo "Download and unzip: https://files.makehumancommunity.org/asset_packs/makehuman_system_assets/makehuman_system_assets_cc0.zip" >&2
  exit 1
fi
mkdir -p "$(dirname "$OUT")" "$USERDATA"
export BLENDER_USER_RESOURCES="$USERDATA"
echo "blender: $BLENDER"
"$BLENDER" --version | head -1
exec "$BLENDER" --background --python "$ROOT/blender/export_mpfb2_body_shapes.py" -- \
  --mpfb-zip "$ZIP" \
  --assets "$ASSETS" \
  --out "$OUT"
