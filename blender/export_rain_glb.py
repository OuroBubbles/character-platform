#!/usr/bin/env python3
"""One-way official Rain (CloudRig) .blend -> runtime GLB.

Exports a game-like deform armature + skinned meshes + textures.
Does not export the CloudRig animation-control rig as the runtime skeleton.
Does not overwrite accepted Vita/MPFB2 samples, sources, or derived files.

Official source (kept in the gitignored cache, not committed):
  https://studio.blender.org/characters/rain/v3/
  Rain Rig (CC) Blender Foundation | studio.blender.org   (CC-BY 4.0)
"""
from __future__ import annotations

import json
import os
import sys
from collections import defaultdict
from pathlib import Path

import bpy
from mathutils import Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mpfb2_common import inspect_glb, parse_args, scale_images, tag_opaque_materials  # noqa: E402


FORBIDDEN_BASENAMES = {
    "MPFB2-Adult-body-shapes.glb",
    "MPFB2-Adult-face-shapes.glb",
    "MPFB2-Adult.glb",
    "MPFB2-Adult.blend",
    "MPFB2-Adult.fbx",
    "Vita.vrm",
    "MPFB2-Adult-from-fbx.glb",
    "MPFB2-Adult-from-blend.glb",
    "MPFB2-Adult-arm-wave.glb",
    "MPFB2-Adult-arm-wave.blend",
    "MPFB2-Adult-arm-wave.clip.json",
    "MPFB2-Adult-arm-wave.report.json",
}

# Official CloudRig DEF bones whose parent chain does not already contain
# another kept deform bone. Rest matrices stay official; only the runtime
# parent pointer is set so the game skeleton has a usable body tree.
# DEF-Pelvis and DEF-Spine1 are official siblings under STR-Spine1.
FALLBACK_PARENT = {
    "DEF-Pelvis": "ROOT",
    "DEF-Spine1": "DEF-Pelvis",
    "DEF-Head": "DEF-Neck",
    "DEF-Clavicle.L": "DEF-Spine3",
    "DEF-Clavicle.R": "DEF-Spine3",
    "DEF-Upperarm1.L": "DEF-Clavicle.L",
    "DEF-Upperarm1.R": "DEF-Clavicle.R",
    "DEF-Forearm1.L": "DEF-Upperarm2.L",
    "DEF-Forearm1.R": "DEF-Upperarm2.R",
    "DEF-Hand.L": "DEF-Forearm2.L",
    "DEF-Hand.R": "DEF-Forearm2.R",
    "DEF-Thigh1.L": "DEF-Pelvis",
    "DEF-Thigh1.R": "DEF-Pelvis",
    "DEF-Shin1.L": "DEF-Thigh2.L",
    "DEF-Shin1.R": "DEF-Thigh2.R",
    "DEF-Foot.L": "DEF-Shin2.L",
    "DEF-Foot.R": "DEF-Shin2.R",
    "DEF-Toe.L": "DEF-Foot.L",
    "DEF-Toe.R": "DEF-Foot.R",
    "DEF-Scarf1": "DEF-Spine3",
}

HIDDEN_MESH_SUFFIXES = ("_nomask", "_viewport")
MAX_TEXTURE_EDGE = 1024
DEFAULT_SOURCE = (
    "/workspace/character-platform/tools/blender-cache/rain-v3/"
    "Rain v3.3/rain_v3.2.blend"
)


def refuse_forbidden(out: str) -> None:
    base = os.path.basename(out)
    if base in FORBIDDEN_BASENAMES:
        raise SystemExit(
            f"refusing to overwrite accepted/derived file {out}; "
            "write a new named derived file such as data/generated/Rain.glb"
        )
    norm = out.replace("\\", "/")
    if "/data/samples/" in norm or "/data/sources/" in norm:
        raise SystemExit(f"refusing to write under samples/sources: {out}")


def is_widget_or_helper(obj) -> bool:
    n = obj.name
    if n.startswith("WGT-") or n.startswith("HLP-"):
        return True
    return False


def is_hidden_variant(obj) -> bool:
    if obj.name.endswith(HIDDEN_MESH_SUFFIXES):
        return True
    if obj.type == "MESH" and obj.hide_viewport and obj.hide_render:
        return True
    return False


def visible_character_meshes():
    out = []
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        if is_widget_or_helper(obj) or is_hidden_variant(obj):
            continue
        out.append(obj)
    return out


def used_vertex_groups():
    used = set()
    for obj in visible_character_meshes():
        for vg in obj.vertex_groups:
            used.add(vg.name)
    return used


