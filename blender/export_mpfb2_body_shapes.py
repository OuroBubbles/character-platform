#!/usr/bin/env python3
"""One-way Blender/MPFB2 pipeline: derived adult body with real body-shape keys.

This does NOT edit data/samples/MPFB2-Adult.glb. That accepted export had
shapekeys baked (0 morph targets). This script recreates the same official
CC0 phenotype (same MPFB macros as the license file) and keeps named body
shape keys sampled from official MPFB2 macros and MakeHuman targets.

Run from the character-platform repo (see blender/README.md):

  export BLENDER_USER_RESOURCES=/workspace/character-platform/tools/blender-userdata
  /workspace/tools/blender/blender --background --python \\
    blender/export_mpfb2_body_shapes.py -- \\
    --mpfb-zip tools/blender-cache/mpfb2-latest.zip \\
    --assets tools/blender-cache/makehuman_system_assets_cc0 \\
    --out data/generated/MPFB2-Adult-body-shapes.glb
"""
from __future__ import annotations

import importlib
import json
import os
import sys
import traceback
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


def evaluated_coords(obj: bpy.types.Object):
    """Shapekey-applied coords on the full basemesh (mask modifiers muted)."""
    muted = []
    for mod in obj.modifiers:
        if mod.type == "MASK" and getattr(mod, "show_viewport", False):
            mod.show_viewport = False
            muted.append(mod)
    bpy.context.view_layer.update()
    deps = bpy.context.evaluated_depsgraph_get()
    ev = obj.evaluated_get(deps)
    coords = [v.co.copy() for v in ev.data.vertices]
    for mod in muted:
        mod.show_viewport = True
    return coords


def max_delta(a, b) -> float:
    md = 0.0
    for x, y in zip(a, b):
        d = (x - y).length
        if d > md:
            md = d
    return md


def set_macros(HumanObjectProperties, TargetService, human, values: dict) -> None:
    for key, val in values.items():
        if key == "race":
            for rk, rv in val.items():
                HumanObjectProperties.set_value(rk, rv, entity_reference=human)
        else:
            HumanObjectProperties.set_value(key, val, entity_reference=human)
    TargetService.reapply_macro_details(human)
    bpy.context.view_layer.update()


def restore_default_macros(HumanObjectProperties, TargetService, human) -> None:
    set_macros(HumanObjectProperties, TargetService, human, DEFAULT_MACROS)


def delete_non_body_verts_keep_shapekeys(obj: bpy.types.Object) -> None:
    """Drop helper/joint verts via the official 'body' group, preserving shapekeys.

    Edit-mode delete is used (not bmesh.to_mesh) so shape keys stay in sync.
    """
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
    n1 = len(obj.data.vertices)
    sk = obj.data.shape_keys
    sk_n = len(sk.key_blocks) if sk else 0
    sk_verts = len(sk.key_blocks[0].data) if sk and sk.key_blocks else 0
    print("body verts after helper delete", n1, "shapekeys", sk_n, "sk_verts", sk_verts)
    if sk and sk_verts != n1:
        raise RuntimeError(f"shapekey vert count {sk_verts} != mesh {n1}")



def tag_opaque_materials():
    """Disconnect Principled BSDF Alpha on maps that are effectively opaque.

    MPFB2 GAMEENGINE materials link Image Texture Alpha even for RGB-only skin.
    The glTF exporter then writes alphaMode=BLEND and doubleSided=true, which
    shows interior meshes through the body. Lashes, brows, and teeth keep blend.
    """
    keep_blend_tokens = ("lash", "brow", "teeth", "hair", "eyebrow", "eyelash")
    for mat in bpy.data.materials:
        if not mat.use_nodes or not mat.node_tree:
            continue
        nt = mat.node_tree
        bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf is None or "Alpha" not in bsdf.inputs:
            continue
        name = mat.name.lower()
        if any(tok in name for tok in keep_blend_tokens):
            print("MATERIAL KEEP BLEND", mat.name)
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


