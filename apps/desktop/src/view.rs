//! Stage 1 thin slice: desktop character-asset viewer and one core pose adjust.

use std::f32::consts::PI;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{
    render_stills, RenderConfig, StillJob, P001_CAMERA_EYE, P001_LOOK_AT, VITA_CAMERA_EYE,
    VITA_LOOK_AT,
};
use character_core::{max_world_translation_error, SkeletonPose, Vec3};
use character_import_gltf::import_gltf;
use serde::Serialize;

pub struct ViewRunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
}

#[derive(Serialize)]
struct ViewReport {
    asset: String,
    character: String,
    command: String,
    method: String,
    adjusted_bone: String,
    adjusted_bone_source: String,
    world_axis: [f32; 3],
    angle_deg: f32,
    hand_rest_y: f32,
    hand_adjusted_y: f32,
    hand_dy_m: f32,
    reload_max_world_error_m: f32,
    pose_path: String,
    notes: Vec<String>,
}

fn is_vita_asset(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("vrm"))
        .unwrap_or(false)
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase().contains("vita"))
            .unwrap_or(false)
}

fn orbit_eye(front_eye: Vec3, look: Vec3, yaw_deg: f32) -> Vec3 {
    let rel = front_eye - look;
    let yaw = yaw_deg * PI / 180.0;
    let c = yaw.cos();
    let s = yaw.sin();
    // Y-up orbit of the XZ offset.
    look + Vec3::new(rel.x * c + rel.z * s, rel.y, -rel.x * s + rel.z * c)
}

fn bvec3(v: Vec3) -> bevy::prelude::Vec3 {
    bevy::prelude::Vec3::new(v.x, v.y, v.z)
}

