#!/usr/bin/env bash
# One-way official Rocketbox adult FBX -> data/generated/Rocketbox-Male_Adult_04.glb + report.
# Never overwrites accepted Vita/MPFB2/Rain samples, sources, or derived files.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLENDER="${CHARACTER_BLENDER:-${BLENDER:-/workspace/tools/blender-4.5.17-linux-x64/blender}}"
if [ ! -x "$BLENDER" ]; then
  echo "Blender not found at $BLENDER" >&2
  echo "Set CHARACTER_BLENDER to the official 4.5.17 LTS binary." >&2
  exit 1
fi
SOURCE="${1:-$ROOT/tools/blender-cache/rocketbox/Male_Adult_04/Export/Male_Adult_04_facial.fbx}"
OUT="${2:-$ROOT/data/generated/Rocketbox-Male_Adult_04.glb}"
REPORT="${3:-${OUT%.glb}.report.json}"
TEXTURES="${4:-$ROOT/tools/blender-cache/rocketbox/Male_Adult_04/Textures}"
USERDATA="${BLENDER_USER_RESOURCES:-$ROOT/tools/blender-userdata}"
export BLENDER_USER_RESOURCES="$USERDATA"
if [ ! -f "$SOURCE" ]; then
  echo "official Rocketbox source missing: $SOURCE" >&2
  echo "Download only Assets/Avatars/Adults/Male_Adult_04 from" >&2
  echo "https://github.com/microsoft/Microsoft-Rocketbox into tools/blender-cache/rocketbox/" >&2
  exit 1
fi
base="$(basename "$OUT")"
case "$base" in
  MPFB2-Adult.glb|MPFB2-Adult.blend|MPFB2-Adult.fbx|Vita.vrm|MPFB2-Adult-body-shapes.glb|MPFB2-Adult-face-shapes.glb|MPFB2-Adult-from-fbx.glb|MPFB2-Adult-from-blend.glb|MPFB2-Adult-arm-wave.glb|MPFB2-Adult-arm-wave.blend|Rain.glb|LICENSE-Rain.txt|Rain.report.json)
    echo "refusing to overwrite accepted/derived file: $OUT" >&2
    exit 1
    ;;
esac
echo "blender: $BLENDER"
echo "source:  $SOURCE"
echo "out:     $OUT"
"$BLENDER" --background --python-exit-code 1 --python "$ROOT/blender/export_rocketbox_glb.py" -- \
  --source "$SOURCE" \
  --out "$OUT" \
  --report "$REPORT" \
  --textures "$TEXTURES"
