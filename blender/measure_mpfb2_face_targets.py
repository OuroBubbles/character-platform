#!/usr/bin/env python3
"""Measure official MPFB2/MakeHuman face/head targets at weight 1.0.

Diagnostic only: does not write a derived GLB. Reuses the same adult
phenotype as export_mpfb2_body_shapes.py. Official targets only.
"""
from __future__ import annotations

import json
import os
import sys
from mathutils import Vector

import bpy

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import export_mpfb2_body_shapes as exp  # noqa: E402


# Official CC0 MakeHuman / MPFB2 2.0.18 modeling targets most likely to
# move sockets, the mouth, or the brow ridge. No expressions, no asym.
CANDIDATE_TARGETS = [
    "head/head-scale-horiz-incr",
    "head/head-scale-horiz-decr",
    "head/head-scale-vert-incr",
    "head/head-scale-vert-decr",
    "head/head-scale-depth-incr",
    "head/head-scale-depth-decr",
    "head/head-trans-up",
    "head/head-trans-down",
    "head/head-trans-forward",
    "head/head-trans-backward",
    "head/head-trans-out",
    "head/head-fat-incr",
    "head/head-fat-decr",
    "head/head-round",
    "head/head-square",
    "head/head-oval",
    "head/head-diamond",
    "head/head-triangular",
    "head/head-rectangular",
    "head/head-invertedtriangular",
    "head/head-age-incr",
    "head/head-angle-out",
    "mouth/mouth-trans-up",
    "mouth/mouth-trans-down",
    "mouth/mouth-trans-forward",
    "mouth/mouth-scale-horiz-incr",
    "mouth/mouth-scale-vert-incr",
    "eyebrows/eyebrows-trans-up",
    "eyebrows/eyebrows-trans-down",
    "eyebrows/eyebrows-trans-forward",
    "eyes/l-eye-trans-out",
    "eyes/r-eye-trans-out",
    "eyes/l-eye-trans-up",
    "eyes/r-eye-trans-up",
    "eyes/l-eye-scale-incr",
    "eyes/r-eye-scale-incr",
    "chin/chin-height-incr",
    "forehead/forehead-scale-vert-incr",
    "forehead/forehead-trans-forward",
    "neck/neck-scale-vert-incr",
]

ACCESSORY_TYPES = [
    ("Eyes", "eyes/high-poly/high-poly.mhclo"),
    ("Teeth", "teeth/teeth_base/teeth_base.mhclo"),
    ("Eyebrows", "eyebrows/eyebrow001/eyebrow001.mhclo"),
    ("Eyelashes", "eyelashes/eyelashes01/eyelashes01.mhclo"),
    ("Tongue", "tongue/tongue01/tongue01.mhclo"),
]

LANDMARK_K = 16


def world_centroid(obj) -> Vector:
    mw = obj.matrix_world
    acc = Vector((0.0, 0.0, 0.0))
    n = len(obj.data.vertices)
    if n == 0:
        return acc
    for v in obj.data.vertices:
        acc += mw @ v.co
    return acc / n


def body_indices(obj) -> list[int]:
    vg = obj.vertex_groups.get("body")
    if vg is None:
        return list(range(len(obj.data.vertices)))
    out = []
    for v in obj.data.vertices:
        try:
            if vg.weight(v.index) > 0.01:
                out.append(v.index)
        except RuntimeError:
            pass
    return out or list(range(len(obj.data.vertices)))


def nearest_indices(coords, pool, point: Vector, k: int) -> list[int]:
    scored = []
    for i in pool:
        d = (coords[i] - point).length
        scored.append((d, i))
    scored.sort()
    return [i for _, i in scored[:k]]


def mean_delta(rest, shaped, idxs) -> dict:
    if not idxs:
        return {"mean_m": 0.0, "max_m": 0.0, "mean_mm": 0.0, "max_mm": 0.0,
                "dxyz_mean_m": [0.0, 0.0, 0.0], "n": 0}
    acc = Vector((0.0, 0.0, 0.0))
    md = 0.0
    for i in idxs:
        d = shaped[i] - rest[i]
        acc += d
        L = d.length
        if L > md:
            md = L
    mean = acc / len(idxs)
    mean_l = mean.length
    return {
        "mean_m": round(mean_l, 6),
        "max_m": round(md, 6),
        "mean_mm": round(mean_l * 1000.0, 3),
        "max_mm": round(md * 1000.0, 3),
        "dxyz_mean_m": [round(mean.x, 6), round(mean.y, 6), round(mean.z, 6)],
        "n": len(idxs),
    }


