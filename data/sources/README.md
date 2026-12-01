# Retained source files (CC0)

These are **source** files for the Stage 1 one-way Blender conversion
pipeline. They are not the accepted runtime samples.

- Do not edit `../samples/MPFB2-Adult.glb` or `../samples/Vita.vrm`.
- These files are a fresh MPFB2 export of the **same official adult-female
  macros** used for the accepted default body, plus official CC0 MakeHuman
  system assets (skin, high-poly eyes, teeth, brows, lashes, tongue).
- They are CC0 derivatives, not a new character and not an in-place edit of
  the accepted sample GLB.

## Phenotype (MPFB macro, 0..1)

Same values as `../samples/LICENSE-MPFB2-Adult.txt`:

- gender 0, age 0.55, muscle 0.42, weight 0.56
- proportions 0.55, height 0.52, cupsize 0.72, firmness 0.42
- race: caucasian 1.0

Shape keys are baked into the basis (no invented morphs). Textures are
capped at 1024². Official HM08 helper verts are removed. The MPFB
`game_engine` rig is included.

## License / provenance

- MakeHuman / MPFB2 official exports and core assets: CC0 1.0
- MPFB2 plugin itself is GPL (tool only; not redistributed here)
- System assets pack: `makehuman_system_assets_cc0` (CC0)
- See `../samples/LICENSE-MPFB2-Adult.txt` for the same lineage and FAQ links

## Regenerate

```bash
# Official Blender 4.5.17 LTS binary on this box:
#   /workspace/tools/blender-4.5.17-linux-x64/blender
# Override with CHARACTER_BLENDER if needed.

scripts/export-mpfb2-adult-sources.sh
# writes data/sources/MPFB2-Adult.blend
#     and data/sources/MPFB2-Adult.fbx

scripts/convert-to-glb.sh data/sources/MPFB2-Adult.fbx \
  data/generated/MPFB2-Adult-from-fbx.glb
scripts/convert-to-glb.sh data/sources/MPFB2-Adult.blend \
  data/generated/MPFB2-Adult-from-blend.glb
```

Converted GLBs are standardized runtime files plus a `*.report.json`
inspection report. The source files are always kept so the GLBs can be
regenerated from source + script.
