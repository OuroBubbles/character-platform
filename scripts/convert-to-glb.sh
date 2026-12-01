#!/usr/bin/env bash
# One-way headless conversion: .blend or .fbx -> standardized GLB + report.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BLENDER="${CHARACTER_BLENDER:-${BLENDER:-/workspace/tools/blender-4.5.17-linux-x64/blender}}"
if [ ! -x "$BLENDER" ]; then
  echo "Blender not found at $BLENDER" >&2
  echo "Set CHARACTER_BLENDER to the official 4.5.17 LTS binary." >&2
  exit 1
fi
if [ $# -lt 2 ]; then
  echo "usage: $0 SOURCE.(blend|fbx) OUT.glb [REPORT.json]" >&2
  exit 1
fi
SOURCE="$(readlink -f "$1")"
OUT="$(mkdir -p "$(dirname "$2")" && readlink -f "$(dirname "$2")")/$(basename "$2")"
REPORT="${3:-${OUT%.glb}.report.json}"
USERDATA="${BLENDER_USER_RESOURCES:-$ROOT/tools/blender-userdata}"
export BLENDER_USER_RESOURCES="$USERDATA"
echo "blender: $BLENDER"
"$BLENDER" --background --python "$ROOT/blender/convert_to_glb.py" -- \
  --source "$SOURCE" \
  --out "$OUT" \
  --report "$REPORT"
