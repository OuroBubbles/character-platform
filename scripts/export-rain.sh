#!/usr/bin/env bash
# One-way official Rain .blend -> data/generated/Rain.glb + report.
# Never overwrites accepted Vita/MPFB2 samples, sources, or derived files.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLENDER="${CHARACTER_BLENDER:-${BLENDER:-/workspace/tools/blender-4.5.17-linux-x64/blender}}"
if [ ! -x "$BLENDER" ]; then
  echo "Blender not found at $BLENDER" >&2
  echo "Set CHARACTER_BLENDER to the official 4.5.17 LTS binary." >&2
  exit 1
fi
SOURCE="${1:-$ROOT/tools/blender-cache/rain-v3/Rain v3.3/rain_v3.2.blend}"
OUT="${2:-$ROOT/data/generated/Rain.glb}"
REPORT="${3:-${OUT%.glb}.report.json}"
USERDATA="${BLENDER_USER_RESOURCES:-$ROOT/tools/blender-userdata}"
export BLENDER_USER_RESOURCES="$USERDATA"
if [ ! -f "$SOURCE" ]; then
  echo "official Rain source missing: $SOURCE" >&2
  echo "Download the CC-BY package from https://studio.blender.org/characters/rain/v3/" >&2
  echo "and extract rain_v3.2.blend under tools/blender-cache/rain-v3/Rain v3.3/" >&2
  exit 1
fi
# Guard obvious forbidden destinations.
base="$(basename "$OUT")"
case "$base" in
  MPFB2-Adult.glb|MPFB2-Adult.blend|MPFB2-Adult.fbx|Vita.vrm|MPFB2-Adult-body-shapes.glb|MPFB2-Adult-face-shapes.glb|MPFB2-Adult-from-fbx.glb|MPFB2-Adult-from-blend.glb|MPFB2-Adult-arm-wave.glb|MPFB2-Adult-arm-wave.blend)
    echo "refusing to overwrite accepted/derived file: $OUT" >&2
    exit 1
    ;;
esac
echo "blender: $BLENDER"
echo "source:  $SOURCE"
echo "out:     $OUT"
"$BLENDER" --background --python-exit-code 1 --python "$ROOT/blender/export_rain_glb.py" -- \
  --source "$SOURCE" \
  --out "$OUT" \
  --report "$REPORT"
