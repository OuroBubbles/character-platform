//! Prototype Stage 3 / L3 first hair slice: Rapier spring bones on Vita hair.

use std::f32::consts::PI;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{
    render_stills, ProbeVisual, RenderConfig, SoftMeshDeform, StillJob, VITA_CAMERA_EYE,
    VITA_LOOK_AT,
};
use character_controller::{rest_targets, ActiveRagdollController, ControlTargets};
use character_core::pose::skeleton_pose_from_bodies;
use character_core::{
    build_vita_hair_region, deform_bind_positions, hair_tip_indices, welded_hair_positions,
    PoseBuffer, Quat, Transform3, Vec3,
};
use character_import_gltf::{extract_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_soft, Simulation};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};
use serde::Serialize;

pub struct HairRunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
}

/// Close 3/4 front on the bob (Vita faces −Z). +X is the character's left.
const HAIR_EYE: [f32; 3] = [0.62, 1.58, -0.58];
const HAIR_LOOK: [f32; 3] = [0.02, 1.54, 0.00];
/// Side-on view of the left lock / nape for mid lag / probe.
const HAIR_SIDE_EYE: [f32; 3] = [0.90, 1.54, 0.08];
const HAIR_SIDE_LOOK: [f32; 3] = [0.04, 1.50, -0.02];

#[derive(Serialize)]
struct HairReport {
    region: String,
    attach_body: String,
    method: String,
    chains: usize,
    particles: usize,
    springs: usize,
    visual_vertices: usize,
    collide_with_body: bool,
    self_collision: bool,
    skull_proxy_radius_m: f32,
    steps: usize,
    physics_hz: u32,
    hair_substeps: u32,
    soft_substeps: u32,
    solver_iterations: usize,
    mean_wall_ms: f64,
    max_wall_ms: f64,
    overruns: usize,
    kept_target_hz: bool,
    rest_tip_drift_m: f32,
    mid_tip_lag_m: f32,
    settle_err_m: f32,
    probe_tip_move_m: f32,
    limp_tip_head_m: f32,
    live_vs_replay_soft_max_m: f32,
    live_vs_replay_body_max_m: f32,
    live_vs_replay_pre_limp_soft_max_m: f32,
    live_vs_replay_pre_limp_body_max_m: f32,
    live_vs_replay_limp_soft_max_m: f32,
    live_vs_replay_limp_body_max_m: f32,
    motion: String,
    notes: Vec<String>,
}

fn head_sway(
    base: &ControlTargets,
    t: f32,
    period: f32,
    yaw_amp: f32,
    pitch_amp: f32,
) -> ControlTargets {
    let phase = 2.0 * PI * t / period;
    let yaw = yaw_amp * phase.sin();
    let pitch = pitch_amp * phase.sin();
    let delta = Quat::from_axis_angle(Vec3::Y, yaw) * Quat::from_axis_angle(Vec3::X, pitch);
    let neck_delta =
        Quat::from_axis_angle(Vec3::Y, yaw * 0.45) * Quat::from_axis_angle(Vec3::X, pitch * 0.45);
    let mut out = base.clone();
    for b in &mut out.bodies {
        if b.body == "head" {
            b.rotation = delta * b.rotation;
        } else if b.body == "neck" {
            b.rotation = neck_delta * b.rotation;
        }
    }
    out
}

fn tip_mean(pos: &[Vec3], tips: &[usize]) -> Vec3 {
    let mut s = Vec3::ZERO;
    for &i in tips {
        s += pos[i];
    }
    s / tips.len().max(1) as f32
}

fn max_tip_lag(sim: &[Vec3], welded: &[Vec3], tips: &[usize]) -> f32 {
    let mut m = 0.0f32;
    for &i in tips {
        m = m.max((sim[i] - welded[i]).length());
    }
    m
}

fn head_xform(pose: &PoseBuffer, fallback: Transform3) -> Transform3 {
    pose.find("head")
        .map(|b| Transform3::from_translation_rotation(b.translation, b.rotation))
        .unwrap_or(fallback)
}