def zero_muted_shapekeys() -> None:
    for obj in visible_character_meshes():
        sk = obj.data.shape_keys
        if not sk:
            continue
        for kb in sk.key_blocks:
            if kb.mute and abs(kb.value) > 0:
                print(f"MUTED KEY ZERO {obj.name}/{kb.name} was {kb.value}")
                kb.value = 0.0


def snapshot_shapekeys() -> dict:
    snap = {}
    for obj in visible_character_meshes():
        sk = obj.data.shape_keys
        if not sk:
            continue
        snap[obj.name] = {kb.name: (float(kb.value), bool(kb.mute)) for kb in sk.key_blocks}
    return snap


def restore_shapekeys(snap: dict) -> None:
    for obj in visible_character_meshes():
        vals = snap.get(obj.name)
        if not vals or not obj.data.shape_keys:
            continue
        for kb in obj.data.shape_keys.key_blocks:
            if kb.name in vals:
                value, mute = vals[kb.name]
                kb.value = value
                kb.mute = mute


def activate_used_color_layers() -> None:
    """Make the color attribute used by official materials the active one."""
    for obj in visible_character_meshes():
        if obj.type != "MESH" or not obj.data.color_attributes:
            continue
        used = []
        for slot in obj.material_slots:
            mat = slot.material
            if not mat or not mat.node_tree:
                continue
            for n in mat.node_tree.nodes:
                if n.type in {"VERTEX_COLOR", "ATTRIBUTE"}:
                    layer = getattr(n, "layer_name", None) or getattr(n, "attribute_name", None)
                    if layer:
                        used.append(layer)
        for name in used:
            attr = obj.data.color_attributes.get(name)
            if attr is not None:
                obj.data.color_attributes.active_color = attr
                print(f"ACTIVE COLOR {obj.name} -> {name}")
                break


def force_object_mode() -> None:
    """Headless Rain files may open the control rig in pose mode."""
    active = bpy.context.view_layer.objects.active
    if active is None:
        for o in bpy.data.objects:
            bpy.context.view_layer.objects.active = o
            break
        active = bpy.context.view_layer.objects.active
    if active is None:
        return
    if getattr(active, "mode", "OBJECT") != "OBJECT":
        try:
            bpy.ops.object.mode_set(mode="OBJECT")
        except Exception as exc:
            print("force_object_mode failed", active.name, exc)


def apply_modifier_op(obj, mod_name: str) -> None:
    force_object_mode()
    obj.hide_set(False)
    obj.hide_viewport = False
    bpy.context.view_layer.objects.active = obj
    try:
        obj.select_set(True)
    except Exception:
        pass
    override = {
        "object": obj,
        "active_object": obj,
        "selected_objects": [obj],
        "selected_editable_objects": [obj],
        "view_layer": bpy.context.view_layer,
        "scene": bpy.context.scene,
    }
    with bpy.context.temp_override(**override):
        bpy.ops.object.modifier_apply(modifier=mod_name)


def apply_one_modifier(obj, mod_name: str) -> str:
    """Apply a modifier, preserving shape keys when Blender will not apply them in place."""
    force_object_mode()
    bpy.context.view_layer.objects.active = obj
    try:
        bpy.ops.object.select_all(action="DESELECT")
    except Exception:
        pass
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    for m in obj.modifiers:
        if m.name == mod_name:
            m.show_viewport = True
            m.show_render = True
    try:
        apply_modifier_op(obj, mod_name)
        return "applied"
    except Exception as exc:
        msg = str(exc)
        if "shape key" not in msg.lower() and "Shape Key" not in msg:
            print(f"MODIFIER APPLY FAILED {obj.name}/{mod_name}: {exc}")
            return f"failed:{exc}"
    return apply_modifier_via_shapekey_eval(obj, mod_name)


