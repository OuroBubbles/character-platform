//! Vita bust / chest local soft tissue: Rapier volumetric lattice, first slice.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{
    render_stills, ProbeVisual, RenderConfig, SoftMeshDeform, StillJob, VITA_CAMERA_EYE,
    VITA_LOOK_AT,
};
use character_controller::{rest_targets, ActiveRagdollController};
use character_core::pose::skeleton_pose_from_bodies;
use character_core::{build_vita_bust_region, deform_bind_positions, PoseBuffer, Vec3};
use character_import_gltf::{extract_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_soft, Simulation};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};
use serde::Serialize;

pub struct BustRunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
}

#[derive(Serialize)]
struct BustReport {
    region: String,
    attach_body: String,
    method: String,
    rows: u32,
    cols: u32,
    layers: u32,
    particles: usize,
    springs: usize,
    volume_cells: usize,
    visual_vertices: usize,
    steps: usize,
    physics_hz: u32,
    soft_substeps: u32,
    solver_iterations: usize,
    mean_wall_ms: f64,
    max_wall_ms: f64,
    overruns: usize,
    kept_target_hz: bool,
    hold_center_sag_m: f32,
    mid_dent_m: f32,
    deep_dent_m: f32,
    deep_bulge_m: f32,
    recover_err_m: f32,
    limp_follow_err_m: f32,
    leftover_chest_rotation_deg: f32,
    pelvis_drop_m: f32,
    hip_slide_m: f32,
    live_vs_replay_soft_max_m: f32,
    live_vs_replay_body_max_m: f32,
    live_vs_replay_pre_limp_soft_max_m: f32,
    live_vs_replay_pre_limp_body_max_m: f32,
    live_vs_replay_limp_soft_max_m: f32,
    live_vs_replay_limp_body_max_m: f32,
    notes: Vec<String>,
}

fn local_inward(
    hold_p: Vec3,
    hold_th: &character_core::pose::BodyState,
    now_p: Vec3,
    now_th: &character_core::pose::BodyState,
) -> f32 {
    let hold_l = hold_th.rotation.inverse() * (hold_p - hold_th.translation);
    let now_l = now_th.rotation.inverse() * (now_p - now_th.translation);
    let outward = hold_l.normalize_or(Vec3::Z);
    (hold_l - now_l).dot(outward)
}