def accessory_objects():
    found = {}
    # Specific names first. Do not let token "eye" match "eyebrow".
    tokens = [
        ("eyebrows", ("eyebrow001", "eyebrows", "eyebrow")),
        ("eyelashes", ("eyelashes01", "eyelashes", "eyelash")),
        ("eyes", ("high-poly",)),
        ("teeth", ("teeth_base", "teeth")),
        ("tongue", ("tongue01", "tongue")),
    ]
    print("MESH OBJECTS", [obj.name for obj in bpy.data.objects if obj.type == "MESH"])
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        n = obj.name.lower()
        for key, toks in tokens:
            if key in found:
                continue
            if any(t in n for t in toks):
                found[key] = obj
                break
    return found


def main() -> None:
    args = exp.parse_args()
    zip_path = args.get("mpfb-zip", "")
    assets = args.get("assets", "")
    report_path = args.get("out", "/tmp/mpfb2-face-target-measure.json")
    if not zip_path or not assets:
        raise SystemExit("usage: --mpfb-zip ZIP --assets DIR [--out REPORT.json]")
    assets = os.path.abspath(assets)
    report_path = os.path.abspath(report_path)
    os.makedirs(os.path.dirname(report_path) or ".", exist_ok=True)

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

    for atype, rel in ACCESSORY_TYPES:
        path = os.path.join(assets, rel)
        if not os.path.isfile(path):
            print("SKIP missing", atype, path)
            continue
        HumanService.add_mhclo_asset(
            path,
            human,
            asset_type=atype,
            material_type="GAMEENGINE",
            subdiv_levels=0,
            set_up_rigging=False,
            interpolate_weights=False,
            import_subrig=False,
            import_weights=False,
        )
        print("ASSET", atype)

    accs = accessory_objects()
    print("ACCESSORY OBJECTS", {k: v.name for k, v in accs.items()})
    centroids = {k: world_centroid(obj) for k, obj in accs.items()}
    for k, c in centroids.items():
        print(f"  centroid {k}: ({c.x:.4f}, {c.y:.4f}, {c.z:.4f})")

    rest = exp.evaluated_coords(human)
    pool = body_indices(human)
    print("body-group verts", len(pool), "of", len(rest))

    landmarks = {}
    if "eyes" in centroids:
        c = centroids["eyes"]
        # split left / right sockets by X around the eyes centroid
        left_pool = [i for i in pool if rest[i].x >= 0.0]
        right_pool = [i for i in pool if rest[i].x < 0.0]
        # prefer verts near the eyes' Y/Z as well: start from all body verts
        # closest to a slightly left/right offset of the eyes centroid
        left_pt = Vector((abs(c.x) + 0.03 if abs(c.x) < 0.01 else max(c.x, 0.03), c.y, c.z))
        right_pt = Vector((-left_pt.x, c.y, c.z))
        landmarks["left_socket"] = nearest_indices(rest, left_pool or pool, left_pt, LANDMARK_K)
        landmarks["right_socket"] = nearest_indices(rest, right_pool or pool, right_pt, LANDMARK_K)
    if "eyebrows" in centroids:
        landmarks["brow_ridge"] = nearest_indices(rest, pool, centroids["eyebrows"], LANDMARK_K)
    if "teeth" in centroids:
        landmarks["mouth"] = nearest_indices(rest, pool, centroids["teeth"], LANDMARK_K)

    # also a generic "face front" pool: body verts in the upper third, front half
    ys = [rest[i].y for i in pool]
    zs = [rest[i].z for i in pool]
    y_cut = sorted(ys)[int(len(ys) * 0.75)] if ys else 0.0
    z_cut = (min(zs) + max(zs)) * 0.5 if zs else 0.0
    face_pool = [i for i in pool if rest[i].y >= y_cut and rest[i].z >= z_cut]
    print("face front pool", len(face_pool), "y_cut", round(y_cut, 4), "z_cut", round(z_cut, 4))

    def summarize(shaped):
        row = {}
        for name, idxs in landmarks.items():
            row[name] = mean_delta(rest, shaped, idxs)
        # max on face-front body verts
        md = 0.0
        acc = Vector((0.0, 0.0, 0.0))
        n = 0
        for i in face_pool:
            d = shaped[i] - rest[i]
            acc += d
            L = d.length
            if L > md:
                md = L
            n += 1
        mean_l = (acc / n).length if n else 0.0
        row["face_front"] = {
            "mean_m": round(mean_l, 6),
            "max_m": round(md, 6),
            "mean_mm": round(mean_l * 1000.0, 3),
            "max_mm": round(md * 1000.0, 3),
            "n": n,
        }
        # whole-body max (sanity)
        row["body_max_m"] = round(exp.max_delta(rest, shaped), 6)
        row["body_max_mm"] = round(row["body_max_m"] * 1000.0, 3)
        return row

    results = []

    # Baseline: official Weight macro at 1.0 vs rest 0.56, same as body-shapes.
    exp.set_macros(HumanObjectProperties, TargetService, human, {"weight": 1.0})
    shaped = exp.evaluated_coords(human)
    row = {
        "name": "Weight",
        "kind": "macro",
        "source": "MPFB2 macro 'weight'",
        "value": 1.0,
        "rest": 0.56,
        **summarize(shaped),
    }
    print(
        f"MEASURE Weight face_front_max={row['face_front']['max_mm']}mm "
        f"sockets L/R={row.get('left_socket',{}).get('mean_mm')}/"
        f"{row.get('right_socket',{}).get('mean_mm')}mm "
        f"brow={row.get('brow_ridge',{}).get('mean_mm')}mm "
        f"mouth={row.get('mouth',{}).get('mean_mm')}mm"
    )
    results.append(row)
    exp.restore_default_macros(HumanObjectProperties, TargetService, human)

    td = LocationService.get_mpfb_data("targets")
    for rel in CANDIDATE_TARGETS:
        path = os.path.join(td, rel + ".target.gz")
        if not os.path.isfile(path):
            print("MISSING", path)
            results.append({"name": rel, "error": "missing file"})
            continue
        sk = TargetService.load_target(human, path, weight=1.0)
        sk_name = getattr(sk, "name", os.path.basename(rel))
        shaped = exp.evaluated_coords(human)
        row = {
            "name": rel.split("/")[-1],
            "kind": "target",
            "source": rel,
            "value": 1.0,
            "shapekey": sk_name,
            **summarize(shaped),
        }
        print(
            f"MEASURE {row['name']} face_front_max={row['face_front']['max_mm']}mm "
            f"sockets L/R={row.get('left_socket',{}).get('mean_mm')}/"
            f"{row.get('right_socket',{}).get('mean_mm')}mm "
            f"brow={row.get('brow_ridge',{}).get('mean_mm')}mm "
            f"mouth={row.get('mouth',{}).get('mean_mm')}mm "
            f"body_max={row['body_max_mm']}mm"
        )
        results.append(row)
        TargetService.set_target_value(human, sk_name, 0.0, delete_target_on_zero=True)

    # Rank by the smallest of (socket mean, brow mean, mouth mean) so a
    # target that moves all three regions ranks high; also report the
    # max of those three means.
    def region_means(r):
        vals = []
        for k in ("left_socket", "right_socket", "brow_ridge", "mouth"):
            if k in r and isinstance(r[k], dict):
                vals.append(r[k].get("mean_mm", 0.0))
        return vals

    ranked = []
    for r in results:
        vals = region_means(r)
        if not vals:
            continue
        ranked.append({
            "name": r.get("name"),
            "source": r.get("source"),
            "min_region_mean_mm": round(min(vals), 3),
            "max_region_mean_mm": round(max(vals), 3),
            "mean_region_mean_mm": round(sum(vals) / len(vals), 3),
            "face_front_max_mm": r.get("face_front", {}).get("max_mm"),
            "sockets_mm": [r.get("left_socket", {}).get("mean_mm"), r.get("right_socket", {}).get("mean_mm")],
            "brow_mm": r.get("brow_ridge", {}).get("mean_mm"),
            "mouth_mm": r.get("mouth", {}).get("mean_mm"),
        })
    ranked.sort(key=lambda x: (x["min_region_mean_mm"], x["mean_region_mean_mm"]), reverse=True)

    report = {
        "phenotype": exp.DEFAULT_MACROS,
        "mpfb": "2.0.18",
        "weight_official": 1.0,
        "landmarks": {k: v for k, v in landmarks.items()},
        "accessory_centroids_m": {k: [round(c.x, 6), round(c.y, 6), round(c.z, 6)] for k, c in centroids.items()},
        "results": results,
        "ranked_by_min_region_mean_mm": ranked,
        "notes": [
            "Landmarks are the 16 body-group vertices nearest each accessory centroid (left/right sockets split by X).",
            "All listed targets are official MPFB2 2.0.18 / CC0 MakeHuman modeling targets, measured at weight 1.0.",
            "Weight macro is included as the previously-insufficient baseline (~1 mm face motion).",
        ],
    }
    with open(report_path, "w", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    print("REPORT", report_path)
    print("TOP CANDIDATES (min region mean mm):")
    for r in ranked[:12]:
        print(json.dumps(r))
    print("MEASURE OK")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        import traceback
        traceback.print_exc()
        sys.exit(1)