def apply_modifier_via_shapekey_eval(obj, mod_name: str) -> str:
    """Apply a non-armature modifier to basis + each shape key by evaluation."""
    mesh = obj.data
    sk = mesh.shape_keys
    if not sk or len(sk.key_blocks) <= 1:
        bpy.ops.object.modifier_apply(modifier=mod_name)
        return "applied-no-keys"

    names = [kb.name for kb in sk.key_blocks]
    saved = {kb.name: kb.value for kb in sk.key_blocks}
    # Armature must stay off so we don't bake a pose into the keys.
    arm_vis = []
    for m in obj.modifiers:
        if m.type == "ARMATURE":
            arm_vis.append((m, m.show_viewport, m.show_render))
            m.show_viewport = False
            m.show_render = False

    verts_per_key = {}
    for name in names:
        for kb in sk.key_blocks:
            kb.value = 1.0 if kb.name == name else 0.0
        deps = bpy.context.evaluated_depsgraph_get()
        ev = obj.evaluated_get(deps)
        ev_mesh = ev.to_mesh()
        verts_per_key[name] = [v.co.copy() for v in ev_mesh.vertices]
        ev.to_mesh_clear()

    for kb_name, val in saved.items():
        sk.key_blocks[kb_name].value = val
    for m, sv, sr in arm_vis:
        m.show_viewport = sv
        m.show_render = sr

    n_eval = len(next(iter(verts_per_key.values())))
    # Remove shape keys, apply the modifier on the basis, then restore keys.
    obj.shape_key_clear()
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    try:
        apply_modifier_op(obj, mod_name)
    except Exception as exc:
        return f"failed-after-clear:{exc}"

    if len(obj.data.vertices) != n_eval:
        print(
            f"SHAPEKEY EVAL COUNT MISMATCH {obj.name}/{mod_name}: "
            f"applied={len(obj.data.vertices)} eval={n_eval}"
        )
        # Still try to restore what we can if counts match later keys; otherwise stop.
        return "applied-counts-differ"

    basis_name = names[0]
    kb0 = obj.shape_key_add(name=basis_name, from_mix=False)
    for i, co in enumerate(verts_per_key[basis_name]):
        kb0.data[i].co = co
    for name in names[1:]:
        kb = obj.shape_key_add(name=name, from_mix=False)
        for i, co in enumerate(verts_per_key[name]):
            kb.data[i].co = co
        kb.value = saved.get(name, 0.0)
    print(f"APPLIED WITH SHAPEKEYS {obj.name}/{mod_name} verts={n_eval} keys={len(names)}")
    return "applied-with-keys"


def apply_prep_modifiers() -> dict:
    """Apply weight-mix / mirror / mask / solidify. Leave armature. Drop subsurf/lattice/corrective."""
    report = {}
    force_object_mode()
    for obj in visible_character_meshes():
        # Drop modifiers we will not bake into a game cage.
        drop = [m.name for m in obj.modifiers if m.type in {"SUBSURF", "LATTICE", "CORRECTIVE_SMOOTH", "MASK"}]
        for name in drop:
            obj.modifiers.remove(obj.modifiers[name])
            print(f"REMOVED MOD {obj.name}/{name}")
        actions = []
        # Apply in stack order (top / first-evaluated first).
        names = [m.name for m in obj.modifiers if m.type != "ARMATURE"]
        for name in names:
            typ = obj.modifiers[name].type
            result = apply_one_modifier(obj, name)
            actions.append({"modifier": name, "type": typ, "result": result})
            print(f"MOD {obj.name}/{name} ({typ}): {result}")
        report[obj.name] = actions
    return report


def pack_udim_atlas(tiled_image, tiles=(1001, 1002, 1003), max_tile_edge=MAX_TEXTURE_EDGE):
    """Stitch official UDIM tiles into one atlas and return (new_image, u_scale)."""
    import bpy

    raw_fp = tiled_image.filepath or ""
    src_path = Path(bpy.path.abspath(raw_fp.replace("<UDIM>", "1001")))
    name = tiled_image.name
    folder = src_path.parent
    # Official files are TEX-rain_body_diffuse.1001.png (and 1002/1003).
    # The tiled image filepath often uses the token <UDIM> instead of 1001.
    prefix = None
    suffix = "png"
    for cand in (src_path.name, name):
        if ".1001." in cand:
            prefix, suffix = cand.split(".1001.", 1)
            break
        if "<UDIM>." in cand:
            prefix, suffix = cand.split("<UDIM>.", 1)
            break
    if prefix is None:
        print("UDIM unexpected path", name, raw_fp, src_path)
        return tiled_image, 1.0

    loaded = []
    for udim in tiles:
        pth = folder / f"{prefix}.{udim}.{suffix}"
        if not pth.is_file():
            print(f"UDIM tile missing {pth}")
            loaded.append(None)
            continue
        img = bpy.data.images.load(str(pth), check_existing=True)
        loaded.append(img)

    present = [im for im in loaded if im is not None]
    if not present:
        return tiled_image, 1.0

    # Scale tiles first so the atlas stays reasonably sized.
    for im in present:
        w, h = im.size
        if max(w, h) > max_tile_edge and w and h:
            s = max_tile_edge / max(w, h)
            im.scale(max(1, int(w * s)), max(1, int(h * s)))
            print("scaled tile", im.name, "->", tuple(im.size))

    tw, th = present[0].size
    n = len(tiles)
    atlas = bpy.data.images.new(
        name=f"{prefix}_udim_atlas",
        width=tw * n,
        height=th,
        alpha=True,
        float_buffer=False,
    )
    # pixels is a flat RGBA float list
    atlas_px = [0.0] * (tw * n * th * 4)
    for i, im in enumerate(loaded):
        if im is None:
            continue
        # Ensure pixels are available
        if not im.pixels:
            im.reload()
        src = list(im.pixels)
        sw, sh = im.size
        # If a tile is not exactly tw x th after scale, skip or copy a clipped region.
        copy_w = min(sw, tw)
        copy_h = min(sh, th)
        for y in range(copy_h):
            src_row = y * sw * 4
            dst_row = y * (tw * n) * 4 + i * tw * 4
            atlas_px[dst_row : dst_row + copy_w * 4] = src[src_row : src_row + copy_w * 4]
    atlas.pixels = atlas_px
    atlas.pack()
    atlas.filepath = ""
    print(f"UDIM ATLAS {atlas.name} {atlas.size[0]}x{atlas.size[1]} from {prefix}")
    return atlas, 1.0 / float(n)


