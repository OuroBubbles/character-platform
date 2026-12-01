#!/usr/bin/env python3
"""Export retained CC0 .blend and .fbx sources of the official adult phenotype.

This does NOT edit data/samples/MPFB2-Adult.glb. It recreates the same official
MPFB2 adult-female macros and CC0 system assets, bakes the rest shape (no
invented morphs), and writes new source files under data/sources/.
"""
from __future__ import annotations

import os
import sys
import traceback
from pathlib import Path

import bpy

# Allow `import mpfb2_common` when Blender runs this file.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from mpfb2_common import (  # noqa: E402
    DEFAULT_MACROS,
    dynamic_import,
    install_mpfb,
    parse_args,
    scale_images,
    tag_opaque_materials,
)


def delete_non_body_verts(obj: bpy.types.Object) -> None:
    vg = obj.vertex_groups.get("body")
    if vg is None:
        raise RuntimeError("basemesh has no 'body' vertex group")
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.mode_set(mode="OBJECT")
    for mod in list(obj.modifiers):
        if mod.type == "MASK":
            print("removing MASK modifier", mod.name)
            obj.modifiers.remove(mod)
    n0 = len(obj.data.vertices)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="DESELECT")
    bpy.ops.object.mode_set(mode="OBJECT")
    kept = 0
    for v in obj.data.vertices:
        keep = False
        try:
            if vg.weight(v.index) > 0.01:
                keep = True
                kept += 1
        except RuntimeError:
            pass
        v.select = not keep
    print("body-group keep", kept, "of", n0)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.delete(type="VERT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.mesh.normals_make_consistent(inside=False)
    bpy.ops.object.mode_set(mode="OBJECT")
    print("body verts after helper delete", len(obj.data.vertices))


def main() -> None:
    args = parse_args()
    zip_path = args.get("mpfb-zip", "")
    assets = args.get("assets", "")
    blend_out = args.get("blend-out", "")
    fbx_out = args.get("fbx-out", "")
    if not zip_path or not assets or not blend_out or not fbx_out:
        raise SystemExit(
            "usage: --mpfb-zip ZIP --assets DIR --blend-out FILE.blend --fbx-out FILE.fbx"
        )
    blend_out = os.path.abspath(blend_out)
    fbx_out = os.path.abspath(fbx_out)
    assets = os.path.abspath(assets)
    os.makedirs(os.path.dirname(blend_out) or ".", exist_ok=True)
    os.makedirs(os.path.dirname(fbx_out) or ".", exist_ok=True)

    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()

    install_mpfb(zip_path)

    HumanService = dynamic_import("mpfb.services.humanservice", "HumanService")
    TargetService = dynamic_import("mpfb.services.targetservice", "TargetService")
    HumanObjectProperties = dynamic_import(
        "mpfb.entities.objectproperties", "HumanObjectProperties"
    )

    macro = TargetService.get_default_macro_info_dict()
    macro.update({k: v for k, v in DEFAULT_MACROS.items() if k != "race"})
    macro["race"] = dict(DEFAULT_MACROS["race"])
    print("MACRO:", macro)

    human = HumanService.create_human(macro_detail_dict=macro, scale=0.1)
    print("created", human.name, "verts", len(human.data.vertices))

    # Bake the official rest phenotype into the basis. No invented morphs.
    TargetService.bake_targets(human)
    print("baked default macros into basis, verts", len(human.data.vertices))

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

    delete_non_body_verts(human)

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

    scale_images(1024)
    tag_opaque_materials()

    try:
        bpy.ops.file.pack_all()
        print("packed all images into the .blend")
    except Exception as exc:
        print("pack_all:", repr(exc))

    bpy.ops.wm.save_as_mainfile(filepath=blend_out)
    print("SAVED BLEND", blend_out, "bytes", os.path.getsize(blend_out))

    bpy.ops.object.select_all(action="DESELECT")
    for obj in bpy.data.objects:
        if obj.type in {"MESH", "ARMATURE"}:
            obj.select_set(True)
    bpy.context.view_layer.objects.active = arm
    # Y-up, -Z forward matches the glTF export used by the accepted sample.
    bpy.ops.export_scene.fbx(
        filepath=fbx_out,
        use_selection=True,
        object_types={"ARMATURE", "MESH"},
        use_mesh_modifiers=True,
        add_leaf_bones=False,
        bake_anim=False,
        bake_space_transform=True,
        apply_scale_options="FBX_SCALE_ALL",
        axis_forward="-Z",
        axis_up="Y",
        path_mode="COPY",
        embed_textures=True,
        use_armature_deform_only=True,
    )
    print("SAVED FBX", fbx_out, "bytes", os.path.getsize(fbx_out) if os.path.isfile(fbx_out) else 0)
    print("SOURCES OK")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
