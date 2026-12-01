#!/usr/bin/env python3
"""One-way writeback: bake an authored clip JSON onto a *copy* of the official
MPFB2 adult .blend, then export a new derived .blend + GLB + report.

Never overwrites the retained source .blend / .fbx. Blender is an external
headless process, not an embedded runtime.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
from math import isfinite
from pathlib import Path

import bpy
from math import radians

from mathutils import Matrix, Quaternion, Vector

# Reuse the same opaque-tag + standardized GLB export as the other pipeline
# scripts. This file is invoked with the repo `blender/` directory next to it.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from mpfb2_common import export_standardized_glb, tag_opaque_materials  # noqa: E402


# glTF Y-up -> Blender Z-up: p_b = (x, -z, y). C maps blender to gltf.
# C * p_b = (x, z, -y) = p_g, so T_b = C^{-1} * T_g * C.
C_BLENDER_TO_GLTF = Matrix((
    (1.0, 0.0, 0.0, 0.0),
    (0.0, 0.0, 1.0, 0.0),
    (0.0, -1.0, 0.0, 0.0),
    (0.0, 0.0, 0.0, 1.0),
))
C_GLTF_TO_BLENDER = C_BLENDER_TO_GLTF.inverted()
# Official glTF exporter orients Blender bones (Y along the shaft) with an
# extra ±90° X so the glTF node axes differ from pose_bone.matrix. At rest,
# C^{-1} T_g C = pose.matrix @ RotX(-90°); multiply RotX(+90°) to recover
# the armature-space bone matrix. Translation is unchanged.
BONE_AXIS_FROM_GLTF = Matrix.Rotation(radians(90.0), 4, "X")


def quat_gltf_xyzw(xyzw):
    x, y, z, w = xyzw
    return Quaternion((w, x, y, z))


def transform_gltf_to_blender(translation, rotation_xyzw) -> Matrix:
    t = Vector((translation[0], translation[1], translation[2]))
    r = quat_gltf_xyzw(rotation_xyzw)
    tmat = Matrix.Translation(t)
    rmat = r.to_matrix().to_4x4()
    t_gltf = tmat @ rmat
    return (C_GLTF_TO_BLENDER @ t_gltf @ C_BLENDER_TO_GLTF) @ BONE_AXIS_FROM_GLTF


def parse_args(argv):
    p = argparse.ArgumentParser(description="Write an authored clip back into a new .blend/.glb")
    p.add_argument("--source", required=True, help="Retained source .blend (opened read-only)")
    p.add_argument("--clip", required=True, help="Writeback JSON from writeback-clip")
    p.add_argument("--out-blend", required=True)
    p.add_argument("--out-glb", required=True)
    p.add_argument("--report", required=True)
    p.add_argument("--stills-out", default="", help="Optional directory for headless Blender stills")
    p.add_argument("--action-name", default="arm_wave")
    args = p.parse_args(argv)
    return args


def find_armature():
    arms = [o for o in bpy.data.objects if o.type == "ARMATURE"]
    if not arms:
        raise RuntimeError("no armature in the source .blend")
    for o in arms:
        names = {b.name for b in o.data.bones}
        if {"upperarm_l", "lowerarm_l", "hand_l"} <= names:
            return o
    return arms[0]


def disable_autosave():
    prefs = bpy.context.preferences
    try:
        prefs.filepaths.use_auto_save_temporary_files = False
    except Exception:
        pass
    try:
        prefs.filepaths.save_version = 0
    except Exception:
        pass


def reset_pose(arm):
    for pb in arm.pose.bones:
        pb.matrix_basis = Matrix.Identity(4)


def bone_depth(pb):
    d = 0
    p = pb.parent
    while p is not None:
        d += 1
        p = p.parent
    return d


def assign_action(arm, name: str):
    action = bpy.data.actions.new(name=name)
    if arm.animation_data is None:
        arm.animation_data_create()
    ad = arm.animation_data
    ad.action = action
    # Blender 4.4+ layered actions / slots.
    if hasattr(action, "slots"):
        try:
            slot = action.slots.new(id_type="OBJECT", name=arm.name)
            if hasattr(ad, "action_slot"):
                ad.action_slot = slot
        except Exception as exc:
            print("action slot assign skipped:", exc)
    return action


def set_pose_from_frame(arm, frame_worlds: dict, apply_bones=None):
    """Set pose bone armature-space matrices from glTF Y-up world samples.

    Only the animated left-arm chain is written. Applying every bone (spines,
    legs, fingers) after the glTF bone-axis correction over-constrains the
    depsgraph and the hand misses the accepted mid/peak height.
    """
    reset_pose(arm)
    names = list(apply_bones) if apply_bones else [
        n for n in ("upperarm_l", "lowerarm_l", "hand_l") if n in frame_worlds
    ]
    # Parent-to-child, update after each so the next bone composes correctly.
    for name in names:
        w = frame_worlds.get(name)
        pb = arm.pose.bones.get(name)
        if w is None or pb is None:
            continue
        mat_b = transform_gltf_to_blender(w["translation"], w["rotation"])
        desired = arm.matrix_world.inverted() @ mat_b
        pb.rotation_mode = "QUATERNION"
        pb.matrix = desired
        bpy.context.view_layer.update()


def measure_hand(arm):
    pb = arm.pose.bones.get("hand_l")
    if pb is None:
        raise RuntimeError("armature has no hand_l")
    mw = arm.matrix_world @ pb.matrix
    # Blender Z-up: height is Z, which maps to glTF Y.
    loc = mw.to_translation()
    return {"x": loc.x, "y": loc.z, "z": -loc.y, "blender_z": loc.z}


def time_to_frame(t: float, fps: int) -> int:
    return int(round(1 + t * fps))


def keyframe_pose_bones(arm, names, frame: int):
    for name in names:
        pb = arm.pose.bones.get(name)
        if pb is None:
            continue
        pb.rotation_mode = "QUATERNION"
        pb.keyframe_insert(data_path="location", frame=frame)
        pb.keyframe_insert(data_path="rotation_quaternion", frame=frame)
        pb.keyframe_insert(data_path="scale", frame=frame)


def setup_camera_and_light():
    # Character faces -Y in this source; camera sits in front, mid-torso height.
    cam_data = bpy.data.cameras.new("WritebackCam")
    cam_data.lens = 50
    cam = bpy.data.objects.new("WritebackCam", cam_data)
    bpy.context.scene.collection.objects.link(cam)
    cam.location = (0.15, -2.55, 1.15)
    cam.rotation_euler = (1.5708, 0.0, 0.0)  # look along +Y toward origin? 
    # At (0.15, -2.55, 1.15) looking at (0.12, 0.0, 1.05):
    direction = Vector((0.12, 0.0, 1.05)) - Vector(cam.location)
    cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.camera = cam

    light_data = bpy.data.lights.new("WritebackKey", type="SUN")
    light_data.energy = 2.5
    light = bpy.data.objects.new("WritebackKey", light_data)
    bpy.context.scene.collection.objects.link(light)
    light.location = (1.5, -2.0, 3.0)
    light.rotation_euler = (0.7, 0.2, 0.3)

    fill_data = bpy.data.lights.new("WritebackFill", type="SUN")
    fill_data.energy = 0.8
    fill = bpy.data.objects.new("WritebackFill", fill_data)
    bpy.context.scene.collection.objects.link(fill)
    fill.location = (-2.0, -1.0, 2.0)
    fill.rotation_euler = (0.5, -0.4, -0.2)
    return cam


def render_still(path: Path, frame: int):
    scene = bpy.context.scene
    scene.frame_set(frame)
    bpy.context.view_layer.update()
    path.parent.mkdir(parents=True, exist_ok=True)
    scene.render.filepath = str(path)
    scene.render.image_settings.file_format = "PNG"
    scene.render.resolution_x = 1280
    scene.render.resolution_y = 720
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = False
    engine = "BLENDER_EEVEE_NEXT"
    try:
        scene.render.engine = engine
    except Exception:
        scene.render.engine = "BLENDER_WORKBENCH"
        engine = scene.render.engine
    bpy.ops.render.render(write_still=True)
    print("RENDERED", path, "engine", engine, "frame", frame)
    return engine


def main(argv):
    args = parse_args(argv)
    source = Path(args.source).resolve()
    clip_path = Path(args.clip).resolve()
    out_blend = Path(args.out_blend).resolve()
    out_glb = Path(args.out_glb).resolve()
    report_path = Path(args.report).resolve()
    stills_out = Path(args.stills_out).resolve() if args.stills_out else None

    if not source.is_file():
        raise SystemExit(f"source .blend missing: {source}")
    if source == out_blend:
        raise SystemExit("refusing to overwrite the retained source .blend")
    if source.suffix.lower() == ".fbx" or out_blend == source:
        raise SystemExit("refusing to write into a retained source file")

    disable_autosave()
    bpy.ops.wm.open_mainfile(filepath=str(source))
    disable_autosave()

    # Confirm we did not get asked to write the source; record the opened path.
    opened = Path(bpy.data.filepath).resolve() if bpy.data.filepath else source
    if opened == out_blend:
        raise SystemExit("opened path is the output path; abort")

    doc = json.loads(clip_path.read_text())
    fps = int(doc.get("fps") or 60)
    duration = float(doc["duration"])
    mid_t = float(doc["mid_time"])
    peak_t = float(doc["peak_time"])
    action_name = args.action_name or doc.get("clip") or "arm_wave"

    scene = bpy.context.scene
    scene.render.fps = fps
    scene.frame_start = 1
    scene.frame_end = time_to_frame(duration, fps)
    scene.frame_set(1)

    arm = find_armature()
    print("ARMATURE", arm.name, "bones", len(arm.data.bones))
    # Pose position, not rest rest.
    arm.data.pose_position = "POSE"

    keyed = []
    for tr in doc.get("tracks") or []:
        if tr.get("name"):
            keyed.append(tr["name"])
    if "upperarm_l" not in keyed:
        keyed.append("upperarm_l")
    if "lowerarm_l" not in keyed:
        keyed.append("lowerarm_l")

    action = assign_action(arm, action_name)
    print("ACTION", action.name)

    # Bake every frame from the document (dense grid + mid/peak labels).
    measurements = {}
    for fr in doc["frames"]:
        t = float(fr["t"])
        frame = time_to_frame(t, fps)
        worlds = {w["name"]: w for w in fr["worlds"]}
        set_pose_from_frame(arm, worlds)
        keyframe_pose_bones(arm, keyed, frame)
        label = fr.get("label") or ""
        if label in {"rest", "mid", "peak"}:
            measurements[label] = {
                "t": t,
                "frame": frame,
                "hand_l": measure_hand(arm),
            }
            print(
                "MEASURE",
                label,
                "t", t,
                "frame", frame,
                "hand_y", measurements[label]["hand_l"]["y"],
            )

    expected = doc.get("expected") or {}
    peak_y = measurements.get("peak", {}).get("hand_l", {}).get("y")
    rest_y = measurements.get("rest", {}).get("hand_l", {}).get("y")
    if peak_y is None or rest_y is None or not isfinite(peak_y) or not isfinite(rest_y):
        raise SystemExit("failed to measure rest/peak hand height in Blender")
    dy = peak_y - rest_y
    print("BLENDER hand_l y rest", rest_y, "mid", measurements.get("mid", {}).get("hand_l", {}).get("y"), "peak", peak_y, "dy", dy)
    if dy < 0.25:
        raise SystemExit(
            f"written-back peak is not a full raise (dy={dy:.3f} m, peak_y={peak_y:.3f}); refusing to export"
        )
    expected_peak = expected.get("hand_l_peak_y")
    if expected_peak is not None and abs(peak_y - float(expected_peak)) > 0.04:
        print(
            "WARNING peak hand_y", peak_y, "vs expected", expected_peak,
            "(continuing if still a full raise)",
        )

    # Re-evaluate from the baked action at mid/peak (proves the Action carries
    # the motion, not only the just-applied pose).
    def eval_at(t):
        frame = time_to_frame(t, fps)
        scene.frame_set(frame)
        bpy.context.view_layer.update()
        return measure_hand(arm)

    eval_rest = eval_at(0.0)
    eval_mid = eval_at(mid_t)
    eval_peak = eval_at(peak_t)
    print("EVAL action rest", eval_rest, "mid", eval_mid, "peak", eval_peak)
    eval_dy = eval_peak["y"] - eval_rest["y"]
    if eval_dy < 0.25:
        raise SystemExit(
            f"baked Action does not raise the hand (eval dy={eval_dy:.3f} m); refusing to export"
        )

    tag_opaque = tag_opaque_materials()

    out_blend.parent.mkdir(parents=True, exist_ok=True)
    out_glb.parent.mkdir(parents=True, exist_ok=True)
    report_path.parent.mkdir(parents=True, exist_ok=True)

    # Save a *copy* so the opened source path is never the write target.
    bpy.ops.wm.save_as_mainfile(filepath=str(out_blend), copy=True)
    print("WROTE BLEND", out_blend, "bytes", out_blend.stat().st_size)

    export_standardized_glb(str(out_glb), export_morph=False)
    print("WROTE GLB", out_glb, "bytes", out_glb.stat().st_size)

    stills = []
    render_engine = None
    if stills_out is not None:
        # Reopen the derived .blend so stills are proof of the saved file,
        # not only the in-memory Action from the bake session.
        bpy.ops.wm.open_mainfile(filepath=str(out_blend))
        arm = find_armature()
        print("REOPENED derived blend for stills", out_blend, "action",
              arm.animation_data.action.name if arm.animation_data and arm.animation_data.action else None)
        setup_camera_and_light()
        # Reset pose from action before rendering each mark.
        shots = [
            ("blender-00-rest.png", 0.0, "rest t=0.00s (headless Blender, written-back Action)"),
            ("blender-01-mid.png", mid_t, f"mid t={mid_t:.2f}s (headless Blender, written-back Action)"),
            ("blender-02-peak.png", peak_t, f"peak t={peak_t:.2f}s (headless Blender, written-back Action)"),
        ]
        for name, t, _caption in shots:
            frame = time_to_frame(t, fps)
            dest = stills_out / name
            render_engine = render_still(dest, frame)
            stills.append({"name": name, "t": t, "frame": frame, "path": str(dest)})

    report = {
        "clip": action_name,
        "source_blend": str(source),
        "out_blend": str(out_blend),
        "out_glb": str(out_glb),
        "action": action_name,
        "armature": arm.name,
        "fps": fps,
        "frame_start": scene.frame_start,
        "frame_end": scene.frame_end,
        "frame_count": scene.frame_end - scene.frame_start + 1,
        "duration": duration,
        "mid_time": mid_t,
        "peak_time": peak_t,
        "keyed_bones": keyed,
        "bone_names": [b.name for b in arm.data.bones],
        "hand_l": {
            "rest": eval_rest,
            "mid": eval_mid,
            "peak": eval_peak,
            "peak_dy": eval_dy,
        },
        "expected": expected,
        "materials": tag_opaque,
        "stills": stills,
        "render_engine": render_engine,
        "notes": [
            "One-way writeback: the retained source .blend was opened and a new derived file was saved with copy=True.",
            "Pose bones were set from glTF Y-up world samples converted to Blender Z-up, then baked into Action arm_wave.",
            "Headless Blender stills (if any) use EEVEE or Workbench and may not match the desktop PreviewMaterialFix path.",
        ],
    }
    report_path.write_text(json.dumps(report, indent=2) + "\n")
    print("WROTE REPORT", report_path)


if __name__ == "__main__":
    # Blender puts its own args before `--`.
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    main(argv)