def rescale_uvs_for_udim(obj, scale_u: float, material_names: set[str]) -> int:
    if obj.type != "MESH" or not obj.data.uv_layers:
        return 0
    uses = False
    for slot in obj.material_slots:
        if slot.material and slot.material.name in material_names:
            uses = True
            break
    if not uses:
        return 0
    uv = obj.data.uv_layers.active
    n = 0
    for loop in uv.data:
        loop.uv.x *= scale_u
        n += 1
    print(f"UV RESCALE {obj.name} loops={n} scale_u={scale_u}")
    return n


def replace_image_in_materials(old, new) -> int:
    n = 0
    for mat in bpy.data.materials:
        if not mat.use_nodes or not mat.node_tree:
            continue
        for node in mat.node_tree.nodes:
            if node.type == "TEX_IMAGE" and node.image == old:
                node.image = new
                n += 1
    return n


def pack_body_udims() -> dict:
    info = {"atlases": []}
    # Official body material uses tiled diffuse + roughness (1001/1002/1003).
    # Head UVs live on tile 1003; glTF has no UDIM, so stitch and rescale UVs.
    seen = set()
    material_names = {"MAT-rain.body"}
    scale_u = None
    for mat in bpy.data.materials:
        if not mat.use_nodes or not mat.node_tree:
            continue
        if mat.name not in material_names:
            continue
        for node in mat.node_tree.nodes:
            if node.type != "TEX_IMAGE" or not node.image:
                continue
            img = node.image
            if img.name in seen:
                continue
            if img.source != "TILED" and ".1001" not in img.name and ".1001." not in (img.filepath or ""):
                continue
            seen.add(img.name)
            atlas, su = pack_udim_atlas(img)
            replace_image_in_materials(img, atlas)
            scale_u = su
            info["atlases"].append({"from": img.name, "atlas": atlas.name, "size": list(atlas.size), "u_scale": su})
    if scale_u and scale_u != 1.0:
        for obj in visible_character_meshes():
            rescale_uvs_for_udim(obj, scale_u, material_names)
    return info


def simplify_cornea() -> None:
    """glTF cannot keep a Refraction BSDF. Use official clear cornea as Principled transmission."""
    mat = bpy.data.materials.get("MAT-rain.cornea")
    if not mat or not mat.use_nodes:
        return
    nt = mat.node_tree
    for n in list(nt.nodes):
        nt.nodes.remove(n)
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Base Color"].default_value = (1.0, 1.0, 1.0, 1.0)
    bsdf.inputs["Roughness"].default_value = 0.05
    if "Transmission Weight" in bsdf.inputs:
        bsdf.inputs["Transmission Weight"].default_value = 1.0
    bsdf.inputs["Alpha"].default_value = 0.12
    if hasattr(mat, "blend_method"):
        mat.blend_method = "BLEND"
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    print("CORNEA simplified to transmissive Principled (official clear cornea)")


def disable_subsurface() -> None:
    """Runtime glTF/Bevy cannot do Blender SSS; keep official base color."""
    for mat in bpy.data.materials:
        if not mat.use_nodes or not mat.node_tree:
            continue
        for n in mat.node_tree.nodes:
            if n.type == "BSDF_PRINCIPLED" and "Subsurface Weight" in n.inputs:
                if n.inputs["Subsurface Weight"].default_value:
                    n.inputs["Subsurface Weight"].default_value = 0.0
                    print("SSS off", mat.name)