def add_named_shapekey(obj, name: str, coords) -> None:
    n = len(obj.data.vertices)
    if len(coords) != n:
        raise RuntimeError(f"{name}: coords {len(coords)} != verts {n}")
    if obj.data.shape_keys is None:
        obj.shape_key_add(name="Basis", from_mix=False)
    sk = obj.shape_key_add(name=name, from_mix=False)
    for i, co in enumerate(coords):
        sk.data[i].co = co
    sk.value = 0.0
    sk.slider_min = 0.0
    sk.slider_max = 1.0
    print("added shapekey", name, "verts", n)


def glb_morph_names(path: str) -> list[str]:
    """Read morph target names from a GLB JSON chunk (no extra deps)."""
    with open(path, "rb") as f:
        header = f.read(12)
        if header[:4] != b"glTF":
            return []
        chunk_len = int.from_bytes(f.read(4), "little")
        chunk_type = f.read(4)
        if chunk_type != b"JSON":
            return []
        data = json.loads(f.read(chunk_len))
    names: list[str] = []
    for mesh in data.get("meshes", []):
        extras = mesh.get("extras") or {}
        tn = extras.get("targetNames") or []
        for prim in mesh.get("primitives", []):
            n = len(prim.get("targets") or [])
            if n:
                if tn and len(tn) >= n:
                    names.extend(tn[:n])
                else:
                    pe = (prim.get("extras") or {}).get("targetNames") or []
                    names.extend(pe[:n] if pe else [f"{mesh.get('name','mesh')}[{i}]" for i in range(n)])
                break
    # unique, keep order
    out, seen = [], set()
    for n in names:
        if n not in seen:
            seen.add(n)
            out.append(n)
    return out


