#!/usr/bin/env python3
"""One-way Blender/MPFB2 pipeline: derived adult with official head/face shape keys.

This writes a *new named* file (default data/generated/MPFB2-Adult-face-shapes.glb).
It does NOT overwrite data/generated/MPFB2-Adult-body-shapes.glb or any
accepted sample / source file. Shape keys are official MPFB2 2.0.18 +
CC0 MakeHuman modeling targets, stored as separate named morphs (not a
baked combination). Reuses helpers from export_mpfb2_body_shapes.py.

  export BLENDER_USER_RESOURCES=/workspace/character-platform/tools/blender-userdata
  /workspace/tools/blender-4.5.17-linux-x64/blender --background --python \\
    blender/export_mpfb2_face_shapes.py -- \\
    --mpfb-zip tools/blender-cache/mpfb2-latest.zip \\
    --assets tools/blender-cache/makehuman_system_assets_cc0 \\
    --out data/generated/MPFB2-Adult-face-shapes.glb
"""
from __future__ import annotations

import json
import os
import sys
import traceback

import bpy

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export_mpfb2_body_shapes as exp  # noqa: E402


# Official CC0 MakeHuman / MPFB2 2.0.18 modeling targets that clearly move
# head/face landmarks at weight 1.0 (measured on the accepted adult
# phenotype). Kept as separate named morphs; not a combined bake.
# Landmark means are body-group verts nearest the official accessory
# centroids (eyes / brows / teeth), in millimetres.
FACE_SHAPES = [
    {
        "name": "HeadTransUp",
        "kind": "target",
        "source": "head/head-trans-up",
        "value": 1.0,
        "description": (
            "Official MakeHuman/MPFB2 target head/head-trans-up at 1.0. "
            "Translates head/face landmarks +30 mm in height (sockets, brows, "
            "and mouth). Primary official stills target: ~27x Weight's ~1.1 mm."
        ),
    },
    {
        "name": "HeadTransForward",
        "kind": "target",
        "source": "head/head-trans-forward",
        "value": 1.0,
        "description": (
            "Official MakeHuman/MPFB2 target head/head-trans-forward at 1.0. "
            "Translates head/face landmarks 30 mm forward."
        ),
    },
    {
        "name": "HeadScaleDepthIncr",
        "kind": "target",
        "source": "head/head-scale-depth-incr",
        "value": 1.0,
        "description": (
            "Official MakeHuman/MPFB2 target head/head-scale-depth-incr at 1.0. "
            "Moves sockets, brows, and mouth ~11.3 mm in depth."
        ),
    },
    {
        "name": "HeadScaleHorizIncr",
        "kind": "target",
        "source": "head/head-scale-horiz-incr",
        "value": 1.0,
        "description": (
            "Official MakeHuman/MPFB2 target head/head-scale-horiz-incr at 1.0. "
            "Widens the head; eye sockets move ~6.5 mm laterally (midline brows/"
            "mouth landmarks move little)."
        ),
    },
    {
        "name": "HeadScaleVertIncr",
        "kind": "target",
        "source": "head/head-scale-vert-incr",
        "value": 1.0,
        "description": (
            "Official MakeHuman/MPFB2 target head/head-scale-vert-incr at 1.0. "
            "Stretches the head vertically; mouth landmarks ~10.6 mm, brows "
            "~2.7 mm, sockets ~1.6 mm."
        ),
    },
]

FORBIDDEN_BASENAMES = {
    "MPFB2-Adult-body-shapes.glb",
    "MPFB2-Adult.glb",
    "MPFB2-Adult.blend",
    "MPFB2-Adult.fbx",
    "Vita.vrm",
    "MPFB2-Adult-from-fbx.glb",
    "MPFB2-Adult-from-blend.glb",
    "MPFB2-Adult-arm-wave.glb",
    "MPFB2-Adult-arm-wave.blend",
}


