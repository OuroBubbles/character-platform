"""Shared helpers for the external one-way Blender / MPFB2 pipeline.

These functions are imported by headless scripts. Blender is not embedded
in the desktop app.
"""
from __future__ import annotations

import importlib
import json
import os
import sys
from pathlib import Path

import bpy

# Same adult-female macros as data/samples/LICENSE-MPFB2-Adult.txt
DEFAULT_MACROS = {
    "gender": 0.0,
    "age": 0.55,
    "muscle": 0.42,
    "weight": 0.56,
    "proportions": 0.55,
    "height": 0.52,
    "cupsize": 0.72,
    "firmness": 0.42,
    "race": {"asian": 0.0, "caucasian": 1.0, "african": 0.0},
}

KEEP_BLEND_TOKENS = ("lash", "brow", "teeth", "hair", "eyebrow", "eyelash", "high-poly", "highpoly")


def argv_after_double_dash() -> list[str]:
    if "--" in sys.argv:
        return sys.argv[sys.argv.index("--") + 1 :]
    return []


def parse_args() -> dict[str, str]:
    out: dict[str, str] = {}
    args = argv_after_double_dash()
    i = 0
    while i < len(args):
        if args[i].startswith("--") and i + 1 < len(args):
            out[args[i][2:]] = args[i + 1]
            i += 2
        else:
            i += 1
    return out


def dynamic_import(absolute_package_str: str, key: str):
    for amod in sys.modules:
        if amod.endswith(absolute_package_str):
            mpfb_mod = importlib.import_module(amod)
            if not hasattr(mpfb_mod, key):
                raise AttributeError(f"{amod} has no {key}")
            return getattr(mpfb_mod, key)
    raise ValueError(f"No module ending in {absolute_package_str}")


def install_mpfb(zip_path: str) -> None:
    import zipfile

    zip_path = os.path.abspath(zip_path)
    if not os.path.isfile(zip_path):
        raise FileNotFoundError(zip_path)
    ext_root = Path(bpy.utils.user_resource("EXTENSIONS", path="user_default", create=True))
    dest = ext_root / "mpfb"
    if dest.exists():
        print("using existing", dest)
    else:
        with zipfile.ZipFile(zip_path) as zf:
            zf.extractall(ext_root)
        print("extracted MPFB to", dest)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.mpfb")
    print("enabled bl_ext.user_default.mpfb")


def tag_opaque_materials():
    """Disconnect Principled BSDF Alpha on maps that are effectively opaque.

    MPFB2 GAMEENGINE materials link Image Texture Alpha even for RGB-only skin.
    The glTF exporter then writes alphaMode=BLEND and doubleSided=true, which
    shows interior meshes through the body. Lashes, brows, and teeth keep blend.
    """
    tagged = {"opaque": [], "keep_blend": []}
    for mat in bpy.data.materials:
        if not mat.use_nodes or not mat.node_tree:
            continue
        nt = mat.node_tree
        bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf is None or "Alpha" not in bsdf.inputs:
            continue
        name = mat.name.lower()
        keep = any(tok in name for tok in KEEP_BLEND_TOKENS)
        # High-poly eye maps keep a transparent cornea/highlight circle.
        # Forcing them opaque paints a pale disc over the iris.
        if ("eye" in name and "brow" not in name and "lash" not in name):
            keep = True
        if keep:
            print("MATERIAL KEEP BLEND", mat.name)
            tagged["keep_blend"].append(mat.name)
            continue
        alpha_in = bsdf.inputs["Alpha"]
        for link in list(nt.links):
            if link.to_socket == alpha_in:
                nt.links.remove(link)
        if hasattr(mat, "blend_method"):
            mat.blend_method = "OPAQUE"
        if hasattr(mat, "use_backface_culling"):
            mat.use_backface_culling = True
        print("MATERIAL OPAQUE", mat.name)
        tagged["opaque"].append(mat.name)
    return tagged


def scale_images(max_edge: int = 1024) -> None:
    for img in list(bpy.data.images):
        try:
            w, h = img.size
        except Exception:
            continue
        if max(w, h) > max_edge and w and h:
            s = max_edge / max(w, h)
            img.scale(max(1, int(w * s)), max(1, int(h * s)))
            print("scaled", img.name, "->", tuple(img.size))


