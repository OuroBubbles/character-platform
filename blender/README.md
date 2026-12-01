# External one-way Blender / MPFB2 asset pipeline

Blender is an **external** headless tool. It is not embedded in the desktop
app and there is no realtime bidirectional sync.

## Blender install (this box)

Official Blender 4.5.17 LTS linux-x64 tarball, same build cited in
`data/samples/LICENSE-MPFB2-Adult.txt`:

- URL: https://download.blender.org/release/Blender4.5/blender-4.5.17-linux-x64.tar.xz
- sha256: `b7d09d1aa7c346fed1e56390e815dbf1589d47324734fbad9e2007fe75ca0b8d`
- Extracted to: `/workspace/tools/blender-4.5.17-linux-x64`
- Wrapper symlink: `/workspace/tools/blender`

```bash
# verified 2026-12-01
wget -O /tmp/blender-4.5.17-linux-x64.tar.xz \
  https://download.blender.org/release/Blender4.5/blender-4.5.17-linux-x64.tar.xz
echo b7d09d1aa7c346fed1e56390e815dbf1589d47324734fbad9e2007fe75ca0b8d \
  /tmp/blender-4.5.17-linux-x64.tar.xz | sha256sum -c
mkdir -p /workspace/tools
tar -C /workspace/tools -xf /tmp/blender-4.5.17-linux-x64.tar.xz
ln -sfn /workspace/tools/blender-4.5.17-linux-x64 /workspace/tools/blender
/workspace/tools/blender/blender --version
```

## MPFB2 plugin and CC0 system assets

Used only as inputs to this pipeline. Not redistributed inside the accepted
sample files, which stay untouched.

- MPFB2 plugin (GPL tool): https://files.makehumancommunity.org/plugins/mpfb2-latest.zip
  - downloaded 2026-12-01, sha256 `3fc670730a55acfcfe5aa7e2f2c2abad949a2d2f279efca5750ca111140aa5a8`
  - addon reports build info `20261130`, version 2.0.18
- MakeHuman system assets (CC0):
  https://files.makehumancommunity.org/asset_packs/makehuman_system_assets/makehuman_system_assets_cc0.zip
  - sha256 `b542127a8e25547c7c29c19f2d1d2adb9a664c80396ecd694095dbc8028a0107`
  - unzip into `tools/blender-cache/makehuman_system_assets_cc0/` so
    `skins/young_caucasian_female/young_caucasian_female.mhmat` exists

```bash
mkdir -p tools/blender-cache
cd tools/blender-cache
wget -O mpfb2-latest.zip https://files.makehumancommunity.org/plugins/mpfb2-latest.zip
wget -O makehuman_system_assets_cc0.zip \
  https://files.makehumancommunity.org/asset_packs/makehuman_system_assets/makehuman_system_assets_cc0.zip
unzip -q makehuman_system_assets_cc0.zip -d makehuman_system_assets_cc0
```

## Regenerate the derived body-shape asset

Does **not** edit `data/samples/MPFB2-Adult.glb` or `data/samples/Vita.vrm`.

```bash
scripts/export-mpfb2-body-shapes.sh
# writes data/generated/MPFB2-Adult-body-shapes.glb
# and data/generated/MPFB2-Adult-body-shapes.json
```

The derived GLB uses the same adult-female MPFB macros as the accepted
sample (gender 0, age 0.55, muscle 0.42, weight 0.56, proportions 0.55,
height 0.52, cupsize 0.72, firmness 0.42, caucasian 1.0). Named shape
keys are official macros / MakeHuman targets sampled against that rest
pose (0 = rest, 1 = the named extreme):

| Shape key    | Official source                         |
|--------------|-----------------------------------------|
| Weight       | MPFB2 macro `weight` = 1.0              |
| Cupsize      | MPFB2 macro `cupsize` = 1.0             |
| TorsoWidth   | `torso/torso-scale-horiz-incr` = 1.0    |
| Hips         | `hip/hip-scale-horiz-incr` = 1.0        |
| Stomach      | `stomach/stomach-tone-decr` = 1.0       |

No invented vertex deltas. No uniform whole-body scale.

## Regenerate the derived face-shape asset

Writes a *new named* file. Does **not** overwrite
`data/generated/MPFB2-Adult-body-shapes.glb`, samples, or sources.

```bash
scripts/export-mpfb2-face-shapes.sh
# writes data/generated/MPFB2-Adult-face-shapes.glb
# and data/generated/MPFB2-Adult-face-shapes.json
```

Same accepted adult-female rest phenotype as the body-shapes export.
Named shape keys are official MakeHuman / MPFB2 2.0.18 modeling targets
(0 = rest, 1 = the named extreme), kept as separate morphs — not a baked
combination:

| Shape key           | Official source                    |
|---------------------|------------------------------------|
| HeadTransUp         | `head/head-trans-up` = 1.0         |
| HeadTransForward    | `head/head-trans-forward` = 1.0    |
| HeadScaleDepthIncr  | `head/head-scale-depth-incr` = 1.0 |
| HeadScaleHorizIncr  | `head/head-scale-horiz-incr` = 1.0 |
| HeadScaleVertIncr   | `head/head-scale-vert-incr` = 1.0  |

`HeadTransUp` is the primary official stills target: it moves sockets,
brows, and mouth +30 mm, versus official Weight's ~1.1 mm. Accessories
in this file have no morph targets; `view-face-refit` applies the runtime
refit. `view-body` keeps using the body-shapes GLB.


The exporter also disconnects Principled BSDF Alpha on effectively opaque
maps (body, tongue, eyes) and tags those materials OPAQUE with backface
culling. MPFB2 GAMEENGINE otherwise links Image Texture Alpha even for
RGB-only skin, and the glTF file would be written `alphaMode: BLEND` +
`doubleSided`, which shows interior meshes through the body. Lashes,
brows, and teeth keep blended alpha. The accepted sample is left
untouched; the Bevy preview path applies the same correction at load time
so the original `MPFB2-Adult.glb` displays correctly without a re-export.

The converter and source-export wrappers default to the **official binary**:

```bash
# Official executable (use this). `/workspace/tools/blender` is a *directory* symlink.
export CHARACTER_BLENDER=/workspace/tools/blender-4.5.17-linux-x64/blender
```

## Retained .blend / .fbx sources and one-way conversion

Does **not** edit `data/samples/MPFB2-Adult.glb`. Recreates the same official
adult-female macros, packs textures, and writes retained sources plus
standardized GLBs.

```bash
scripts/export-mpfb2-adult-sources.sh
# writes data/sources/MPFB2-Adult.blend and data/sources/MPFB2-Adult.fbx

scripts/convert-to-glb.sh data/sources/MPFB2-Adult.fbx \
  data/generated/MPFB2-Adult-from-fbx.glb
scripts/convert-to-glb.sh data/sources/MPFB2-Adult.blend \
  data/generated/MPFB2-Adult-from-blend.glb
```

`blender/convert_to_glb.py` is the headless one-way converter invoked as
`blender --background --python`. It applies the opaque-map material fix
(body/tongue OPAQUE + backface cull; eyes, lashes, brows, and teeth stay
blended so the cornea/highlight is not painted as a pale disc) and writes
an inspection report (`*.report.json`) covering bones, skinning, materials,
morphs, animations, and any manual-fix boundary.

The desktop command `view-import` (alias `view-live --import`) classifies
the source in the Bevy-free `character-asset-pipeline` crate, spawns this
official Blender binary only for `.blend` / `.fbx`, then loads the resulting
GLB in the existing viewer. Blender is not embedded; there is no realtime
sync.

## Rain (official Blender Studio character, CC-BY)

One-way export of the official Rain v3 CloudRig `.blend` to a game-like
runtime GLB. The control rig is not the runtime skeleton. This never
overwrites Vita or MPFB2 samples, sources, or derived files.

```bash
# Official package lives in the gitignored cache:
#   tools/blender-cache/rain-v3/Rain v3.3/rain_v3.2.blend
# Download: https://studio.blender.org/characters/rain/v3/
# Credit: Rain Rig (CC) Blender Foundation | studio.blender.org

scripts/export-rain.sh
# writes data/generated/Rain.glb
#     and data/generated/Rain.report.json
```

Required credit and provenance: `../data/generated/LICENSE-Rain.txt`.

## Rocketbox Male_Adult_04 (official Microsoft Rocketbox avatar, MIT)

One-way export of the official adult FBX
`Assets/Avatars/Adults/Male_Adult_04/Export/Male_Adult_04_facial.fbx`
to a runtime GLB. Official textures are remapped from the 3ds Max temp
paths in the FBX. This never overwrites Vita, MPFB2, or Rain samples,
sources, or derived files.

```bash
# Official textures live in the gitignored cache:
#   tools/blender-cache/rocketbox/Male_Adult_04/Textures/
# Source: https://github.com/microsoft/Microsoft-Rocketbox
# License: MIT, Copyright (c) 2020 Microsoft

scripts/export-rocketbox.sh
# writes data/generated/Rocketbox-Male_Adult_04.glb
#     and data/generated/Rocketbox-Male_Adult_04.report.json
```

Required license text and provenance: `../data/generated/LICENSE-Rocketbox-Male_Adult_04.txt`.
