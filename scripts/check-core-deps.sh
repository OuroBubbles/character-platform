#!/usr/bin/env bash
# Fail if engine-agnostic crates gain a bevy or rapier dependency.
set -euo pipefail
cd "$(dirname "$0")/.."

crates=(character-core character-import-gltf character-controller character-recording character-asset-pipeline)
fail=0
for crate in "${crates[@]}"; do
  tree=$(cargo tree -p "$crate" --prefix none --edges normal)
  if echo "$tree" | grep -E -i '(^| )bevy( |$)|(^| )bevy_|rapier3d|bevy_rapier|rapier2d' >/tmp/dep-hits-$$; then
    echo "ERROR: $crate appears to depend on Bevy or Rapier:"
    cat /tmp/dep-hits-$$
    fail=1
  else
    echo "OK: $crate has no Bevy/Rapier dependency"
  fi
  rm -f /tmp/dep-hits-$$
done

# Adapters may depend on one engine, but core types stay behind the adapter.
echo "--- adapter trees (informational) ---"
cargo tree -p character-rapier-adapter --prefix indent -i rapier3d || true
cargo tree -p character-bevy-adapter --prefix indent -i bevy || true
exit $fail
