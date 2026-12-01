//! Official Microsoft Rocketbox Male_Adult_04 (MIT) import preview.
//!
//! Loads the derived `data/generated/Rocketbox-Male_Adult_04.glb`.
//! Official capture writes stills under a new folder; the default `--out`
//! is a scratch path so accepted preview folders are not overwritten.
//! PreviewMaterialFix stays on via render_stills.

use std::f32::consts::PI;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{
    render_stills, RenderConfig, StillJob,
};
use character_core::{SkeletonPose, Vec3};
use character_import_gltf::import_gltf;
use serde::Serialize;

pub struct RocketboxViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
}

#[derive(Serialize)]
struct RocketboxViewReport {
    command: String,
    method: String,
    asset: String,
    character: String,
    credit: String,
    license: String,
    official_page: String,
    bone_count: usize,
    mesh_count: usize,
    shots: Vec<String>,
    pose: Option<PoseNote>,
    notes: Vec<String>,
}

#[derive(Serialize)]
struct PoseNote {
    bone_role: String,
    bone_source: String,
    axis: [f32; 3],
    angle_deg: f32,
    hand_rest_y: f32,
    hand_posed_y: f32,
    hand_dy_m: f32,
    included: bool,
    reason: String,
}

fn repo_file(rel: &str) -> PathBuf {
    let cands = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../").join(rel),
        PathBuf::from(rel),
    ];
    for c in cands {
        if c.exists() {
            return c.canonicalize().unwrap_or(c);
        }
    }
    PathBuf::from(rel)
}

pub fn default_rocketbox_asset() -> PathBuf {
    repo_file("data/generated/Rocketbox-Male_Adult_04.glb")
}

fn orbit_eye(front_eye: Vec3, look: Vec3, yaw_deg: f32) -> Vec3 {
    let rel = front_eye - look;
    let yaw = yaw_deg * PI / 180.0;
    let c = yaw.cos();
    let s = yaw.sin();
    look + Vec3::new(rel.x * c + rel.z * s, rel.y, -rel.x * s + rel.z * c)
}

fn bvec3(v: Vec3) -> bevy::prelude::Vec3 {
    bevy::prelude::Vec3::new(v.x, v.y, v.z)
}

fn stage_render_asset(asset_path: &Path, out: &Path) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(out)?;
    let dest = out.join("_scene.glb");
    std::fs::copy(asset_path, &dest)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), dest.display()))?;
    Ok((out.to_path_buf(), "_scene.glb".into()))
}

