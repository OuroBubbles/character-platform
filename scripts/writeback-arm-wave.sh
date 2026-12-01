#!/usr/bin/env bash
# One-way writeback: accepted arm_wave -> new derived MPFB2 .blend + GLB + report.
# Never overwrites data/sources/MPFB2-Adult.blend or accepted samples.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLENDER="${CHARACTER_BLENDER:-${BLENDER:-/workspace/tools/blender-4.5.17-linux-x64/blender}}"
if [ ! -x "$BLENDER" ]; then
  echo "Blender not found at $BLENDER" >&2
  echo "Set CHARACTER_BLENDER to the official 4.5.17 LTS binary." >&2
  exit 1
fi

ASSET="${WRITEBACK_ASSET:-$ROOT/data/samples/MPFB2-Adult.glb}"
SOURCE="${WRITEBACK_SOURCE:-$ROOT/data/sources/MPFB2-Adult.blend}"
OUT_BLEND="${WRITEBACK_BLEND:-$ROOT/data/generated/MPFB2-Adult-arm-wave.blend}"
OUT_GLB="${WRITEBACK_GLB:-$ROOT/data/generated/MPFB2-Adult-arm-wave.glb}"
REPORT="${WRITEBACK_REPORT:-$ROOT/data/generated/MPFB2-Adult-arm-wave.report.json}"
CLIP_JSON="${WRITEBACK_CLIP_JSON:-$ROOT/data/generated/MPFB2-Adult-arm-wave.clip.json}"
STILLS_OUT="${1:-}"

if [ ! -f "$ASSET" ]; then
  echo "source asset missing: $ASSET" >&2
  exit 1
fi
if [ ! -f "$SOURCE" ]; then
  echo "retained source .blend missing: $SOURCE" >&2
  exit 1
fi

# Refuse to target retained sources / accepted samples.
for dest in "$OUT_BLEND" "$OUT_GLB" "$REPORT" "$CLIP_JSON"; do
  case "$(readlink -f "$dest" 2>/dev/null || echo "$dest")" in
    "$(readlink -f "$SOURCE")"|"$(readlink -f "$ASSET")"|"$ROOT/data/sources/MPFB2-Adult.blend"|"$ROOT/data/sources/MPFB2-Adult.fbx"|"$ROOT/data/samples/MPFB2-Adult.glb"|"$ROOT/data/samples/Vita.vrm")
      echo "refusing to overwrite a retained source or accepted sample: $dest" >&2
      exit 1
      ;;
  esac
done

mkdir -p "$(dirname "$CLIP_JSON")" "$(dirname "$OUT_BLEND")" "$(dirname "$OUT_GLB")" "$(dirname "$REPORT")"

echo "writeback-clip: $ASSET -> $CLIP_JSON"
if ! (cd "$ROOT" && cargo run --offline --release -p character-asset-pipeline --bin writeback-clip -- \
      --asset "$ASSET" --out "$CLIP_JSON"); then
  echo "offline build failed, retrying with network if needed..." >&2
  (cd "$ROOT" && cargo run --release -p character-asset-pipeline --bin writeback-clip -- \
      --asset "$ASSET" --out "$CLIP_JSON")
fi

USERDATA="${BLENDER_USER_RESOURCES:-$ROOT/tools/blender-userdata}"
export BLENDER_USER_RESOURCES="$USERDATA"
echo "blender: $BLENDER"
STILLS_ARGS=()
if [ -n "$STILLS_OUT" ]; then
  mkdir -p "$STILLS_OUT"
  STILLS_ARGS=(--stills-out "$STILLS_OUT")
fi

"$BLENDER" --background --python "$ROOT/blender/writeback_arm_wave.py" -- \
  --source "$SOURCE" \
  --clip "$CLIP_JSON" \
  --out-blend "$OUT_BLEND" \
  --out-glb "$OUT_GLB" \
  --report "$REPORT" \
  "${STILLS_ARGS[@]}"

echo "writeback done:"
echo "  clip   $CLIP_JSON"
echo "  blend  $OUT_BLEND"
echo "  glb    $OUT_GLB"
echo "  report $REPORT"