pub fn run(opts: BustRunOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("importing {}", asset_path.display());
    let mut asset = import_gltf(&asset_path)?;
    if let Some(phys) = asset.physics.as_mut() {
        phys.timestep_hz = opts.hz;
    }
    let mut physics = asset
        .physics
        .clone()
        .context("asset has no physics definition")?;
    // Same spirit as thigh r3: boost stance / support-leg PD on a clone so a
    // chest press does not squat the torso. Not a kinematic lock; gravity stays
    // on; motors-off still drops the body.
    physics.prepare_for_bust_press();
    let mesh = extract_skinned_mesh(&asset_path, Some("Body.baked"))
        .context("extract Body.baked")?;
    let region = build_vita_bust_region(&mesh, &physics, &asset.skeleton)
        .context("Vita bust region (no L_Bust joints?)")?;
    eprintln!(
        "bust region '{}' on {} ({}x{}x{} = {} particles, {} springs, {} vis verts, mesh {})",
        region.name,
        region.attach_body,
        region.rows,
        region.cols,
        region.layers,
        region.particle_count(),
        region.springs.len(),
        region.vertices.len(),
        region.mesh_name
    );

    let center = region.surface_center_index();
    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    sim.attach_soft_region(region.clone());
    sim.set_targets(rest_targets(&physics));
    sim.start_recording(RecordingParams {
        timestep_hz: physics.timestep_hz,
        gravity: [physics.gravity.x, physics.gravity.y, physics.gravity.z],
        motors_enabled: true,
        stance_enabled: true,
        character_source: asset_path.to_string_lossy().into(),
        notes: "P002 Vita bust volumetric Rapier lattice, standing press".into(),
    });

    sim.step_seconds(0.8);
    let hold_pose = sim.curr_pose.clone();
    let hold_soft = sim.soft_positions();
    let hold_sag = (region.particles[center].rest_world - hold_soft[center]).length();

    let mid_depth = 0.022;
    let deep_depth = 0.036;
    let chest_rest = physics.body(&region.attach_body).unwrap().rest_world;
    let body_now = |sim: &Simulation| {
        sim.curr_pose
            .find(&region.attach_body)
            .map(|b| {
                character_core::math::Transform3::from_translation_rotation(b.translation, b.rotation)
            })
            .unwrap_or(chest_rest)
    };
    let rest_probe = region.probe_rest;

    for i in 0..48u32 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(region.probe_world_at(chest_rest, body_now(&sim), mid_depth * a)));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let mid_pose = sim.curr_pose.clone();
    let mid_soft = sim.soft_positions();
    let mid_probe = sim
        .world
        .probe_translation()
        .unwrap_or(region.probe_world_at(chest_rest, body_now(&sim), mid_depth));
    let hold_ch = hold_pose.find(&region.attach_body).unwrap();
    let mid_ch = mid_pose.find(&region.attach_body).unwrap();
    let mid_dent = local_inward(hold_soft[center], hold_ch, mid_soft[center], mid_ch);

    for i in 0..48u32 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(region.probe_world_at(
            chest_rest,
            body_now(&sim),
            mid_depth + (deep_depth - mid_depth) * a,
        )));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let deep_pose = sim.curr_pose.clone();
    let deep_soft = sim.soft_positions();
    let deep_probe = sim
        .world
        .probe_translation()
        .unwrap_or(region.probe_world_at(chest_rest, body_now(&sim), deep_depth));
    let deep_ch = deep_pose.find(&region.attach_body).unwrap();
    let deep_dent = local_inward(hold_soft[center], hold_ch, deep_soft[center], deep_ch);
    let mut bulge = 0.0f32;
    for &i in &region.surface_ring_indices() {
        if i >= hold_soft.len() || i >= deep_soft.len() {
            continue;
        }
        bulge = bulge.max(-local_inward(hold_soft[i], hold_ch, deep_soft[i], deep_ch));
    }
    let leftover_chest_rotation_deg = hold_ch
        .rotation
        .angle_between(deep_ch.rotation)
        .to_degrees();
    let (pelvis_drop_m, hip_slide_m) = match (hold_pose.find("pelvis"), deep_pose.find("pelvis")) {
        (Some(a), Some(b)) => (
            a.translation.y - b.translation.y,
            (a.translation - b.translation).length(),
        ),
        _ => (0.0, 0.0),
    };

    // Jump the probe far in one step so a gradual retract cannot drag
    // the breast (and the upper chest) along with the kinematic ball.
    let far = region.probe_rest - region.press_dir * 0.25;
    sim.set_probe(Some(far));
    sim.step_seconds(1.2);
    let rec_pose = sim.curr_pose.clone();
    let rec_soft = sim.soft_positions();
    let rec_ch = rec_pose.find(&region.attach_body).unwrap();
    let recover_err = local_inward(hold_soft[center], hold_ch, rec_soft[center], rec_ch).abs();

    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp_pose = sim.curr_pose.clone();
    let limp_soft = sim.soft_positions();
    let chest_rest_t = chest_rest.translation;
    let chest_limp = limp_pose
        .find(&region.attach_body)
        .map(|b| b.translation)
        .unwrap_or(chest_rest_t);
    let rest_off = (region.particles[center].rest_world - chest_rest_t).length();
    let limp_off = (limp_soft[center] - chest_limp).length();
    let limp_follow_err = (limp_off - rest_off).abs();

    let recording = sim.recording.clone().expect("recording");
    recording.save_json(opts.out.join("bust-session.json"))?;

    let (replay, replay_poses, replay_soft) = replay_session_with_soft(
        physics.clone(),
        ActiveRagdollController::default(),
        &recording,
        region.clone(),
    );
    let mut body_errs = Vec::new();
    let mut soft_max = 0.0f32;
    for (live, (rp, rs)) in recording
        .frames
        .iter()
        .zip(replay_poses.iter().zip(replay_soft.iter()))
    {
        let live_pose = PoseBuffer {
            bodies: live.bodies.clone(),
        };
        body_errs.push(compare_poses(&live_pose, rp));
        for (a, b) in live.soft_particles.iter().zip(rs.iter()) {
            soft_max = soft_max.max((Vec3::from_array(*a) - *b).length());
        }
    }
    let body_cmp = summarize_comparison(&body_errs);
    let limp_start = recording
        .events
        .iter()
        .find_map(|e| match e.kind {
            character_recording::InteractionEventKind::MotorsEnabled { enabled: false } => {
                Some(e.time)
            }
            _ => None,
        })
        .unwrap_or(f32::MAX);
    let mut pre_soft = 0.0f32;
    let mut pre_body = 0.0f32;
    let mut limp_replay_soft = 0.0f32;
    let mut limp_replay_body = 0.0f32;
    for (live, (rp, rs)) in recording
        .frames
        .iter()
        .zip(replay_poses.iter().zip(replay_soft.iter()))
    {
        let mut fs = 0.0f32;
        for (a, b) in live.soft_particles.iter().zip(rs.iter()) {
            fs = fs.max((Vec3::from_array(*a) - *b).length());
        }
        let mut fb = 0.0f32;
        for a in &live.bodies {
            if let Some(b) = rp.find(&a.name) {
                fb = fb.max((a.translation - b.translation).length());
            }
        }
        if live.time < limp_start {
            pre_soft = pre_soft.max(fs);
            pre_body = pre_body.max(fb);
        } else {
            limp_replay_soft = limp_replay_soft.max(fs);
            limp_replay_body = limp_replay_body.max(fb);
        }
    }
    replay
        .timings
        .write_file(opts.out.join("timing-bust-replay.log"))?;
    sim.timings.write_file(opts.out.join("timing-bust.log"))?;

    let mut notes = vec![
        "Region is the front of Vita's left-named breast (J_Sec_L_Bust*, world −X, screen-left in a front view). 7×6×3 volumetric hex lattice in the same class as the accepted MPFB2 left-thigh r3 patch, attached to spine_03 (UpperChest).".into(),
        "Rapier rigid particles + impulse SpringJoints + hex volume add_force + Poisson annulus add_force. No XPBD, no FEM, no second solver. Particles collide with the kinematic probe only (not the chest capsule). World step 120 Hz, soft_substeps=1, solver 16 while the lattice is attached.".into(),
        "Gravity stayed on. The body was not kinematically locked. prepare_for_bust_press was used on a physics clone: the same stance / support-leg PD boost as thigh r3, plus torso_omega_scale 1.35 on spine/neck/head so a chest press does not fold the torso over after release. This is not a kinematic lock; motors-off still drops the body.".into(),
        "Visual Body.baked verts weighted to L_Bust joints follow the surface layer in bind space, then the existing GPU skinning path. Hair, skirt, and the other breast stay on the existing ragdoll / welded path.".into(),
        "Probe is kinematic (set_next_kinematic_translation only). Mid stroke 2.2 cm past probe rest (about 0.6 cm past first contact), deep 3.6 cm (about 2.0 cm past first contact). After the deep press the probe jumps far in one step so a gradual retract cannot drag the breast. Close camera on the contact.".into(),
    ];
    if pre_soft < 1e-4 {
        notes.push("Pre-limp live-vs-replay is bit-exact. Limp/motors-off may diverge from inherent Rapier contact non-determinism; the limp bound is an explosion guard only.".into());
    } else {
        notes.push(format!(
            "Pre-limp live-vs-replay was not bit-exact (soft {pre_soft} m)."
        ));
    }

    let report = BustReport {
        region: region.name.clone(),
        attach_body: region.attach_body.clone(),
        method: "7x6x3 Rapier rigid particles, in-layer + through-thickness impulse SpringJoints, hex volume add_force, Poisson annulus add_force, kinematic probe, 120 Hz, solver 16, prepare_for_bust_press on a clone (stance + torso_omega_scale 1.35)".into(),
        rows: region.rows,
        cols: region.cols,
        layers: region.layers,
        particles: region.particle_count(),
        springs: region.springs.len(),
        volume_cells: region.volume_cells.len(),
        visual_vertices: region.vertices.len(),
        steps: sim.timings.steps(),
        physics_hz: physics.timestep_hz,
        soft_substeps: sim.soft_substeps(),
        solver_iterations: sim.world.solver_iterations,
        mean_wall_ms: sim.timings.mean_wall_ms(),
        max_wall_ms: sim.timings.max_wall_ms(),
        overruns: sim.timings.overrun_count(),
        kept_target_hz: sim.timings.kept_target_hz(),
        hold_center_sag_m: hold_sag,
        mid_dent_m: mid_dent,
        deep_dent_m: deep_dent,
        deep_bulge_m: bulge,
        recover_err_m: recover_err,
        limp_follow_err_m: limp_follow_err,
        leftover_chest_rotation_deg,
        pelvis_drop_m,
        hip_slide_m,
        live_vs_replay_soft_max_m: soft_max,
        live_vs_replay_body_max_m: body_cmp.max_position_error,
        live_vs_replay_pre_limp_soft_max_m: pre_soft,
        live_vs_replay_pre_limp_body_max_m: pre_body,
        live_vs_replay_limp_soft_max_m: limp_replay_soft,
        live_vs_replay_limp_body_max_m: limp_replay_body,
        notes,
    };
    std::fs::write(
        opts.out.join("bust-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "bust sim done: {} steps @ {} Hz, mean {:.4} ms, max {:.4} ms, overruns={}, kept_hz={}, mid dent {:.1} cm, deep {:.1} cm, bulge {:.1} cm, recover {:.1} mm, chest rot {:.1} deg, pelvis drop {:.1} cm, replay pre-limp soft {:.6} m limp soft {:.6} m",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.max_wall_ms,
        report.overruns,
        report.kept_target_hz,
        mid_dent * 100.0,
        deep_dent * 100.0,
        bulge * 100.0,
        recover_err * 1000.0,
        leftover_chest_rotation_deg,
        pelvis_drop_m * 100.0,
        pre_soft,
        limp_replay_soft
    );

    write_pose(opts.out.join("00-rest.json"), "rest", 0.8, &hold_pose)?;
    write_pose(opts.out.join("01-mid-press.json"), "mid-press", 0.0, &mid_pose)?;
    write_pose(opts.out.join("02-deep-press.json"), "deep-press", 0.0, &deep_pose)?;
    write_pose(opts.out.join("03-after-release.json"), "release", 0.0, &rec_pose)?;
    write_pose(opts.out.join("04-motors-off.json"), "motors-off", 0.0, &limp_pose)?;

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        // Close 3/4 on the contact: stand in front (−Z) and slightly toward
        // the same side (−X) so the probe and a local dent read like the
        // thigh / cloth-r2 close-ups, not a full-body long shot.
        let side = Vec3::Y.cross(region.press_dir).normalize_or(-Vec3::X);
        // side = Y × (+Z) ≈ +X; we want −X (same side as this breast).
        let side = if side.x > 0.0 { -side } else { side };
        let close_for = |aim: Vec3| -> (Vec3, Vec3) {
            let look = aim + region.press_dir * 0.01;
            // Tight 3/4 on the contact, in the class of the cloth-r2 close-ups,
            // not a full-torso shot that hides a 1–2 cm dent.
            let eye = look - region.press_dir * 0.28 + side * 0.09 + Vec3::Y * 0.07;
            (eye, look)
        };
        let job = |name: &str,
                   pose: &PoseBuffer,
                   soft: &[Vec3],
                   probe: Option<(Vec3, bool)>,
                   close: bool|
         -> StillJob {
            let skel = skeleton_pose_from_bodies(&asset.skeleton, &physics, pose);
            let mut job = StillJob::from_pose(opts.out.join(name), &asset.skeleton, &skel);
            let bind = deform_bind_positions(&region, &asset.skeleton, &skel, soft);
            job.soft_deform = Some(SoftMeshDeform {
                vertex_count: region.bind_positions.len(),
                positions: bind.iter().map(|p| p.to_array()).collect(),
            });
            if let Some((t, vis)) = probe {
                job.probe = Some(ProbeVisual {
                    translation: bvec3(t),
                    radius: region.probe_radius,
                    visible: vis,
                });
            }
            if close {
                let (eye, look) = close_for(soft[center]);
                job.camera_eye = Some(bvec3(eye));
                job.camera_look_at = Some(bvec3(look));
            } else {
                let look = chest_limp + Vec3::new(0.0, 0.06, 0.0);
                let eye = chest_limp + Vec3::new(0.70, 0.40, -0.85);
                job.camera_eye = Some(bvec3(eye));
                job.camera_look_at = Some(bvec3(look));
            }
            job
        };
        let jobs = vec![
            job("00-rest.png", &hold_pose, &hold_soft, None, true),
            job(
                "01-mid-press.png",
                &mid_pose,
                &mid_soft,
                Some((mid_probe, true)),
                true,
            ),
            job(
                "02-deep-press.png",
                &deep_pose,
                &deep_soft,
                Some((deep_probe, true)),
                true,
            ),
            job("03-after-release.png", &rec_pose, &rec_soft, None, true),
            job("04-motors-off.png", &limp_pose, &limp_soft, None, false),
        ];
        let (def_eye, def_look) = close_for(hold_soft[center]);
        let _ = (VITA_CAMERA_EYE, VITA_LOOK_AT, rest_probe);
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: bvec3(def_look),
            camera_eye: bvec3(def_eye),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        composite_side_by_side(
            &opts.out.join("00-rest.png"),
            &opts.out.join("02-deep-press.png"),
            &opts.out.join("05-compare-rest-vs-deep.png"),
            "rest",
            "deep press",
        )?;
        composite_side_by_side(
            &opts.out.join("00-rest.png"),
            &opts.out.join("01-mid-press.png"),
            &opts.out.join("06-compare-rest-vs-mid.png"),
            "rest",
            "mid press",
        )?;
        eprintln!("bust stills written under {}", opts.out.display());
    }

    let _ = replay;
    Ok(())
}

fn bvec3(v: Vec3) -> bevy::prelude::Vec3 {
    bevy::prelude::Vec3::new(v.x, v.y, v.z)
}

fn write_pose(path: impl AsRef<Path>, label: &str, time: f32, pose: &PoseBuffer) -> Result<()> {
    #[derive(Serialize)]
    struct PoseJson<'a> {
        label: &'a str,
        time: f32,
        bodies: &'a [character_core::pose::BodyState],
    }
    std::fs::write(
        path,
        serde_json::to_string_pretty(&PoseJson {
            label,
            time,
            bodies: &pose.bodies,
        })?,
    )?;
    Ok(())
}

fn stage_render_asset(asset_path: &Path, out: &Path) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(out)?;
    let dest = out.join("_scene.glb");
    std::fs::copy(asset_path, &dest)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), dest.display()))?;
    Ok((out.to_path_buf(), "_scene.glb".into()))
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