def main() -> None:
    args = parse_args()
    zip_path = args.get("mpfb-zip", "")
    assets = args.get("assets", "")
    out = args.get("out", "")
    if not zip_path or not assets or not out:
        raise SystemExit(
            "usage: --mpfb-zip ZIP --assets DIR --out FILE.glb"
        )
    out = os.path.abspath(out)
    assets = os.path.abspath(assets)
    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)

    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete()

    install_mpfb(zip_path)

    HumanService = dynamic_import("mpfb.services.humanservice", "HumanService")
    TargetService = dynamic_import("mpfb.services.targetservice", "TargetService")
    HumanObjectProperties = dynamic_import(
        "mpfb.entities.objectproperties", "HumanObjectProperties"
    )
    LocationService = dynamic_import("mpfb.services.locationservice", "LocationService")

    macro = TargetService.get_default_macro_info_dict()
    macro.update({k: v for k, v in DEFAULT_MACROS.items() if k != "race"})
    macro["race"] = dict(DEFAULT_MACROS["race"])
    print("MACRO:", macro)

    human = HumanService.create_human(macro_detail_dict=macro, scale=0.1)
    print("created", human.name, "verts", len(human.data.vertices))

    rest = evaluated_coords(human)
    print("rest coords", len(rest))

    shapes = []
    # 1) official MPFB macros (delta from the accepted default phenotype)
    macro_shapes = [
        {
            "name": "Weight",
            "kind": "macro",
            "source": "MPFB2 macro 'weight'",
            "rest": 0.56,
            "value": 1.0,
            "description": "Official MPFB2 weight macro at 1.0 (heavy) versus the accepted rest value 0.56. Not a uniform scale.",
        },
        {
            "name": "Cupsize",
            "kind": "macro",
            "source": "MPFB2 macro 'cupsize'",
            "rest": 0.72,
            "value": 1.0,
            "description": "Official MPFB2 cupsize macro at 1.0 versus the accepted rest value 0.72.",
        },
    ]
    for spec in macro_shapes:
        set_macros(
            HumanObjectProperties,
            TargetService,
            human,
            {spec["name"].lower(): spec["value"]},
        )
        coords = evaluated_coords(human)
        md = max_delta(rest, coords)
        spec["max_delta_m"] = round(md, 5)
        spec["coords"] = coords
        print(f"sampled {spec['name']}={spec['value']} max_delta={md:.4f}m")
        if md < 0.005:
            raise RuntimeError(
                f"{spec['name']} max vertex delta {md:.4f}m is too small; refusing to export a fake shape"
            )
        restore_default_macros(HumanObjectProperties, TargetService, human)
        shapes.append(spec)

    # 2) official MakeHuman / MPFB2 modeling targets (CC0, shipped in the addon)
    td = LocationService.get_mpfb_data("targets")
    target_shapes = [
        {
            "name": "TorsoWidth",
            "kind": "target",
            "source": "torso/torso-scale-horiz-incr",
            "rest": 0.0,
            "value": 1.0,
            "description": "Official MakeHuman/MPFB2 target torso/torso-scale-horiz-incr at 1.0 (wider torso). Strong front-silhouette change.",
        },
        {
            "name": "Hips",
            "kind": "target",
            "source": "hip/hip-scale-horiz-incr",
            "rest": 0.0,
            "value": 1.0,
            "description": "Official MakeHuman/MPFB2 target hip/hip-scale-horiz-incr at 1.0.",
        },
        {
            "name": "Stomach",
            "kind": "target",
            "source": "stomach/stomach-tone-decr",
            "rest": 0.0,
            "value": 1.0,
            "description": "Official MakeHuman/MPFB2 target stomach/stomach-tone-decr at 1.0 (softer / fuller abdomen).",
        },
    ]
    for spec in target_shapes:
        path = os.path.join(td, spec["source"] + ".target.gz")
        if not os.path.isfile(path):
            raise FileNotFoundError(path)
        sk = TargetService.load_target(human, path, weight=float(spec["value"]))
        bpy.context.view_layer.update()
        coords = evaluated_coords(human)
        md = max_delta(rest, coords)
        spec["max_delta_m"] = round(md, 5)
        spec["coords"] = coords
        print(f"sampled {spec['name']} from {spec['source']} max_delta={md:.4f}m sk={getattr(sk,'name',sk)}")
        if md < 0.005:
            raise RuntimeError(
                f"{spec['name']} max vertex delta {md:.4f}m is too small; refusing to export a fake shape"
            )
        if hasattr(sk, "value"):
            sk.value = 0.0
        TargetService.set_target_value(human, getattr(sk, "name", spec["source"].split("/")[-1]), 0.0)
        bpy.context.view_layer.update()
        shapes.append(spec)

    restore_default_macros(HumanObjectProperties, TargetService, human)

    # Bake the default macro mix into the basis, then attach named shape keys.
    TargetService.bake_targets(human)
    print("baked default macros into basis, verts", len(human.data.vertices))
    basis = [v.co.copy() for v in human.data.vertices]
    if len(basis) != len(rest):
        raise RuntimeError(f"basis verts {len(basis)} != rest {len(rest)}")
    bake_err = max_delta(basis, rest)
    print("bake vs rest max_delta", round(bake_err, 6))

    for spec in shapes:
        add_named_shapekey(human, spec["name"], spec["coords"])
        del spec["coords"]  # not JSON-serializable; drop before the report

    # Skin + official CC0 system clothes used by the accepted export.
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

    delete_non_body_verts_keep_shapekeys(human)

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
    morphs = glb_morph_names(out)
    print("GLB MORPH NAMES", morphs)
    expected = [s["name"] for s in shapes]
    missing = [n for n in expected if n not in morphs]
    if missing:
        raise SystemExit(f"derived GLB is missing shape keys {missing}; found {morphs}")

    report = {
        "derived_asset": out,
        "bytes": size,
        "source_sample": "data/samples/MPFB2-Adult.glb (untouched; shapekeys were baked in that export)",
        "macros_rest": DEFAULT_MACROS,
        "targets": [
            {k: v for k, v in s.items() if k != "coords"} for s in shapes
        ],
        "exported_morphs": morphs,
        "body_verts": len(human.data.vertices),
        "notes": [
            "External one-way Blender + MPFB2 pipeline. Blender is not embedded in the desktop app.",
            "Shape keys are official MPFB2 macros or official CC0 MakeHuman/MPFB2 targets, sampled against the accepted adult phenotype and stored as 0=rest, 1=named extreme.",
            "Accessories (eyes/teeth/brows/lashes/tongue) are not refit per shape; physics collision proxies are not updated (Stage 3 leftover).",
            "Jaw/lip sealing from the accepted baked export is not replayed here.",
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