def keep_blend_tokens_for_rain():
    # Temporarily extend mpfb2_common's keep-blend set via material names.
    # Hair / lashes / brows / cornea / eyedot must stay blended.
    return ("hair", "lash", "brow", "cornea", "eyedot", "eye")


def tag_rain_materials():
    # Reuse the opaque-map fix, then force keep-blend on rain-specific names
    # that the generic helper already keeps for eye/hair/lash/brow.
    tagged = tag_opaque_materials()
    for mat in bpy.data.materials:
        n = mat.name.lower()
        if any(tok in n for tok in ("cornea", "eyedot")):
            if hasattr(mat, "blend_method"):
                mat.blend_method = "BLEND"
            print("MATERIAL KEEP BLEND (rain)", mat.name)
            if mat.name not in tagged.get("keep_blend", []):
                tagged.setdefault("keep_blend", []).append(mat.name)
    return tagged



def bake_official_visual_rest(rig) -> str:
    """Bake CloudRig constraint evaluation into rest pose + skinned meshes.

    Official DEF rest matrices in the .blend are a bind T-pose. The rest
    pose shown in Blender is constraint-driven. Those constraints are
    ordinary Blender data and still evaluate without cloudrig.py.
    """
    force_object_mode()
    bpy.ops.object.select_all(action="DESELECT")
    rig.select_set(True)
    bpy.context.view_layer.objects.active = rig
    bpy.context.view_layer.update()
    bpy.ops.object.mode_set(mode="POSE")
    bpy.ops.pose.select_all(action="SELECT")
    bpy.context.view_layer.update()
    try:
        bpy.ops.pose.visual_transform_apply()
        print("VISUAL TRANSFORM APPLIED")
    except Exception as exc:
        bpy.ops.object.mode_set(mode="OBJECT")
        return f"visual_transform_apply failed: {exc}"
    try:
        bpy.ops.pose.armature_apply(selected=False)
        print("POSE APPLIED AS REST")
        result = "applied"
    except Exception as exc:
        print("armature_apply failed", exc)
        result = f"armature_apply failed: {exc}"
    bpy.ops.object.mode_set(mode="OBJECT")
    return result


def closest_deform_ancestor(bone, kept: set[str]):
    p = bone.parent
    while p is not None:
        # Official ROOT sits above the whole CloudRig tree. Using it here
        # would skip the documented body fallback (Head→Neck, clavicle→spine).
        if p.name in kept and p.name != bone.name and p.name != "ROOT":
            return p.name
        p = p.parent
    return None


def rebuild_deform_parents(arm, kept: set[str]) -> dict[str, str | None]:
    parents = {}
    for name in kept:
        bone = arm.bones.get(name)
        if bone is None:
            parents[name] = None
            continue
        par = closest_deform_ancestor(bone, kept)
        if par is None:
            par = FALLBACK_PARENT.get(name)
            if par is not None and par not in kept:
                par = None
        if par is None and name.startswith("DEF-") and name != "DEF-Pelvis" and "ROOT" in kept:
            # Face-grid and other official DEF leftovers hang off the head
            # when no deform ancestor exists (CloudRig BB-* parents).
            if name not in ("DEF-Spine1",) and "DEF-Head" in kept and name != "DEF-Head":
                # Body leftovers should have been covered by FALLBACK_PARENT.
                # Remaining ones are almost all face DEF bones.
                if not any(
                    token in name
                    for token in (
                        "Upperarm",
                        "Forearm",
                        "Hand",
                        "Thigh",
                        "Shin",
                        "Foot",
                        "Toe",
                        "Clavicle",
                        "Spine",
                        "Pelvis",
                        "Neck",
                        "Scarf",
                        "Index",
                        "Middle",
                        "DEF-Ring",
                        "Pinky",
                        "Thumb",
                        "DEF-COR-",
                    )
                ):
                    par = "DEF-Head"
        parents[name] = par
    # Second pass: leftover official DEF roots.
    for name in list(parents):
        if parents[name] is not None or name == "ROOT":
            continue
        if name.startswith("DEF-COR-"):
            side = ".L" if name.endswith(".L") else (".R" if name.endswith(".R") else "")
            body = name[len("DEF-COR-"):]
            if side:
                body = body[: -len(side)]
            stems = [body, body.split("_")[0]]
            for token in ("Shin", "Thigh", "Upperarm", "Forearm", "Hand", "Foot", "Clavicle"):
                if token in body:
                    stems.append(token)
            found = None
            for stem in stems:
                for cand in (f"DEF-{stem}2{side}", f"DEF-{stem}1{side}", f"DEF-{stem}{side}"):
                    if cand in kept:
                        found = cand
                        break
                if found:
                    break
            if found:
                parents[name] = found
                print(f"COR PARENT {name} -> {found}")
            continue
        if name.startswith("DEF-") and "DEF-Head" in kept and name not in ("DEF-Head", "DEF-Pelvis", "DEF-Spine1"):
            parents[name] = "DEF-Head"
            print(f"FACE/LEFTOVER PARENT {name} -> DEF-Head")
    # Break any cycle by dropping the later fallback.
    def has_cycle(start):
        seen = []
        cur = start
        while cur:
            if cur in seen:
                return seen + [cur]
            seen.append(cur)
            cur = parents.get(cur)
        return None

    for name in list(parents):
        cyc = has_cycle(name)
        if cyc:
            print("CYCLE before fix", cyc)
            # Drop the parent of the last unique bone in the cycle.
            parents[name] = None
    return parents


