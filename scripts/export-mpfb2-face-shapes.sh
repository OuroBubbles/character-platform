#!/usr/bin/env bash
# Generate data/generated/MPFB2-Adult-face-shapes.glb from official
# MPFB2 2.0.18 + CC0 MakeHuman system assets. Does not touch
# data/samples/ or data/generated/MPFB2-Adult-body-shapes.glb.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [ -n "${CHARACTER_BLENDER:-}" ] && [ -x "${CHARACTER_BLENDER}" ]; then
  BLENDER="$CHARACTER_BLENDER"
elif [ -n "${BLENDER:-}" ] && [ -x "${BLENDER}" ]; then
  :
else
  for c in \
    /workspace/tools/blender-4.5.17-linux-x64/blender \
    /workspace/tools/blender/blender
  do
    if [ -x "$c" ]; then
      BLENDER="$c"
      break
    fi
  done
fi
if [ -z "${BLENDER:-}" ] || [ ! -x "$BLENDER" ]; then
  echo "Blender not found (set CHARACTER_BLENDER or BLENDER)." >&2
  echo "Install official 4.5.17 LTS (see blender/README.md)." >&2
  exit 1
fi
ZIP="${MPFB_ZIP:-$ROOT/tools/blender-cache/mpfb2-latest.zip}"
ASSETS="${MH_ASSETS:-$ROOT/tools/blender-cache/makehuman_system_assets_cc0}"
OUT="${1:-$ROOT/data/generated/MPFB2-Adult-face-shapes.glb}"
USERDATA="${BLENDER_USER_RESOURCES:-$ROOT/tools/blender-userdata}"
case "$(basename "$OUT")" in
  MPFB2-Adult-body-shapes.glb|MPFB2-Adult.glb|MPFB2-Adult.blend|MPFB2-Adult.fbx|Vita.vrm|MPFB2-Adult-from-fbx.glb|MPFB2-Adult-from-blend.glb|MPFB2-Adult-arm-wave.glb|MPFB2-Adult-arm-wave.blend)
    echo "refusing to overwrite accepted/derived file: $OUT" >&2
    exit 1
    ;;
esac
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
echo "out: $OUT"
exec "$BLENDER" --background --python "$ROOT/blender/export_mpfb2_face_shapes.py" -- \
  --mpfb-zip "$ZIP" \
  --assets "$ASSETS" \
  --out "$OUT"