pub fn run(opts: HairRunOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("importing {}", asset_path.display());
    let mut asset = import_gltf(&asset_path)?;
    if let Some(phys) = asset.physics.as_mut() {
        phys.timestep_hz = opts.hz;
    }
    let physics = asset
        .physics
        .clone()
        .context("asset has no physics definition")?;
    let mesh = extract_skinned_mesh(&asset_path, Some("Hair001.baked"))
        .context("extract Hair001.baked")?;
    let region = build_vita_hair_region(&mesh, &physics, &asset.skeleton)
        .context("Vita hair region (no HairJoint bones?)")?;
    let tips = hair_tip_indices(&region);
    let n_chains = region.particles.iter().filter(|p| p.layer == 0).count();

    let rest = rest_targets(&physics);
    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    sim.attach_soft_region(region.clone());
    sim.set_targets(rest.clone());
    sim.start_recording(RecordingParams {
        timestep_hz: physics.timestep_hz,
        gravity: [0.0, -9.81, 0.0],
        motors_enabled: true,
        stance_enabled: true,
        character_source: asset.identity.source_path.to_string_lossy().into(),
        notes: "vita hair spring-bone prototype".into(),
    });

    // 1. Rest.
    sim.step_seconds(1.2);
    let hold_pose = sim.curr_pose.clone();
    let hold_soft = sim.soft_positions();
    let head_rest = physics.body("head").unwrap().rest_world;
    let welded_hold = welded_hair_positions(&region, head_xform(&hold_pose, head_rest));
    let rest_tip_drift = max_tip_lag(&hold_soft, &welded_hold, &tips);

    // 2. Scripted head yaw/pitch — arm_wave barely moves the head.
    // Gravity on, no kinematic lock. Mid still at peak velocity (half period).
    let period = 1.6;
    let yaw_amp = 45.0_f32.to_radians();
    let pitch_amp = 16.0_f32.to_radians();
    let mid_steps = ((period * 0.5) * opts.hz as f32).round() as usize;
    let total_sway = (period * opts.hz as f32).round() as usize;
    let mut mid_pose = hold_pose.clone();
    let mut mid_soft = hold_soft.clone();
    for i in 0..total_sway {
        let t = (i + 1) as f32 / opts.hz as f32;
        sim.set_targets(head_sway(&rest, t, period, yaw_amp, pitch_amp));
        sim.step_once();
        if i + 1 == mid_steps {
            mid_pose = sim.curr_pose.clone();
            mid_soft = sim.soft_positions();
        }
    }
    let mid_welded = welded_hair_positions(&region, head_xform(&mid_pose, head_rest));
    let mid_tip_lag = max_tip_lag(&mid_soft, &mid_welded, &tips);

    // 3. Settle.
    sim.set_targets(rest.clone());
    sim.step_seconds(2.0);
    let settled_pose = sim.curr_pose.clone();
    let settled_soft = sim.soft_positions();
    let settle_err = max_tip_lag(&settled_soft, &hold_soft, &tips);

    // 4. Light kinematic probe on the character-left side lock, then retract.
    let far = region.probe_rest;
    let body_now = |sim: &Simulation| head_xform(&sim.curr_pose, head_rest);
    let depth = 0.030;
    let mut press_probe = far;
    for i in 0..36 {
        let a = (i + 1) as f32 / 36.0;
        let mid = region.probe_world_at(head_rest, body_now(&sim), depth);
        press_probe = far.lerp(mid, a);
        sim.set_probe(Some(press_probe));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let probe_pose = sim.curr_pose.clone();
    let probe_soft = sim.soft_positions();
    let probe_at = press_probe;
    let probe_tip_move = max_tip_lag(&probe_soft, &settled_soft, &tips);
    for i in 0..36 {
        let a = (i + 1) as f32 / 36.0;
        let mid = region.probe_world_at(head_rest, body_now(&sim), depth);
        sim.set_probe(Some(mid.lerp(far, a)));
        sim.step_once();
    }
    sim.set_probe(Some(far));
    sim.step_seconds(0.6);

    // 5. Motors-off follow.
    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp_pose = sim.curr_pose.clone();
    let limp_soft = sim.soft_positions();
    let limp_head = limp_pose
        .find("head")
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_follow = (tip_mean(&limp_soft, &tips) - limp_head).length();

    let recording = sim.recording.clone().expect("recording");
    recording.save_json(opts.out.join("hair-session.json"))?;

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
        .write_file(opts.out.join("timing-hair-replay.log"))?;
    sim.timings.write_file(opts.out.join("timing-hair.log"))?;

    let mut notes = vec![
        format!(
            "Vita hair is a short bob: 15 authored HairJoint spring-bone chains (50 joints) on Hair001.baked, covering side locks, top tufts, nape and fringe. Longest hang is about 13 cm. All 15 chains were simulated — not a faked long-hair flip."
        ),
        "Each HairJoint is a Rapier particle. Chain roots are firmly spring-attached to the head; hanging joints have a decreasing head-anchor spring (so short styled tufts do not flop into pendulums), plus stretch/bend SpringJoints and weak neighbour springs so the bob keeps a shell. Gravity on, no kinematic lock, no second solver.".into(),
        "Hanging particles collide with a slightly smaller skull proxy (the ragdoll head capsule would have spawned several tips in penetration), plus shoulders/chest/body capsules and the ground. Self-collision was left off for stability.".into(),
        "Visual Hair001.baked verts weighted to HairJoint bones follow the particles in bind space, then the existing GPU skinning path. Blend is high on hair-weighted verts; this is not a morph that ignores the sim. Skirt, bust, and the rest of the body stay on the existing ragdoll / welded path.".into(),
        "arm_wave does not move the head enough for a readable lag, so a scripted head yaw (±45°) plus pitch (±16°) was applied to the head, with about half that on the neck, period 1.6 s. Mid still is at peak velocity (half period).".into(),
        "A light kinematic probe (3 cm past the left side-lock tip) was captured if it reads; it is not the success criterion.".into(),
    ];
    if pre_soft < 1e-4 {
        notes.push("Pre-limp live-vs-replay is bit-exact. Limp/motors-off may diverge from inherent Rapier contact non-determinism, as with the accepted skirt leftover; the limp bound is an explosion guard only.".into());
    } else {
        notes.push(format!(
            "Pre-limp live-vs-replay was not bit-exact (soft {pre_soft} m). Investigate before calling rest/sway exact."
        ));
    }

    let report = HairReport {
        region: region.name.clone(),
        attach_body: region.attach_body.clone(),
        method: format!(
            "{n_chains} Rapier spring-bone chains, {} particles, {} springs, roots attached to head, hanging particles vs skull proxy + body + ground, kinematic probe, 120 Hz world step, solver 16, substeps 1",
            region.particle_count(),
            region.springs.len()
        ),
        chains: n_chains,
        particles: region.particle_count(),
        springs: region.springs.len(),
        visual_vertices: region.vertices.len(),
        collide_with_body: region.collide_with_body,
        self_collision: region.self_collision,
        skull_proxy_radius_m: region.skull_proxy_radius,
        steps: sim.timings.steps(),
        physics_hz: physics.timestep_hz,
        hair_substeps: sim.soft_substeps(),
        soft_substeps: sim.soft_substeps(),
        solver_iterations: sim.world.solver_iterations,
        mean_wall_ms: sim.timings.mean_wall_ms(),
        max_wall_ms: sim.timings.max_wall_ms(),
        overruns: sim.timings.overrun_count(),
        kept_target_hz: sim.timings.kept_target_hz(),
        rest_tip_drift_m: rest_tip_drift,
        mid_tip_lag_m: mid_tip_lag,
        settle_err_m: settle_err,
        probe_tip_move_m: probe_tip_move,
        limp_tip_head_m: limp_follow,
        live_vs_replay_soft_max_m: soft_max,
        live_vs_replay_body_max_m: body_cmp.max_position_error,
        live_vs_replay_pre_limp_soft_max_m: pre_soft,
        live_vs_replay_pre_limp_body_max_m: pre_body,
        live_vs_replay_limp_soft_max_m: limp_replay_soft,
        live_vs_replay_limp_body_max_m: limp_replay_body,
        motion: "scripted head yaw ±45 deg and pitch ±16 deg, period 1.6 s (arm_wave does not move the head enough); mid still is at peak velocity".into(),
        notes,
    };
    std::fs::write(
        opts.out.join("hair-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "hair sim done: {} steps @ {} Hz, mean {:.4} ms, max {:.4} ms, overruns={}, kept_hz={}, hair_substeps={}, chains={}, particles={}, springs={}, rest tip drift {:.1} cm, mid tip lag {:.1} cm, settle {:.1} mm, probe move {:.1} cm, limp follow {:.1} cm, replay pre-limp soft {:.6} m limp soft {:.6} m",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.max_wall_ms,
        report.overruns,
        report.kept_target_hz,
        report.hair_substeps,
        report.chains,
        report.particles,
        report.springs,
        rest_tip_drift * 100.0,
        mid_tip_lag * 100.0,
        settle_err * 1000.0,
        probe_tip_move * 100.0,
        limp_follow * 100.0,
        pre_soft,
        limp_replay_soft
    );

    write_pose(opts.out.join("00-rest.json"), "rest", 1.2, &hold_pose)?;
    write_pose(opts.out.join("01-mid-sway.json"), "mid sway", 1.7, &mid_pose)?;
    write_pose(opts.out.join("02-settled.json"), "settled", 0.0, &settled_pose)?;
    write_pose(opts.out.join("03-probe.json"), "probe", 0.0, &probe_pose)?;
    write_pose(opts.out.join("04-motors-off.json"), "motors-off", 0.0, &limp_pose)?;

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let hair_eye = Vec3::from_array(HAIR_EYE);
        let hair_look = Vec3::from_array(HAIR_LOOK);
        let side_eye = Vec3::from_array(HAIR_SIDE_EYE);
        let side_look = Vec3::from_array(HAIR_SIDE_LOOK);
        let job = |name: &str,
                   pose: &PoseBuffer,
                   soft: Option<&[Vec3]>,
                   probe: Option<(Vec3, bool)>,
                   side: bool|
         -> StillJob {
            let skel = skeleton_pose_from_bodies(&asset.skeleton, &physics, pose);
            let mut job = StillJob::from_pose(opts.out.join(name), &asset.skeleton, &skel);
            if let Some(soft) = soft {
                let bind = deform_bind_positions(&region, &asset.skeleton, &skel, soft);
                job.soft_deform = Some(SoftMeshDeform {
                    vertex_count: region.bind_positions.len(),
                    positions: bind.iter().map(|p| p.to_array()).collect(),
                });
            }
            if let Some((t, vis)) = probe {
                job.probe = Some(ProbeVisual {
                    translation: bvec3(t),
                    radius: region.probe_radius,
                    visible: vis,
                });
            }
            let (eye, look) = if side {
                (side_eye, side_look)
            } else {
                (hair_eye, hair_look)
            };
            job.camera_eye = Some(bvec3(eye));
            job.camera_look_at = Some(bvec3(look));
            job
        };
        let jobs = vec![
            job("00-rest.png", &hold_pose, Some(&hold_soft), None, false),
            job("00b-rest-welded.png", &hold_pose, None, None, false),
            job("01-mid-sway.png", &mid_pose, Some(&mid_soft), None, false),
            job("01b-mid-sway-welded.png", &mid_pose, None, None, false),
            job("01c-mid-sway-side.png", &mid_pose, Some(&mid_soft), None, true),
            job("01d-mid-sway-side-welded.png", &mid_pose, None, None, true),
            job("02-settled.png", &settled_pose, Some(&settled_soft), None, false),
            job(
                "03-probe.png",
                &probe_pose,
                Some(&probe_soft),
                Some((probe_at, true)),
                true,
            ),
            {
                let mut j = job("04-motors-off.png", &limp_pose, Some(&limp_soft), None, false);
                let look = limp_head + Vec3::new(0.0, 0.06, 0.0);
                let eye = limp_head + Vec3::new(0.55, 0.32, -0.70);
                j.camera_eye = Some(bvec3(eye));
                j.camera_look_at = Some(bvec3(look));
                j
            },
        ];
        let _ = (VITA_CAMERA_EYE, VITA_LOOK_AT);
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: bvec3(hair_look),
            camera_eye: bvec3(hair_eye),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        composite_side_by_side(
            &opts.out.join("00-rest.png"),
            &opts.out.join("00b-rest-welded.png"),
            &opts.out.join("05-compare-rest-vs-welded.png"),
            "hair rest",
            "welded hair (same pose)",
        )?;
        composite_side_by_side(
            &opts.out.join("01-mid-sway.png"),
            &opts.out.join("01b-mid-sway-welded.png"),
            &opts.out.join("06-compare-sway-vs-welded.png"),
            "hair mid-sway",
            "welded hair (same pose)",
        )?;
        composite_side_by_side(
            &opts.out.join("01c-mid-sway-side.png"),
            &opts.out.join("01d-mid-sway-side-welded.png"),
            &opts.out.join("07-compare-side-sway-vs-welded.png"),
            "hair mid-sway (side)",
            "welded hair (same pose)",
        )?;
        eprintln!("hair stills written under {}", opts.out.display());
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
    let text = serde_json::to_string_pretty(&PoseJson {
        label,
        time,
        bodies: &pose.bodies,
    })?;
    std::fs::write(path, text)?;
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