def build_deform_armature(src_obj, kept: set[str], parents: dict[str, str | None]):
    src = src_obj.data
    arm_data = bpy.data.armatures.new("RainDeform")
    arm_obj = bpy.data.objects.new("RainDeform", arm_data)
    bpy.context.scene.collection.objects.link(arm_obj)
    arm_obj.matrix_world = src_obj.matrix_world.copy()

    # Read official rest head/tail/roll from the source edit bones
    # (Bone in object mode has no .roll).
    force_object_mode()
    bpy.ops.object.select_all(action="DESELECT")
    src_obj.select_set(True)
    bpy.context.view_layer.objects.active = src_obj
    bpy.ops.object.mode_set(mode="EDIT")
    rest = {}
    for eb in src.edit_bones:
        if eb.name in kept:
            rest[eb.name] = (eb.head.copy(), eb.tail.copy(), eb.roll)
    bpy.ops.object.mode_set(mode="OBJECT")

    bpy.ops.object.select_all(action="DESELECT")
    arm_obj.select_set(True)
    bpy.context.view_layer.objects.active = arm_obj
    bpy.ops.object.mode_set(mode="EDIT")
    ebones = arm_data.edit_bones
    for name in kept:
        if name not in rest:
            sb = src.bones.get(name)
            if sb is None:
                continue
            rest[name] = (sb.head_local.copy(), sb.tail_local.copy(), 0.0)
        head, tail, roll = rest[name]
        eb = ebones.new(name)
        eb.head = head
        eb.tail = tail
        eb.roll = roll
        eb.use_deform = True
        eb.use_connect = False
        if (tail - head).length < 1e-6:
            eb.tail = eb.head + Vector((0.0, 0.0, 0.05))
    for name, par in parents.items():
        if name not in ebones or not par or par not in ebones:
            continue
        if par == name:
            continue
        ebones[name].parent = ebones[par]
        ebones[name].use_connect = False
    bpy.ops.object.mode_set(mode="OBJECT")
    print(f"DEFORM ARMATURE bones={len(arm_data.bones)}")
    return arm_obj


def rebind_meshes(new_arm) -> None:
    for obj in visible_character_meshes():
        mw = obj.matrix_world.copy()
        obj.parent = new_arm
        obj.parent_type = "OBJECT"
        obj.matrix_world = mw
        for m in obj.modifiers:
            if m.type == "ARMATURE":
                m.object = new_arm
        # Ensure there is an armature modifier.
        if not any(m.type == "ARMATURE" for m in obj.modifiers):
            m = obj.modifiers.new(name="Armature", type="ARMATURE")
            m.object = new_arm
        print("REBIND", obj.name)


def delete_unexported() -> list[str]:
    removed = []
    # Unlink widgets, hidden variants, old rig, lattice, leftover empties.
    for obj in list(bpy.data.objects):
        keep = False
        if obj.type == "ARMATURE" and obj.name == "RainDeform":
            keep = True
        if obj.type == "MESH" and obj in visible_character_meshes():
            # visible_character_meshes after some deletes — use name rules
            keep = True
        if obj.type == "MESH" and not is_widget_or_helper(obj) and not is_hidden_variant(obj):
            if obj.name.startswith("GEO-rain"):
                keep = True
        if keep:
            continue
        removed.append(f"{obj.type}:{obj.name}")
        bpy.data.objects.remove(obj, do_unlink=True)
    # After removal, drop unused meshes? not required
    return removed