pub fn run(opts: ViewRunOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
    let skeleton = &asset.skeleton;
    let rest = SkeletonPose::rest(skeleton);

    let bone_role = "upperarm_l";
    let bone = skeleton
        .find_by_name(bone_role)
        .context("character has no upperarm_l (source name or humanoid alias)")?;
    let hand = skeleton
        .find_by_name("hand_l")
        .context("character has no hand_l")?;
    // Drop the left arm from a T-pose toward the hip. Vita faces -Z, so
    // character left is world -X; world +Z rotation takes -X toward -Y.
    let axis = Vec3::Z;
    let angle = 80.0_f32.to_radians();
    let adjusted = rest
        .rotate_bone_world(skeleton, bone_role, axis, angle)
        .context("failed to rotate upperarm_l")?;
    let pose_path = opts.out.join("adjusted-pose.json");
    adjusted.save_json(&pose_path)?;
    let reloaded = SkeletonPose::load_json(&pose_path)?.recompute(skeleton);
    let reload_err = max_world_translation_error(&adjusted, &reloaded);
    let hand_rest = rest.worlds[hand.id.index()].translation;
    let hand_adj = adjusted.worlds[hand.id.index()].translation;
    let hand_rel = reloaded.worlds[hand.id.index()].translation;
    eprintln!(
        "view adjust: {} ({}) world-Z {:.0} deg, left hand y {:.3} -> {:.3} m (dy {:.1} cm), reload err {:.6} m",
        bone_role,
        bone.name,
        angle.to_degrees(),
        hand_rest.y,
        hand_adj.y,
        (hand_adj.y - hand_rest.y) * 100.0,
        reload_err
    );
    if (hand_adj.y - hand_rest.y).abs() < 0.10 {
        anyhow::bail!(
            "adjust did not move the left hand enough to judge (dy {:.3} m)",
            hand_adj.y - hand_rest.y
        );
    }
    if reload_err > 1e-5 {
        anyhow::bail!("reloaded pose does not match the adjusted pose, err={reload_err} m");
    }
    rest.save_json(opts.out.join("rest-pose.json"))?;

    let report = ViewReport {
        asset: asset_path.to_string_lossy().into(),
        character: if vita { "Vita".into() } else { "MPFB2".into() },
        command: "view".into(),
        method: "Bevy-free SkeletonPose in character-core: rest locals, one world-space bone rotation applied to upperarm_l local, JSON save/load of the existing SkeletonPose schema, worlds recomputed from locals on reload. Still renderer applies those core locals through the existing GPU skinning path.".into(),
        adjusted_bone: bone_role.into(),
        adjusted_bone_source: bone.name.clone(),
        world_axis: [axis.x, axis.y, axis.z],
        angle_deg: angle.to_degrees(),
        hand_rest_y: hand_rest.y,
        hand_adjusted_y: hand_adj.y,
        hand_dy_m: hand_adj.y - hand_rest.y,
        reload_max_world_error_m: reload_err,
        pose_path: pose_path.to_string_lossy().into(),
        notes: vec![
            "Thin Stage 1 slice of the desktop character-asset viewer/adjuster. No L3 cloth/hair/bust, no new physics solver, no Blender embed.".into(),
            format!(
                "Adjusted {} (source {}) by {:.0}° about world Z so the left arm drops from the rest T-pose. The change is a bone local in the core SkeletonPose, not a render-only hack.",
                bone_role, bone.name, angle.to_degrees()
            ),
            "The adjusted pose is saved as SkeletonPose JSON (existing core schema: locals + worlds). Reload recomputes worlds from locals. The reloaded still should match the adjusted still.".into(),
            "Views: front, three-quarter, side, and back orbit stills of rest, plus front/three-quarter of the adjusted and reloaded poses.".into(),
        ],
    };
    std::fs::write(
        opts.out.join("view-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    let _ = hand_rel;

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let ground_y = asset
            .physics
            .as_ref()
            .map(|p| p.ground_y)
            .unwrap_or(0.0);
        let (front_eye, look, tq_eye) = if vita {
            // Straight front: Vita faces −Z, camera on −Z.
            (
                Vec3::new(0.0, 1.35, -2.40),
                Vec3::new(VITA_LOOK_AT.x, VITA_LOOK_AT.y, VITA_LOOK_AT.z),
                Vec3::new(VITA_CAMERA_EYE.x, VITA_CAMERA_EYE.y, VITA_CAMERA_EYE.z),
            )
        } else {
            (
                Vec3::new(0.0, 1.25, 2.40),
                Vec3::new(P001_LOOK_AT.x, P001_LOOK_AT.y, P001_LOOK_AT.z),
                Vec3::new(P001_CAMERA_EYE.x, P001_CAMERA_EYE.y, P001_CAMERA_EYE.z),
            )
        };
        let side_eye = orbit_eye(front_eye, look, 90.0);
        let back_eye = orbit_eye(front_eye, look, 180.0);
        let job = |name: &str, pose: &SkeletonPose, eye: Vec3| -> StillJob {
            let mut job = StillJob::from_pose(opts.out.join(name), skeleton, pose);
            job.camera_eye = Some(bvec3(eye));
            job.camera_look_at = Some(bvec3(look));
            job
        };
        let jobs = vec![
            job("00-rest-front.png", &rest, front_eye),
            job("01-rest-three-quarter.png", &rest, tq_eye),
            job("02-rest-side.png", &rest, side_eye),
            job("03-rest-back.png", &rest, back_eye),
            job("04-adjusted-front.png", &adjusted, front_eye),
            job("05-adjusted-three-quarter.png", &adjusted, tq_eye),
            job("06-reloaded-front.png", &reloaded, front_eye),
        ];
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
        composite_side_by_side(
            &opts.out.join("00-rest-front.png"),
            &opts.out.join("04-adjusted-front.png"),
            &opts.out.join("07-compare-rest-vs-adjusted.png"),
            "rest",
            "adjusted (left arm dropped)",
        )?;
        composite_side_by_side(
            &opts.out.join("04-adjusted-front.png"),
            &opts.out.join("06-reloaded-front.png"),
            &opts.out.join("08-compare-adjusted-vs-reloaded.png"),
            "adjusted (saved)",
            "reloaded from JSON",
        )?;
        eprintln!("view stills written under {}", opts.out.display());
    }
    Ok(())
}

fn stage_render_asset(asset_path: &Path, out: &Path) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(out)?;
    let ext = asset_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("vrm") {
        let dest = out.join("_scene.glb");
        std::fs::copy(asset_path, &dest)
            .with_context(|| format!("stage {} -> {}", asset_path.display(), dest.display()))?;
        return Ok((out.to_path_buf(), "_scene.glb".into()));
    }
    let asset_dir = asset_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let gltf_file = asset_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    Ok((asset_dir, gltf_file))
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

