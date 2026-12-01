# Generated (derived) character assets

These files are outputs of the external one-way Blender / MPFB2 pipeline.
They are **not** the accepted original samples.

- Do not edit `../samples/MPFB2-Adult.glb` or `../samples/Vita.vrm`.
- Regenerate body shapes with `scripts/export-mpfb2-body-shapes.sh` (see `../../blender/README.md`).
- `MPFB2-Adult-body-shapes.glb` is an adult MPFB2 body with official body-shape
  keys (Weight, Cupsize, TorsoWidth, Hips, Stomach). Use it from `view-body`.
  Do not overwrite this file when exporting face shapes.
- Regenerate face shapes with `scripts/export-mpfb2-face-shapes.sh`.
- `MPFB2-Adult-face-shapes.glb` is a *new named* derived file with official
  head/face targets (HeadTransUp, HeadTransForward, HeadScaleDepthIncr,
  HeadScaleHorizIncr, HeadScaleVertIncr). Use it from `view-face-refit`.
  It does not replace the body-shapes GLB.


## Rain (CC-BY, third character sample)

`Rain.glb` is a **new named** derived runtime file from the official
Blender Studio [Rain v3](https://studio.blender.org/characters/rain/v3/)
rig (package `rain-v33.zip` / `Rain v3.3/rain_v3.2.blend`). It does not
replace or overwrite any Vita or MPFB2 sample, source, or derived file.

Required credit: **Rain Rig (CC) Blender Foundation | studio.blender.org**
(CC-BY 4.0). See `LICENSE-Rain.txt`.

The official `.blend` and textures stay in the gitignored cache
(`tools/blender-cache/rain-v3/`) and are not committed. Regenerate with
`scripts/export-rain.sh`. Preview with `view-rain`.

## Converted runtime GLBs (Stage 1 one-way import)

These are **new** filenames. They do not overwrite `MPFB2-Adult-body-shapes.glb`
or `MPFB2-Adult-face-shapes.glb`.

| File | Source |
|------|--------|
| `MPFB2-Adult-from-fbx.glb` | `../sources/MPFB2-Adult.fbx` |
| `MPFB2-Adult-from-blend.glb` | `../sources/MPFB2-Adult.blend` |
| `Rain.glb` | official Rain v3.3 `.blend` in `tools/blender-cache/rain-v3/` (CC-BY; not committed) |
| `*.report.json` | inspection report written by the converter |

Regenerate (official Blender 4.5.17 LTS; override with `CHARACTER_BLENDER`):

```bash
scripts/convert-to-glb.sh data/sources/MPFB2-Adult.fbx data/generated/MPFB2-Adult-from-fbx.glb
scripts/convert-to-glb.sh data/sources/MPFB2-Adult.blend data/generated/MPFB2-Adult-from-blend.glb
```

Sources themselves are recreated with `scripts/export-mpfb2-adult-sources.sh` from the
same official MPFB2 adult-female macros. The accepted sample
`../samples/MPFB2-Adult.glb` is never edited.