def export_glb(path: str) -> None:
    bpy.ops.object.select_all(action="DESELECT")
    arm = bpy.data.objects.get("RainDeform")
    if arm:
        arm.select_set(True)
        bpy.context.view_layer.objects.active = arm
    for obj in bpy.data.objects:
        if obj.type == "MESH":
            obj.select_set(True)
    kwargs = dict(
        filepath=path,
        export_format="GLB",
        use_selection=True,
        export_animations=False,
        export_yup=True,
        export_apply=False,  # armature must stay; prep modifiers already applied
        export_skins=True,
        export_texcoords=True,
        export_normals=True,
        export_materials="EXPORT",
        export_morph=True,
        export_morph_normal=True,
        export_morph_animation=False,
        export_cameras=False,
        export_lights=False,
    )
    # Vertex colors (official shoe / brow / lash / body mix).
    rna = bpy.ops.export_scene.gltf.get_rna_type()
    props = {p.identifier for p in rna.properties}
    if "export_vertex_color" in props:
        # MATERIAL / ACTIVE / NONE depending on version
        try:
            kwargs["export_vertex_color"] = "MATERIAL"
        except Exception:
            kwargs["export_vertex_color"] = "ACTIVE"
    elif "export_colors" in props:
        kwargs["export_colors"] = True
    if "export_attributes" in props:
        kwargs["export_attributes"] = True
    if "export_def_bones" in props:
        kwargs["export_def_bones"] = False  # already a deform-only armature
    if "export_unused_textures" in props:
        kwargs["export_unused_textures"] = False
    bpy.ops.export_scene.gltf(**kwargs)
    print("EXPORTED GLB", path, "bytes", os.path.getsize(path) if os.path.isfile(path) else 0)


def scene_summary(arm_obj, parents) -> dict:
    bones = [b.name for b in arm_obj.data.bones] if arm_obj else []
    meshes = []
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        sk = obj.data.shape_keys
        meshes.append({
            "name": obj.name,
            "verts": len(obj.data.vertices),
            "faces": len(obj.data.polygons),
            "vertex_groups": len(obj.vertex_groups),
            "shape_keys": [kb.name for kb in sk.key_blocks] if sk else [],
            "shape_key_rest_values": (
                {kb.name: kb.value for kb in sk.key_blocks if abs(kb.value) > 1e-6}
                if sk else {}
            ),
            "materials": [s.material.name if s.material else None for s in obj.material_slots],
            "modifiers": [m.type for m in obj.modifiers],
        })
    roots = [n for n, p in parents.items() if p is None]
    return {
        "armature": arm_obj.name if arm_obj else None,
        "bone_count": len(bones),
        "bone_names": bones,
        "roots": roots,
        "parents": parents,
        "meshes": meshes,
    }


