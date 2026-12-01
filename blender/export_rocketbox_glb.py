#!/usr/bin/env python3
"""One-way export of an official Microsoft Rocketbox adult FBX to a runtime GLB.

Hard-refuses overwriting Vita, MPFB2, or Rain samples, sources, and derived
files. Remaps official textures (FBX paths point at a 3ds Max temp tree),
scales images for a comfortable git size, and keeps official bones and morphs.
"""
from __future__ import annotations

import os
import sys
import traceback
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from convert_to_glb import bake_world_transforms_on_meshes, import_source  # noqa: E402
from mpfb2_common import (  # noqa: E402
    export_standardized_glb,
    inspect_glb,
    inspect_scene,
    parse_args,
    scale_images,
    tag_opaque_materials,
)

PROTECTED_BASENAMES = {
    "MPFB2-Adult.glb",
    "MPFB2-Adult.blend",
    "MPFB2-Adult.fbx",
    "Vita.vrm",
    "MPFB2-Adult-body-shapes.glb",
    "MPFB2-Adult-face-shapes.glb",
    "MPFB2-Adult-from-fbx.glb",
    "MPFB2-Adult-from-blend.glb",
    "MPFB2-Adult-arm-wave.glb",
    "MPFB2-Adult-arm-wave.blend",
    "MPFB2-Adult-arm-wave.clip.json",
    "MPFB2-Adult-arm-wave.report.json",
    "MPFB2-Adult-body-shapes.json",
    "MPFB2-Adult-face-shapes.json",
    "Rain.glb",
    "LICENSE-Rain.txt",
    "Rain.report.json",
}


def refuse_protected(out: Path) -> None:
    if out.name in PROTECTED_BASENAMES:
        raise SystemExit(f"hard-refuse: would overwrite protected file {out}")
    parts = [p.lower() for p in out.parts]
    if "data" in parts and "samples" in parts:
        raise SystemExit(f"hard-refuse: will not write into data/samples ({out})")
    # Never clobber an existing protected source by writing through it.
    if out.exists() and out.name in PROTECTED_BASENAMES:
        raise SystemExit(f"hard-refuse: protected path already exists {out}")


def default_texture_dir(source: Path) -> Path:
    # Official layout: Adults/Male_Adult_04/Export/*.fbx and ../Textures/
    export_dir = source.parent
    if export_dir.name.lower() == "export":
        return export_dir.parent / "Textures"
    return export_dir / "Textures"


def remap_official_textures(texture_dir: Path) -> dict:
    found = {}
    missing = []
    if not texture_dir.is_dir():
        raise SystemExit(f"official texture directory missing: {texture_dir}")
    for im in list(bpy.data.images):
        raw = (im.filepath or "").replace("\\", "/")
        name = Path(raw).name if raw else ""
        candidate = texture_dir / name if name else None
        if candidate is not None and candidate.is_file():
            im.filepath = str(candidate)
            im.source = "FILE"
            try:
                im.reload()
            except Exception as exc:
                print("RELOAD FAILED", im.name, exc)
            print("REMAPPED", im.name, "->", candidate, "size", tuple(im.size))
            found[im.name] = {"file": str(candidate), "size": list(im.size), "bytes": candidate.stat().st_size}
        else:
            print("TEXTURE MISSING", im.name, im.filepath)
            missing.append({"image": im.name, "filepath": im.filepath, "wanted": str(candidate) if candidate else None})
    return {"texture_dir": str(texture_dir), "found": found, "missing": missing}



def fix_max_materials() -> dict:
    """Neutralize 3ds Max FBX metallic=1.0 so official color maps read as albedo.

    Official Rocketbox Unity import (FixRocketboxMaxImport) documents that Max
    materials store colour in the texture and come through as unsuitable Unity
    metal/glass. We do not invent textures; we only set Metallic to 0 on the
    official materials.
    """
    fixed = []
    for mat in bpy.data.materials:
        if not mat.use_nodes or not mat.node_tree:
            continue
        bsdf = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf is None or "Metallic" not in bsdf.inputs:
            continue
        sock = bsdf.inputs["Metallic"]
        if sock.is_linked:
            continue
        prev = float(sock.default_value)
        if prev >= 0.5:
            sock.default_value = 0.0
            print("MATERIAL METALLIC 0", mat.name, "was", prev)
            fixed.append({"name": mat.name, "metallic_was": prev})
    return {"metallic_cleared": fixed}



def world_mesh_aabb():
    from mathutils import Vector
    mins = [1e9, 1e9, 1e9]
    maxs = [-1e9, -1e9, -1e9]
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        for v in obj.bound_box:
            w = obj.matrix_world @ Vector(v)
            for i in range(3):
                mins[i] = min(mins[i], w[i])
                maxs[i] = max(maxs[i], w[i])
    return mins, maxs


