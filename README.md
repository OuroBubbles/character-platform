# character-platform

Desktop character-asset manager and high-realism physics interaction platform.

This is an independent prototype. It is **not** a general game engine, not a Blender replacement, and has no Virt-A-Mate affiliation.

Technical route: [`docs/technical-route-v1.0.md`](docs/technical-route-v1.0.md).

## Prototype 001 (current)

Vertical slice, single character:

1. Import a rigged glTF character (CC0 MPFB2 adult body).
2. Play a preset animation (authored `rest` / `arm_wave` — the sample GLB has no clips).
3. Auto-generate a physics skeleton (selected bones → rigid bodies + joints + capsule proxies; not the render mesh).
4. Hold a reasonable pose under PD / active-ragdoll control.
5. Scripted (and later mouse) grab of the left wrist via a **spring joint to a kinematic target**. The rigid body is never teleported.
6. The arm / shoulder / spine produce a chain response.
7. On release the pose recovers toward the rest/hold pose.
8. The session is recorded and replayed; live vs replay pose error is written to JSON.

Soft tissue, clothing, multi-character coupling, and realtime Blender sync are out of scope.

## Workspace

| Crate | Depends on Bevy / Rapier? |
|---|---|
| `character-core` | **No** |
| `character-import-gltf` | **No** (only `gltf`) |
| `character-controller` | **No** |
| `character-recording` | **No** |
| `character-rapier-adapter` | Rapier 0.26.1 |
| `character-bevy-adapter` | Bevy 0.16.1 |
| `character-desktop` | Both, via the adapters |

Pinned versions (for rustc 1.85.1): Bevy **0.16.1**, Rapier **0.26.1**, gltf **1.4.1**, glam **0.29.3**.

## Run

From `/workspace/character-platform`:

```bash
# Physics-only (no window). Writes poses, recording, and timing logs.
cargo run -p character-desktop -- p001 --no-render --out /workspace/character-platform-preview-p001

# Full slice including Bevy stills (DISPLAY=:5, software GL):
export DISPLAY=:5
export WGPU_BACKEND=gl
export LIBGL_ALWAYS_SOFTWARE=1
cargo run -p character-desktop -- p001 --out /workspace/character-platform-preview-p001
```

Tests (core / import / controller / recording / rapier adapter):

```bash
cargo test --workspace --exclude character-bevy-adapter --exclude character-desktop
./scripts/check-core-deps.sh
```

## Assets

Sample and derived character files are clearly open assets only. Vita and MPFB2 in `data/samples/` are CC0. Official Blender Studio Rain (CC-BY) is a derived runtime GLB in `data/generated/Rain.glb`; see `data/generated/LICENSE-Rain.txt` for the required credit. See `data/samples/README.md`. Official Microsoft Rocketbox Male_Adult_04 (MIT, Copyright (c) 2020 Microsoft) is a derived runtime GLB in `data/generated/Rocketbox-Male_Adult_04.glb`; see `data/generated/LICENSE-Rocketbox-Male_Adult_04.txt`.

## What this repo does not do

- Edit or port `/workspace/vam-lite` (the old Three.js + XPBD prototype). It remains L3 reference only.
- Full-body FEM, clothing, multi-character physics, or realtime Blender sync.
- Use commercial or pirated game assets.
