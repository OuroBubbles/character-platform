#!/usr/bin/env python3
"""One-way headless conversion of .blend or .fbx to a standardized GLB.

Applies the same opaque-map material fix as the MPFB2 body-shape exporter.
Writes an inspection report next to the GLB (or to --report).
"""
from __future__ import annotations

import os
import sys
import traceback
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mpfb2_common import (  # noqa: E402
    export_standardized_glb,
    inspect_glb,
    inspect_scene,
    parse_args,
    tag_opaque_materials,
)



def bake_world_transforms_on_meshes() -> None:
    """Bake object world transforms into mesh data (identity local).

    FBX import leaves a residual +90 deg X rotation on unskinned accessories
    (eyes, lashes, brows, teeth, tongue). The preview path writes accessory
    transforms in rig/world space and assumes identity locals, like the
    accepted sample. Baking here keeps the converter, not the viewer, as the
    place that standardizes the asset.
    """
    import bpy
    from mathutils import Matrix

    for obj in list(bpy.data.objects):
        if obj.type != "MESH":
            continue
        mw = obj.matrix_world.copy()
        if mw == Matrix.Identity(4):
            continue
        obj.data.transform(mw)
        obj.data.update()
        parent = obj.parent
        parent_type = obj.parent_type
        parent_bone = obj.parent_bone
        obj.parent = None
        obj.matrix_world = Matrix.Identity(4)
        if parent is not None:
            obj.parent = parent
            obj.parent_type = parent_type
            if parent_type == "BONE":
                obj.parent_bone = parent_bone
            obj.matrix_parent_inverse = parent.matrix_world.inverted()
            obj.matrix_basis.identity()
            print("BAKED WORLD XFORM", obj.name)
        else:
            print("BAKED WORLD XFORM (unparented)", obj.name)


def import_source(path: str) -> str:
    ext = Path(path).suffix.lower()
    if ext == ".blend":
        bpy.ops.wm.open_mainfile(filepath=path)
        return "blend"
    if ext == ".fbx":
        bpy.ops.wm.read_factory_settings(use_empty=True)
        # ignore_leaf_bones=False: Blender treats fingertip, ball, and head
        # bones as leaves. Dropping them breaks the accepted game_engine map.
        bpy.ops.import_scene.fbx(
            filepath=path,
            automatic_bone_orientation=False,
            ignore_leaf_bones=False,
            axis_forward="-Z",
            axis_up="Y",
        )
        return "fbx"
    raise SystemExit(f"unsupported source type: {path}")


def main() -> None:
    args = parse_args()
    source = args.get("source") or args.get("in") or ""
    out = args.get("out", "")
    report_path = args.get("report", "")
    if not source or not out:
        raise SystemExit("usage: --source FILE.(blend|fbx) --out FILE.glb [--report FILE.json]")
    source = os.path.abspath(source)
    out = os.path.abspath(out)
    if not os.path.isfile(source):
        raise SystemExit(f"source missing: {source}")
    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    if not report_path:
        report_path = os.path.splitext(out)[0] + ".report.json"
    report_path = os.path.abspath(report_path)

    kind = import_source(source)
    bake_world_transforms_on_meshes()
    tagged = tag_opaque_materials()
    scene = inspect_scene()
    export_standardized_glb(out, export_morph=True)
    glb = inspect_glb(out)

    manual = []
    if not scene["armatures"]:
        manual.append("No armature in the imported scene; the GLB may be unskinned.")
    if not scene["canonical_bones_present"].get("upperarm_l"):
        manual.append(
            "Canonical game_engine bone 'upperarm_l' was not found after import. "
            "Authored arm_wave cannot be retargeted automatically; stand/inspect only."
        )
    if glb.get("image_count", 0) == 0:
        manual.append("Converted GLB has no embedded images; textures may be missing.")
    if not any(m.get("has_baseColorTexture") for m in glb.get("materials") or []):
        manual.append("No baseColorTexture on materials; albedo may be missing.")

    import json
    from datetime import datetime, timezone

    report = {
        "source_path": source,
        "source_type": kind,
        "source_bytes": os.path.getsize(source),
        "output_path": out,
        "output_bytes": os.path.getsize(out) if os.path.isfile(out) else 0,
        "blender": bpy.app.version_string,
        "converted_at": datetime.now(timezone.utc).isoformat(),
        "material_fix": tagged,
        "scene_before_export": scene,
        "glb": glb,
        "checks": {
            "has_armature": bool(scene["armatures"]),
            "has_skinning": bool(glb.get("skin_count")),
            "has_textures": (glb.get("image_count") or 0) > 0,
            "canonical_upperarm_l": bool(scene["canonical_bones_present"].get("upperarm_l")),
            "morph_count": len(glb.get("morph_names") or []),
            "animation_count": glb.get("animation_count") or 0,
        },
        "manual_fix_boundary": manual,
        "notes": [
            "External one-way Blender conversion. Blender is not embedded in the desktop app.",
            "Original source file was not modified.",
            "Opaque-map Alpha was disconnected before glTF export (lashes/brows/teeth stay blended).",
            "Visual similarity to the accepted MPFB2-Adult.glb is the bar, not pixel identity.",
        ],
    }
    os.makedirs(os.path.dirname(report_path) or ".", exist_ok=True)
    with open(report_path, "w", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    print("REPORT", report_path)
    if manual:
        print("MANUAL FIX BOUNDARY:")
        for line in manual:
            print(" -", line)
    print("CONVERT OK")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
