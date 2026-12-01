# Generated (derived) character assets

These files are outputs of the external one-way Blender / MPFB2 pipeline.
They are **not** the accepted original samples.

- Do not edit `../samples/MPFB2-Adult.glb` or `../samples/Vita.vrm`.
- Regenerate with `scripts/export-mpfb2-body-shapes.sh` (see `../../blender/README.md`).
- `MPFB2-Adult-body-shapes.glb` is an adult MPFB2 body with official body-shape
  keys (Weight, Cupsize, TorsoWidth, Hips, Stomach). Use it from `view-body`.

## Converted runtime GLBs (Stage 1 one-way import)

These are **new** filenames. They do not overwrite `MPFB2-Adult-body-shapes.glb`.

| File | Source |
|------|--------|
| `MPFB2-Adult-from-fbx.glb` | `../sources/MPFB2-Adult.fbx` |
| `MPFB2-Adult-from-blend.glb` | `../sources/MPFB2-Adult.blend` |
| `*.report.json` | inspection report written by the converter |

Regenerate (official Blender 4.5.17 LTS; override with `CHARACTER_BLENDER`):

```bash
scripts/convert-to-glb.sh data/sources/MPFB2-Adult.fbx data/generated/MPFB2-Adult-from-fbx.glb
scripts/convert-to-glb.sh data/sources/MPFB2-Adult.blend data/generated/MPFB2-Adult-from-blend.glb
```

Sources themselves are recreated with `scripts/export-mpfb2-adult-sources.sh` from the
same official MPFB2 adult-female macros. The accepted sample
`../samples/MPFB2-Adult.glb` is never edited.