def scale_rig_and_meshes(factor: float) -> None:
    from mathutils import Matrix
    for obj in list(bpy.data.objects):
        if obj.type == "MESH":
            obj.data.transform(Matrix.Scale(factor, 4))
            obj.data.update()
            obj.location = obj.location * factor
            print("SCALED MESH DATA", obj.name, "x", factor)
        if obj.type == "ARMATURE":
            bpy.ops.object.select_all(action="DESELECT")
            obj.select_set(True)
            bpy.context.view_layer.objects.active = obj
            bpy.ops.object.mode_set(mode="EDIT")
            for b in obj.data.edit_bones:
                b.head = b.head * factor
                b.tail = b.tail * factor
            bpy.ops.object.mode_set(mode="OBJECT")
            obj.location = obj.location * factor
            print("SCALED ARMATURE BONES", obj.name, "x", factor)



def bake_official_world_to_metres(arm) -> dict:
    """Bake official FBX object scale (0.01) and mesh locals into metre data.

    Official world space is already ~1.87 m with feet on the ground because
    the armature object is scaled by 0.01 and the mesh carries a compensating
    local offset. Meshes are unparented first (keep world), their data is
    baked, then bones are baked and the meshes are reparented to an identity
    armature. No invented bones or morphs.
    """
    from mathutils import Matrix

    if bpy.context.object is not None and bpy.context.object.mode != "OBJECT":
        bpy.ops.object.mode_set(mode="OBJECT")
    for obj in list(bpy.data.objects):
        if obj.animation_data is not None:
            print("CLEARED ANIMATION", obj.name)
            obj.animation_data_clear()
    for act in list(bpy.data.actions):
        bpy.data.actions.remove(act)

    bpy.context.view_layer.update()
    before = world_mesh_aabb()
    print("AABB BEFORE BAKE", [round(x, 4) for x in before[0]], [round(x, 4) for x in before[1]])

    meshes = [o for o in bpy.data.objects if o.type == "MESH"]
    # Unparent first, keeping the official world (metre) transform.
    bpy.ops.object.select_all(action="DESELECT")
    for obj in meshes:
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.parent_clear(type="CLEAR_KEEP_TRANSFORM")
        print("UNPARENTED KEEP WORLD", obj.name, "loc", list(obj.location), "scale", list(obj.scale))

    bpy.context.view_layer.update()
    mid = world_mesh_aabb()
    print("AABB AFTER UNPARENT", [round(x, 4) for x in mid[0]], [round(x, 4) for x in mid[1]])

    # Official facial FBX has many shape keys; data.transform is not
    # shapekey-safe. Apply the kept world (scale 0.01) with the operator.
    bpy.ops.object.select_all(action="DESELECT")
    for obj in meshes:
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        print("APPLIED MESH OBJECT TRANSFORMS", obj.name, "now scale", list(obj.scale), "loc", list(obj.location))
        obj.select_set(False)

    bpy.context.view_layer.update()
    mid2 = world_mesh_aabb()
    print("AABB AFTER MESH BAKE", [round(x, 4) for x in mid2[0]], [round(x, 4) for x in mid2[1]])

    arm_world = arm.matrix_world.copy()
    bpy.ops.object.select_all(action="DESELECT")
    arm.select_set(True)
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="EDIT")
    for b in arm.data.edit_bones:
        b.transform(arm_world)
    bpy.ops.object.mode_set(mode="OBJECT")
    arm.matrix_world = Matrix.Identity(4)
    print("BAKED ARMATURE WORLD", arm.name)

    for obj in meshes:
        obj.parent = arm
        obj.parent_type = "OBJECT"
        obj.matrix_parent_inverse = Matrix.Identity(4)
        obj.matrix_basis.identity()
        print("REPARENTED", obj.name)

    bpy.context.view_layer.update()
    mins, maxs = world_mesh_aabb()
    height = max(maxs[i] - mins[i] for i in range(3))
    print("AABB AFTER BAKE", [round(x, 4) for x in mins], [round(x, 4) for x in maxs], "height", round(height, 4))
    print("ARM NOW", "loc", list(arm.location), "scale", list(arm.scale))
    return {
        "before": {"min": list(before[0]), "max": list(before[1])},
        "after": {"min": mins, "max": maxs, "height": height},
        "armature_location": list(arm.location),
        "armature_scale": list(arm.scale),
    }