def main() -> None:
    args = exp.parse_args()
    zip_path = args.get("mpfb-zip", "")
    assets = args.get("assets", "")
    out = args.get("out", "")
    if not zip_path or not assets or not out:
        raise SystemExit("usage: --mpfb-zip ZIP --assets DIR --out FILE.glb")
    out = os.path.abspath(out)
    assets = os.path.abspath(assets)
    base = os.path.basename(out)
    if base in FORBIDDEN_BASENAMES:
        raise SystemExit(
            f"refusing to overwrite accepted/derived file {out}; "
            "write a new named derived file such as MPFB2-Adult-face-shapes.glb"
        )
    # Extra belt-and-braces: never write into data/samples or data/sources.
    norm = out.replace("\\", "/")
    if "/data/samples/" in norm or "/data/sources/" in norm:
        raise SystemExit(f"refusing to write under samples/sources: {out}")
    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)

    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()

    exp.install_mpfb(zip_path)

    HumanService = exp.dynamic_import("mpfb.services.humanservice", "HumanService")
    TargetService = exp.dynamic_import("mpfb.services.targetservice", "TargetService")
    HumanObjectProperties = exp.dynamic_import(
        "mpfb.entities.objectproperties", "HumanObjectProperties"
    )
    LocationService = exp.dynamic_import("mpfb.services.locationservice", "LocationService")

    macro = TargetService.get_default_macro_info_dict()
    macro.update({k: v for k, v in exp.DEFAULT_MACROS.items() if k != "race"})
    macro["race"] = dict(exp.DEFAULT_MACROS["race"])
    print("MACRO:", macro)

    human = HumanService.create_human(macro_detail_dict=macro, scale=0.1)
    print("created", human.name, "verts", len(human.data.vertices))

    rest = exp.evaluated_coords(human)
    print("rest coords", len(rest))

    shapes = []
    td = LocationService.get_mpfb_data("targets")
    for spec in FACE_SHAPES:
        spec = dict(spec)
        path = os.path.join(td, spec["source"] + ".target.gz")
        if not os.path.isfile(path):
            raise FileNotFoundError(path)
        sk = TargetService.load_target(human, path, weight=float(spec["value"]))
        bpy.context.view_layer.update()
        coords = exp.evaluated_coords(human)
        md = exp.max_delta(rest, coords)
        spec["max_delta_m"] = round(md, 5)
        spec["coords"] = coords
        print(
            f"sampled {spec['name']} from {spec['source']} "
            f"max_delta={md:.4f}m sk={getattr(sk, 'name', sk)}"
        )
        if md < 0.005:
            raise RuntimeError(
                f"{spec['name']} max vertex delta {md:.4f}m is too small; "
                "refusing to export a fake shape"
            )
        if hasattr(sk, "value"):
            sk.value = 0.0
        TargetService.set_target_value(
            human, getattr(sk, "name", spec["source"].split("/")[-1]), 0.0
        )
        bpy.context.view_layer.update()
        shapes.append(spec)

    exp.restore_default_macros(HumanObjectProperties, TargetService, human)

    TargetService.bake_targets(human)
    print("baked default macros into basis, verts", len(human.data.vertices))
    basis = [v.co.copy() for v in human.data.vertices]
    if len(basis) != len(rest):
        raise RuntimeError(f"basis verts {len(basis)} != rest {len(rest)}")
    bake_err = exp.max_delta(basis, rest)
    print("bake vs rest max_delta", round(bake_err, 6))

    for spec in shapes:
        exp.add_named_shapekey(human, spec["name"], spec["coords"])
        del spec["coords"]

    skin = os.path.join(assets, "skins/young_caucasian_female/young_caucasian_female.mhmat")
    if os.path.isfile(skin):
        HumanService.set_character_skin(skin, human, skin_type="GAMEENGINE")
        print("SKIN", skin)
    else:
        print("WARNING: skin not found", skin)

    extras = [
        ("Eyes", os.path.join(assets, "eyes/high-poly/high-poly.mhclo")),
        ("Teeth", os.path.join(assets, "teeth/teeth_base/teeth_base.mhclo")),
        ("Eyebrows", os.path.join(assets, "eyebrows/eyebrow001/eyebrow001.mhclo")),
        ("Eyelashes", os.path.join(assets, "eyelashes/eyelashes01/eyelashes01.mhclo")),
        ("Tongue", os.path.join(assets, "tongue/tongue01/tongue01.mhclo")),
    ]
    for atype, path in extras:
        if not os.path.isfile(path):
            print("SKIP missing", atype, path)
            continue
        try:
            HumanService.add_mhclo_asset(
                path,
                human,
                asset_type=atype,
                material_type="GAMEENGINE",
                subdiv_levels=0,
                set_up_rigging=True,
                interpolate_weights=True,
                import_subrig=False,
                import_weights=False,
            )
            print("ASSET", atype, os.path.basename(path))
        except Exception as exc:
            print("ASSET FAILED", atype, repr(exc))
            traceback.print_exc()

    arm = HumanService.add_builtin_rig(human, "game_engine")
    print("RIG", arm.name if arm else None, "bones", [b.name for b in arm.data.bones] if arm else [])
    for obj in list(bpy.data.objects):
        if obj.type != "MESH":
            continue
        if obj.parent != arm:
            mw = obj.matrix_world.copy()
            obj.parent = arm
            obj.matrix_world = mw
            print("reparented", obj.name, "->", arm.name)

    exp.delete_non_body_verts_keep_shapekeys(human)

    try:
        bpy.ops.object.select_all(action="DESELECT")
        arm.select_set(True)
        bpy.context.view_layer.objects.active = arm
        for obj in bpy.data.objects:
            if obj.type in {"MESH", "ARMATURE"}:
                obj.select_set(True)
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    except Exception as exc:
        print("transform_apply:", repr(exc))

    exp.scale_images(1024)
    exp.tag_opaque_materials()

    bpy.ops.object.select_all(action="DESELECT")
    for obj in bpy.data.objects:
        if obj.type in {"MESH", "ARMATURE"}:
            obj.select_set(True)
            print(
                "exporting object",
                obj.name,
                obj.type,
                "verts",
                len(obj.data.vertices) if obj.type == "MESH" else "-",
                "shapekeys",
                len(obj.data.shape_keys.key_blocks) if obj.type == "MESH" and obj.data.shape_keys else 0,
            )
    bpy.context.view_layer.objects.active = arm
    bpy.ops.export_scene.gltf(
        filepath=out,
        export_format="GLB",
        use_selection=True,
        export_animations=False,
        export_yup=True,
        export_apply=True,
        export_skins=True,
        export_texcoords=True,
        export_normals=True,
        export_materials="EXPORT",
        export_morph=True,
        export_morph_normal=True,
        export_morph_animation=False,
    )
    size = os.path.getsize(out) if os.path.isfile(out) else 0
    print("EXPORTED", out, "bytes", size)
    morphs = exp.glb_morph_names(out)
    print("GLB MORPH NAMES", morphs)
    expected = [s["name"] for s in shapes]
    missing = [n for n in expected if n not in morphs]
    if missing:
        raise SystemExit(f"derived GLB is missing shape keys {missing}; found {morphs}")

    report = {
        "derived_asset": out,
        "bytes": size,
        "source_sample": "data/samples/MPFB2-Adult.glb (untouched; shapekeys were baked in that export)",
        "macros_rest": exp.DEFAULT_MACROS,
        "mpfb_version": "2.0.18",
        "body_shapes_glb": "data/generated/MPFB2-Adult-body-shapes.glb (untouched by this pipeline)",
        "targets": shapes,
        "exported_morphs": morphs,
        "body_verts": len(human.data.vertices),
        "official_stills_target": "HeadTransUp",
        "notes": [
            "External one-way Blender + MPFB2 pipeline. Blender is not embedded in the desktop app.",
            "Shape keys are official CC0 MakeHuman/MPFB2 2.0.18 modeling targets, sampled against the accepted adult phenotype and stored as 0=rest, 1=named extreme. They are separate named morphs, not a baked combination.",
            "Primary stills target is HeadTransUp (official head/head-trans-up at 1.0), which moves sockets, brows, and mouth +30 mm — far more than official Weight (~1.1 mm).",
            "Accessories (eyes/teeth/brows/lashes/tongue) have no morph targets in this file; runtime FaceAccessoryRefit is responsible for seating them.",
            "Jaw/lip sealing from the accepted baked export is not replayed here. Mouth slightly open is an accepted leftover.",
            "This file does not replace MPFB2-Adult-body-shapes.glb; view-body keeps using that asset.",
        ],
    }
    manifest = os.path.splitext(out)[0] + ".json"
    with open(manifest, "w", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    print("MANIFEST", manifest)
    print("PIPELINE OK")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