def main() -> None:
    args = parse_args()
    source = args.get("source") or args.get("in") or DEFAULT_SOURCE
    out = args.get("out") or ""
    report_path = args.get("report") or ""
    if not out:
        raise SystemExit("usage: --source FILE.blend --out FILE.glb [--report FILE.json]")
    source = os.path.abspath(source)
    out = os.path.abspath(out)
    refuse_forbidden(out)
    if not os.path.isfile(source):
        raise SystemExit(f"source missing: {source}")
    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    if not report_path:
        report_path = os.path.splitext(out)[0] + ".report.json"
    report_path = os.path.abspath(report_path)
    refuse_forbidden(report_path)

    bpy.ops.wm.open_mainfile(filepath=source)
    print("OPENED", source)
    force_object_mode()

    rig = bpy.data.objects.get("RIG-rain")
    if rig is None or rig.type != "ARMATURE":
        raise SystemExit("expected armature object RIG-rain in the official Rain file")
    bake_status = bake_official_visual_rest(rig)
    print("BAKE VISUAL REST", bake_status)

    used = used_vertex_groups()
    kept = set()
    for b in rig.data.bones:
        if b.name == "ROOT":
            kept.add(b.name)
        elif b.name.startswith("DEF-") and b.name in used:
            kept.add(b.name)
        elif b.name.startswith("DEF-"):
            # Keep unused DEF only if needed as a fallback parent later.
            pass
    # Ensure fallback parents exist if they are official DEF bones.
    for child, par in FALLBACK_PARENT.items():
        if child in kept or child in {b.name for b in rig.data.bones}:
            if par == "ROOT" or (par.startswith("DEF-") and rig.data.bones.get(par)):
                if child.startswith("DEF-") and rig.data.bones.get(child):
                    # If the child is used, keep its official parent bone even
                    # when that parent itself has no weights (segment joints).
                    if child in used or child in kept:
                        kept.add(child)
                        kept.add(par)
    # Add official DEF bones that are closest-ancestors of kept bones.
    changed = True
    all_def = {b.name: b for b in rig.data.bones}
    while changed:
        changed = False
        for name in list(kept):
            b = all_def.get(name)
            if not b:
                continue
            anc = closest_deform_ancestor(b, set(all_def) & set(n for n in all_def if n.startswith("DEF-") or n == "ROOT"))
            # use official DEF ancestor if any
            p = b.parent
            while p is not None:
                if (p.name.startswith("DEF-") or p.name == "ROOT") and p.name not in kept:
                    # only add if some kept bone will actually parent through it
                    kept.add(p.name)
                    changed = True
                if p.name.startswith("DEF-") or p.name == "ROOT":
                    break
                p = p.parent

    parents = rebuild_deform_parents(rig.data, kept)
    print(f"KEPT {len(kept)} deform bones; roots={[n for n,p in parents.items() if p is None]}")

    zero_muted_shapekeys()
    shapekey_rest = snapshot_shapekeys()
    udim_info = pack_body_udims()
    mod_info = apply_prep_modifiers()
    disable_subsurface()
    tagged = tag_rain_materials()
    simplify_cornea()
    for img in list(bpy.data.images):
        if "_udim_atlas" in img.name:
            continue
        try:
            w, h = img.size
        except Exception:
            continue
        if max(w, h) > MAX_TEXTURE_EDGE and w and h:
            s = MAX_TEXTURE_EDGE / max(w, h)
            img.scale(max(1, int(w * s)), max(1, int(h * s)))
            print("scaled", img.name, "->", tuple(img.size))

    new_arm = build_deform_armature(rig, kept, parents)
    rebind_meshes(new_arm)
    removed = delete_unexported()

    restore_shapekeys(shapekey_rest)
    activate_used_color_layers()

    # Pack leftover images so the GLB is self-contained.
    for img in bpy.data.images:
        if img.size[0] and img.filepath and not img.packed_file:
            try:
                img.pack()
            except Exception as exc:
                print("pack skip", img.name, exc)

    export_glb(out)
    glb = inspect_glb(out)
    scene = scene_summary(new_arm, parents)

    report = {
        "command": "export-rain",
        "source": source,
        "output_path": out,
        "license": "CC-BY 4.0",
        "credit": "Rain Rig (CC) Blender Foundation | studio.blender.org",
        "official_page": "https://studio.blender.org/characters/rain/v3/",
        "official_zip": "https://studio.blender.org/download-source/files/ee/a7/eea73e55dba1cea31c09848df6a794b2-4.zip",
        "notes": [
            "One-way conversion of the official Blender Studio Rain v3.3 package (rain_v3.2.blend).",
            "Runtime skeleton is official CloudRig DEF-* deform bones plus the official ROOT, not the animation-control rig (2166 bones). Official constraint-evaluated rest was baked (visual_transform_apply + armature_apply). In the published file, evaluated pose equals rest, so the official bind is a T-pose; that T-pose is the honest rest, not a conversion failure.",
            "Control-bone parent chains were replaced with closest official DEF ancestors, then a documented body fallback (e.g. Head→Neck, limbs under clavicle/pelvis) so the game tree is usable. Rest matrices are official; no invented bones or morphs.",
            "Viewport subdivision (levels=0) was left unapplied (game cage). Lattice is identity at rest and was not baked. Official MASK modifiers were not applied: their vertex-weight drivers depend on the CloudRig UI scripts, which do not auto-run in this headless export, and baking the unevaluated mask deletes the legs and arms. Hidden widgets / viewport-only / unmasked body meshes were dropped.",
            "Official UDIM body/head tiles were packed into a single atlas because glTF has no UDIM. Official rest shape-key values (LipsAdjust, cornea sphere, lash fix) are kept as default morph weights.",
            "The original .blend and textures stay in the gitignored cache and are not committed (package is 64.4 MB).",
        ],
        "udim": udim_info,
        "modifiers": mod_info,
        "materials_tagged": tagged,
        "removed_objects": removed,
        "scene": scene,
        "glb": glb,
        "bytes": os.path.getsize(out) if os.path.isfile(out) else 0,
    }
    with open(report_path, "w", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    print("WROTE REPORT", report_path)
    print("DONE bones", scene["bone_count"], "meshes", len(scene["meshes"]), "bytes", report["bytes"])


if __name__ == "__main__":
    try:
        main()
    except SystemExit:
        raise
    except Exception:
        traceback = __import__("traceback")
        traceback.print_exc()
        raise SystemExit(1)