def apply_armature_object_transforms() -> dict:
    """Bake official FBX centimetre scale (0.01) and rest rotation into the rig.

    Clear the default 3ds Max Take 001 first so it cannot restore a 0.01 root
    scale on export. Apply scale and rotation only (not location) so the feet
    stay on the ground. If the world AABB is still in centimetres, scale
    official mesh and bone data by 0.01. No invented bones or morphs.
    """
    if bpy.context.object is not None and bpy.context.object.mode != "OBJECT":
        bpy.ops.object.mode_set(mode="OBJECT")
    for obj in list(bpy.data.objects):
        if obj.animation_data is not None:
            print("CLEARED ANIMATION", obj.name)
            obj.animation_data_clear()
    for act in list(bpy.data.actions):
        bpy.data.actions.remove(act)

    bpy.ops.object.select_all(action="DESELECT")
    applied = []
    for obj in list(bpy.data.objects):
        if obj.type != "ARMATURE":
            continue
        before = {
            "name": obj.name,
            "location": list(obj.location),
            "rotation_euler": list(obj.rotation_euler),
            "scale": list(obj.scale),
        }
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        obj.scale = (1.0, 1.0, 1.0)
        applied.append(before)
        print("APPLIED ARMATURE TRANSFORM", obj.name, "now scale", list(obj.scale), "loc", list(obj.location))
        obj.select_set(False)

    bpy.context.view_layer.update()
    mins, maxs = world_mesh_aabb()
    height = max(maxs[i] - mins[i] for i in range(3))
    print("AABB AFTER APPLY", [round(x, 4) for x in mins], [round(x, 4) for x in maxs], "height", round(height, 4))
    if height > 10.0:
        scale_rig_and_meshes(0.01)
        bpy.context.view_layer.update()
        mins, maxs = world_mesh_aabb()
        height = max(maxs[i] - mins[i] for i in range(3))
        print("AABB AFTER CM->M", [round(x, 4) for x in mins], [round(x, 4) for x in maxs], "height", round(height, 4))
        applied.append({"centimetre_to_metre": 0.01, "height": height})
    return {"applied_armatures": applied, "world_aabb": {"min": mins, "max": maxs, "height": height}}



def keep_opacity_blend(tagged: dict) -> dict:
    """Official m006_opacity is hair/card alpha; do not leave it forced opaque."""
    restored = []
    for mat in bpy.data.materials:
        if "opacity" not in mat.name.lower():
            continue
        if hasattr(mat, "blend_method"):
            mat.blend_method = "BLEND"
        if hasattr(mat, "use_backface_culling"):
            mat.use_backface_culling = False
        if mat.name in tagged.get("opaque", []):
            tagged["opaque"] = [n for n in tagged["opaque"] if n != mat.name]
        if mat.name not in tagged.get("keep_blend", []):
            tagged.setdefault("keep_blend", []).append(mat.name)
        restored.append(mat.name)
        print("MATERIAL KEEP BLEND (opacity)", mat.name)
    tagged["opacity_restored"] = restored
    return tagged



def export_rocketbox_glb(path: str) -> None:
    """Export skinned GLB without re-applying object transforms.

    export_apply=True on the shared helper was writing centimetre accessors
    even after the official 0.01 FBX scale had been baked in the scene.
    """
    import os
    bpy.ops.object.select_all(action="DESELECT")
    has_arm = False
    for obj in bpy.data.objects:
        if obj.type in {"MESH", "ARMATURE"}:
            obj.select_set(True)
            if obj.type == "ARMATURE":
                has_arm = True
                bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        use_selection=True,
        export_animations=False,
        export_yup=True,
        export_apply=False,
        export_skins=True,
        export_texcoords=True,
        export_normals=True,
        export_materials="EXPORT",
        # Bevy's glTF loader rejects more than 64 morph targets. The official
        # facial FBX has 175 official shapekeys; they stay on the retained
        # source FBX and are not packed into the runtime GLB so the desktop
        # viewer can load the file. Rest appearance is unchanged.
        export_morph=False,
        export_morph_normal=False,
        export_morph_animation=False,
    )
    print("EXPORTED GLB", path, "bytes", os.path.getsize(path) if os.path.isfile(path) else 0)


