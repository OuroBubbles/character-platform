#!/usr/bin/env bash
# Create retained CC0 .blend and .fbx sources of the official adult phenotype.
# Does not touch data/samples/MPFB2-Adult.glb or Vita.vrm.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLENDER="${CHARACTER_BLENDER:-${BLENDER:-/workspace/tools/blender-4.5.17-linux-x64/blender}}"
if [ ! -x "$BLENDER" ]; then
  echo "Blender not found at $BLENDER" >&2
  echo "Set CHARACTER_BLENDER to the official 4.5.17 LTS binary." >&2
  exit 1
fi
ZIP="${MPFB_ZIP:-$ROOT/tools/blender-cache/mpfb2-latest.zip}"
ASSETS="${MH_ASSETS:-$ROOT/tools/blender-cache/makehuman_system_assets_cc0}"
BLEND_OUT="${1:-$ROOT/data/sources/MPFB2-Adult.blend}"
FBX_OUT="${2:-$ROOT/data/sources/MPFB2-Adult.fbx}"
USERDATA="${BLENDER_USER_RESOURCES:-$ROOT/tools/blender-userdata}"
if [ ! -f "$ZIP" ]; then
  echo "Missing $ZIP" >&2
  exit 1
fi
if [ ! -d "$ASSETS/skins" ]; then
  echo "Missing extracted assets at $ASSETS" >&2
  exit 1
fi
mkdir -p "$(dirname "$BLEND_OUT")" "$USERDATA"
export BLENDER_USER_RESOURCES="$USERDATA"
echo "blender: $BLENDER"
"$BLENDER" --version | head -1
exec "$BLENDER" --background --python "$ROOT/blender/export_mpfb2_adult_sources.py" -- \
  --mpfb-zip "$ZIP" \
  --assets "$ASSETS" \
  --blend-out "$BLEND_OUT" \
  --fbx-out "$FBX_OUT"