def export_standardized_glb(path: str, export_morph: bool = True) -> None:
    bpy.ops.object.select_all(action="DESELECT")
    has_arm = False
    for obj in bpy.data.objects:
        if obj.type in {"MESH", "ARMATURE"}:
            obj.select_set(True)
            if obj.type == "ARMATURE":
                has_arm = True
                bpy.context.view_layer.objects.active = obj
    if not has_arm:
        for obj in bpy.data.objects:
            if obj.type == "MESH":
                bpy.context.view_layer.objects.active = obj
                break
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        use_selection=True,
        export_animations=True,
        export_yup=True,
        export_apply=True,
        export_skins=True,
        export_texcoords=True,
        export_normals=True,
        export_materials="EXPORT",
        export_morph=export_morph,
        export_morph_normal=export_morph,
        export_morph_animation=False,
    )
    print("EXPORTED GLB", path, "bytes", os.path.getsize(path) if os.path.isfile(path) else 0)


def inspect_scene() -> dict:
    bones = []
    armatures = []
    for obj in bpy.data.objects:
        if obj.type != "ARMATURE":
            continue
        names = [b.name for b in obj.data.bones]
        armatures.append({"name": obj.name, "bones": names, "bone_count": len(names)})
        bones.extend(names)

    meshes = []
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        mods = [m.type for m in obj.modifiers]
        sk = obj.data.shape_keys
        vg = [g.name for g in obj.vertex_groups]
        mats = [s.material.name if s.material else None for s in obj.material_slots]
        meshes.append({
            "name": obj.name,
            "verts": len(obj.data.vertices),
            "modifiers": mods,
            "skinned": "ARMATURE" in mods or bool(vg),
            "vertex_groups": len(vg),
            "shape_keys": [kb.name for kb in sk.key_blocks] if sk else [],
            "materials": mats,
        })

    materials = []
    for mat in bpy.data.materials:
        blend = getattr(mat, "blend_method", None)
        has_tex = False
        if mat.use_nodes and mat.node_tree:
            has_tex = any(n.type == "TEX_IMAGE" and getattr(n, "image", None) for n in mat.node_tree.nodes)
        materials.append({"name": mat.name, "blend_method": blend, "has_image_texture": has_tex})

    actions = [a.name for a in bpy.data.actions]
    canonical = {
        "upperarm_l": any("upperarm_l" in b.lower() or b.lower() == "upperarm.l" for b in bones),
        "lowerarm_l": any("lowerarm_l" in b.lower() or b.lower() == "lowerarm.l" for b in bones),
        "hand_l": any(b.lower() in {"hand_l", "hand.l"} or b.lower().endswith("hand_l") for b in bones),
        "pelvis_or_hips": any(b.lower() in {"pelvis", "hips", "hip"} or "pelvis" in b.lower() for b in bones),
    }
    return {
        "armatures": armatures,
        "bone_count": len(bones),
        "bone_names": bones,
        "meshes": meshes,
        "materials": materials,
        "actions": actions,
        "canonical_bones_present": canonical,
    }


def inspect_glb(path: str) -> dict:
    with open(path, "rb") as f:
        header = f.read(12)
        if header[:4] != b"glTF":
            return {"error": "not a glb"}
        chunk_len = int.from_bytes(f.read(4), "little")
        chunk_type = f.read(4)
        if chunk_type != b"JSON":
            return {"error": "no json chunk"}
        data = json.loads(f.read(chunk_len))
    mats = []
    for m in data.get("materials") or []:
        pbr = m.get("pbrMetallicRoughness") or {}
        mats.append({
            "name": m.get("name"),
            "alphaMode": m.get("alphaMode", "OPAQUE"),
            "doubleSided": m.get("doubleSided", False),
            "has_baseColorTexture": "baseColorTexture" in pbr,
        })
    morphs = []
    for mesh in data.get("meshes") or []:
        extras = mesh.get("extras") or {}
        tn = extras.get("targetNames") or []
        for prim in mesh.get("primitives") or []:
            n = len(prim.get("targets") or [])
            if n:
                morphs.extend(tn[:n] if tn else [f"{mesh.get('name','mesh')}[{i}]" for i in range(n)])
                break
    skins = data.get("skins") or []
    joints = 0
    if skins:
        joints = len(skins[0].get("joints") or [])
    nodes = data.get("nodes") or []
    bone_names = []
    for skin in skins:
        for ji in skin.get("joints") or []:
            if 0 <= ji < len(nodes):
                bone_names.append(nodes[ji].get("name") or f"node_{ji}")
    return {
        "mesh_count": len(data.get("meshes") or []),
        "material_count": len(mats),
        "materials": mats,
        "skin_count": len(skins),
        "skin_joint_count": joints,
        "skin_joint_names": bone_names,
        "animation_count": len(data.get("animations") or []),
        "animation_names": [a.get("name") for a in (data.get("animations") or [])],
        "morph_names": morphs,
        "image_count": len(data.get("images") or []),
        "texture_count": len(data.get("textures") or []),
    }