def main() -> None:
    args = parse_args()
    source = os.path.abspath(args.get("source") or args.get("in") or "")
    out = os.path.abspath(args.get("out") or "")
    report_path = args.get("report") or ""
    if not source or not out:
        raise SystemExit(
            "usage: --source FILE.fbx --out FILE.glb [--report FILE.json] [--textures DIR]"
        )
    source_path = Path(source)
    out_path = Path(out)
    refuse_protected(out_path)
    if not source_path.is_file():
        raise SystemExit(f"source missing: {source_path}")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    if not report_path:
        report_path = str(out_path.with_suffix(".report.json"))
    report_path = os.path.abspath(report_path)
    refuse_protected(Path(report_path))

    tex_arg = args.get("textures") or ""
    texture_dir = Path(os.path.abspath(tex_arg)) if tex_arg else default_texture_dir(source_path)

    kind = import_source(str(source_path))
    tex_map = remap_official_textures(texture_dir)
    if tex_map["missing"]:
        raise SystemExit(f"official textures failed to remap: {tex_map['missing']}")
    # Confirm at least the color maps actually loaded pixels.
    loaded = [v for v in tex_map["found"].values() if v.get("size") and v["size"][0] > 0]
    if not loaded:
        raise SystemExit("textures remapped but images have zero size; refusing empty export")
    scale_images(1024)
    metal = fix_max_materials()
    rig = next((o for o in bpy.data.objects if o.type == "ARMATURE"), None)
    if rig is None:
        raise SystemExit("expected an armature in the official Rocketbox FBX")
    apply = bake_official_world_to_metres(rig)
    renamed = []
    for mat in bpy.data.materials:
        if "opacity" in mat.name.lower() and "hair" not in mat.name.lower():
            new_name = mat.name + "_hair"
            print("TEMP RENAME FOR BLEND", mat.name, "->", new_name)
            renamed.append((new_name, mat.name))
            mat.name = new_name
    tagged = tag_opaque_materials()
    for new_name, old_name in renamed:
        mat = bpy.data.materials.get(new_name)
        if mat is not None:
            mat.name = old_name
            print("RESTORE NAME", new_name, "->", old_name)
    tagged = keep_opacity_blend(tagged)
    tagged["opacity_renames"] = [{"temp": a, "restored": b} for a, b in renamed]
    scene = inspect_scene()
    export_rocketbox_glb(str(out_path))
    glb = inspect_glb(str(out_path))

    manual = []
    if not scene["armatures"]:
        manual.append("No armature in the imported scene; the GLB may be unskinned.")
    if not scene["canonical_bones_present"].get("upperarm_l"):
        manual.append(
            "Canonical game_engine bone 'upperarm_l' was not found after import "
            "(expected official 'Bip01 L UpperArm'; aliases are applied in character-core)."
        )
    if glb.get("image_count", 0) == 0:
        manual.append("Converted GLB has no embedded images; textures may be missing.")
    if not any(m.get("has_baseColorTexture") for m in glb.get("materials") or []):
        manual.append("No baseColorTexture on materials; albedo may be missing.")

    import json
    from datetime import datetime, timezone

    report = {
        "command": "export_rocketbox_glb.py",
        "source_path": str(source_path),
        "source_type": kind,
        "source_bytes": source_path.stat().st_size,
        "official_avatar": "Male_Adult_04",
        "official_path": "Assets/Avatars/Adults/Male_Adult_04",
        "license": "MIT",
        "copyright": "Copyright (c) 2020 Microsoft",
        "official_repo": "https://github.com/microsoft/Microsoft-Rocketbox",
        "output_path": str(out_path),
        "output_bytes": out_path.stat().st_size if out_path.is_file() else 0,
        "blender": bpy.app.version_string,
        "converted_at": datetime.now(timezone.utc).isoformat(),
        "textures": tex_map,
        "material_fix": tagged,
        "max_material_fix": metal,
        "applied_transforms": apply,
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
            "One-way conversion of official Microsoft Rocketbox Male_Adult_04 (MIT).",
            "Source is the official facial FBX (same 80-bone Bip01 rig and rest mesh as the base FBX). Official shapekeys (175) are retained on the source FBX but omitted from the runtime GLB because Bevy's glTF loader allows at most 64 morph targets. No bones, morphs, or textures were invented.",
            "Official TGA textures stay in the gitignored cache; they were remapped from the 3ds Max temp paths embedded in the FBX and scaled to a 1024px max edge for a reasonably sized GLB.",
            "Official m006_opacity keeps alpha blend (hair/cards). Body and head maps are treated as opaque.",
            "The official bind is an A-pose. That is the honest rest, not a conversion failure.",
            "Official 3ds Max FBX materials arrived with Metallic=1.0; Metallic was set to 0 so the official color maps show as albedo (same class of fix as FixRocketboxMaxImport). Official object scale 0.01 and mesh locals were baked so the runtime GLB is in metres with feet on the ground.",
            "Never overwrites Vita, MPFB2, or Rain samples, sources, or derived files.",
        ],
    }
    Path(report_path).parent.mkdir(parents=True, exist_ok=True)
    with open(report_path, "w", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    print("REPORT", report_path)
    if manual:
        print("MANUAL FIX BOUNDARY:")
        for line in manual:
            print(" -", line)
    print("EXPORTED GLB", out_path, "bytes", report["output_bytes"])
    print("CONVERT OK")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