pub fn run(opts: RocketboxViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or_else(|_| opts.asset.clone());
    anyhow::ensure!(
        asset_path.exists(),
        "Rocketbox runtime missing: {} (run scripts/export-rocketbox.sh)",
        asset_path.display()
    );
    // Hard refuse accepted Vita / MPFB2 / Rain files as the Rocketbox asset.
    let name = asset_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    anyhow::ensure!(
        name != "MPFB2-Adult.glb"
            && name != "Vita.vrm"
            && name != "MPFB2-Adult-body-shapes.glb"
            && name != "MPFB2-Adult-face-shapes.glb"
            && name != "Rain.glb",
        "view-rocketbox refuses to load accepted/derived file {}",
        asset_path.display()
    );

    eprintln!("view-rocketbox: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let skeleton = &asset.skeleton;
    let rest = SkeletonPose::rest(skeleton);
    eprintln!(
        "view-rocketbox: bones={} meshes={}",
        skeleton.bones.len(),
        asset.mesh_names.len()
    );

    // Official Rocketbox adult is about 1.87 m. Front camera starts on +Z
    // and will be flipped after the first stills if the character faces +X.
    let look = Vec3::new(0.0, 0.95, 0.0);
    let front_eye = Vec3::new(0.0, 1.20, 2.60);
    let tq_eye = Vec3::new(1.80, 1.20, 2.40);
    let side_eye = orbit_eye(front_eye, look, 90.0);
    let back_eye = orbit_eye(front_eye, look, 180.0);
    let face_look = Vec3::new(0.0, 1.60, 0.0);
    let face_eye = Vec3::new(0.0, 1.62, 0.70);

    let mut pose_note = None;
    let mut posed: Option<SkeletonPose> = None;
    if let (Some(bone), Some(hand)) = (
        skeleton.find_by_name("upperarm_l"),
        skeleton.find_by_name("hand_l"),
    ) {
        // Official published rest is an A-pose. Try world-Z (same as
        // view/adjust), then the opposite Z, then Y, and keep the first
        // official-bone rotation that actually lifts the left hand.
        let candidates = [
            (Vec3::Z, 70.0_f32, "world-Z"),
            (Vec3::NEG_Z, 70.0_f32, "world-Z"),
            (Vec3::Y, 70.0_f32, "world-Y"),
        ];
        let mut tried = Vec::new();
        let mut chosen: Option<(Vec3, f32, &'static str, SkeletonPose, f32, f32, f32)> = None;
        for (axis, deg, label) in candidates {
            let angle = deg.to_radians();
            if let Some(p) = rest.rotate_bone_world(skeleton, "upperarm_l", axis, angle) {
                let hand_rest_y = rest.worlds[hand.id.index()].translation.y;
                let hand_posed_y = p.worlds[hand.id.index()].translation.y;
                let dy = hand_posed_y - hand_rest_y;
                tried.push(format!("{label} {deg} deg dy {dy:.3}"));
                if dy > 0.08 && dy < 0.80 && chosen.is_none() {
                    chosen = Some((axis, deg, label, p, hand_rest_y, hand_posed_y, dy));
                }
            } else {
                tried.push(format!("{label} {deg} deg rotate_bone_world=None"));
            }
        }
        match chosen {
            Some((axis, deg, label, p, hand_rest_y, hand_posed_y, dy)) => {
                let reason = format!(
                    "left hand rose {:.1} cm; pose stills included for visual check ({})",
                    dy * 100.0,
                    tried.join("; ")
                );
                eprintln!(
                    "view-rocketbox pose: {} ({}) {} {:.0} deg, hand y {:.3} -> {:.3} ({})",
                    "upperarm_l", bone.name, label, deg, hand_rest_y, hand_posed_y, reason
                );
                posed = Some(p);
                pose_note = Some(PoseNote {
                    bone_role: "upperarm_l".into(),
                    bone_source: bone.name.clone(),
                    axis: [axis.x, axis.y, axis.z],
                    angle_deg: deg,
                    hand_rest_y,
                    hand_posed_y,
                    hand_dy_m: dy,
                    included: true,
                    reason,
                });
            }
            None => {
                let reason = format!(
                    "no candidate lifted the left hand enough; pose stills omitted ({})",
                    tried.join("; ")
                );
                eprintln!("view-rocketbox pose: {} ({}) {reason}", "upperarm_l", bone.name);
                pose_note = Some(PoseNote {
                    bone_role: "upperarm_l".into(),
                    bone_source: bone.name.clone(),
                    axis: [0.0, 0.0, 1.0],
                    angle_deg: 70.0,
                    hand_rest_y: rest.worlds[hand.id.index()].translation.y,
                    hand_posed_y: rest.worlds[hand.id.index()].translation.y,
                    hand_dy_m: 0.0,
                    included: false,
                    reason,
                });
            }
        }
    } else {
        eprintln!("view-rocketbox: no upperarm_l/hand_l alias; rest stills only");
    }

    let mut shots: Vec<String> = Vec::new();
    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let ground_y = asset
            .physics
            .as_ref()
            .map(|p| p.ground_y)
            .unwrap_or(0.0);
        let job = |name: &str, pose: &SkeletonPose, eye: Vec3, look_at: Vec3| -> StillJob {
            let mut job = StillJob::from_pose(opts.out.join(name), skeleton, pose);
            job.camera_eye = Some(bvec3(eye));
            job.camera_look_at = Some(bvec3(look_at));
            job
        };
        let mut jobs = vec![
            job("00-rest-front.png", &rest, front_eye, look),
            job("01-rest-three-quarter.png", &rest, tq_eye, look),
            job("02-rest-side.png", &rest, side_eye, look),
            job("03-rest-back.png", &rest, back_eye, look),
            job("04-rest-face.png", &rest, face_eye, face_look),
        ];
        shots = vec![
            "00-rest-front.png".into(),
            "01-rest-three-quarter.png".into(),
            "02-rest-side.png".into(),
            "03-rest-back.png".into(),
            "04-rest-face.png".into(),
        ];
        if let Some(p) = posed.as_ref() {
            jobs.push(job("05-pose-arm-raise-front.png", p, front_eye, look));
            jobs.push(job("06-pose-arm-raise-three-quarter.png", p, tq_eye, look));
            shots.push("05-pose-arm-raise-front.png".into());
            shots.push("06-pose-arm-raise-three-quarter.png".into());
        }
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y,
            look_at: bvec3(look),
            camera_eye: bvec3(tq_eye),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;

        if posed.is_some() {
            composite_side_by_side(
                &opts.out.join("00-rest-front.png"),
                &opts.out.join("05-pose-arm-raise-front.png"),
                &opts.out.join("07-compare-rest-vs-pose.png"),
                "rest",
                "left arm raised (official Bip01 L UpperArm)",
            )?;
            shots.push("07-compare-rest-vs-pose.png".into());
        }
        eprintln!("view-rocketbox stills written under {}", opts.out.display());
    }

    let report = RocketboxViewReport {
        command: "view-rocketbox".into(),
        method: "Bevy render_stills on the derived Rocketbox-Male_Adult_04.glb (official Microsoft Rocketbox adult FBX, one-way GLB). PreviewMaterialFix on. Rest stills plus one simple official-bone pose only when the left hand actually moves. No invented morphs or bones.".into(),
        asset: asset_path.to_string_lossy().into(),
        character: "Male_Adult_04".into(),
        credit: "Copyright (c) 2020 Microsoft".into(),
        license: "MIT".into(),
        official_page: "https://github.com/microsoft/Microsoft-Rocketbox".into(),
        bone_count: skeleton.bones.len(),
        mesh_count: asset.mesh_names.len(),
        shots: shots.clone(),
        pose: pose_note,
        notes: vec![
            "Third character sample. Does not replace Vita or MPFB2.".into(),
            "Runtime skeleton is official DEF-* deform bones, not the CloudRig control rig.".into(),
            "Software-GL softness on official stills is a named leftover, not a fail.".into(),
        ],
    };
    std::fs::write(
        opts.out.join("view-rocketbox-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    let _ = shots;
    Ok(())
}


fn composite_side_by_side(
    left: &Path,
    right: &Path,
    out: &Path,
    left_label: &str,
    right_label: &str,
) -> Result<()> {
    const SCRIPT: &str = r#"
import sys
from PIL import Image, ImageDraw, ImageFont
left_path, right_path, out, left_label, right_label = sys.argv[1:6]
left = Image.open(left_path).convert("RGB")
right = Image.open(right_path).convert("RGB")
h = max(left.height, right.height)
w = left.width + right.width
canvas = Image.new("RGB", (w, h + 36), (28, 30, 36))
canvas.paste(left, (0, 36))
canvas.paste(right, (left.width, 36))
draw = ImageDraw.Draw(canvas)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 18)
except Exception:
    font = ImageFont.load_default()
draw.text((16, 8), left_label, fill=(235, 235, 235), font=font)
draw.text((left.width + 16, 8), right_label, fill=(235, 235, 235), font=font)
canvas.save(out)
"#;
    let status = std::process::Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(left)
        .arg(right)
        .arg(out)
        .arg(left_label)
        .arg(right_label)
        .status()
        .context("python composite")?;
    if !status.success() {
        anyhow::bail!("side-by-side composite failed for {}", out.display());
    }
    Ok(())
}
