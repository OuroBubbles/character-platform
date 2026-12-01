//! Prototype Stage 3 / L3 first clothing slice: Rapier cloth on the Vita skirt.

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
    build_vita_skirt_region, deform_bind_positions, PoseBuffer, Quat, Vec3, VITA_SKIRT_PRESS_COL,
};
use character_import_gltf::{extract_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_soft, Simulation};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};
use serde::Serialize;

pub struct ClothRunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
}

/// Skirt-focused 3/4 front view (Vita faces −Z).
const SKIRT_EYE: [f32; 3] = [1.25, 1.05, -1.60];
const SKIRT_LOOK: [f32; 3] = [0.0, 0.95, 0.0];
const WIDE_EYE: [f32; 3] = [1.80, 1.20, -2.25];
const WIDE_LOOK: [f32; 3] = [0.0, 0.70, 0.0];

#[derive(Serialize)]
struct ClothReport {
    region: String,
    attach_body: String,
    method: String,
    rows: u32,
    cols: u32,
    layers: u32,
    particles: usize,
    springs: usize,
    visual_vertices: usize,
    collide_with_body: bool,
    self_collision: bool,
    steps: usize,
    physics_hz: u32,
    cloth_substeps: u32,
    soft_substeps: u32,
    solver_iterations: usize,
    mean_wall_ms: f64,
    max_wall_ms: f64,
    overruns: usize,
    kept_target_hz: bool,
    rest_hem_drop_m: f32,
    rest_hem_y: f32,
    mid_sway_hem_move_m: f32,
    settle_err_m: f32,
    mid_dent_m: f32,
    deep_dent_m: f32,
    probe_recover_m: f32,
    limp_hem_pelvis_m: f32,
    live_vs_replay_soft_max_m: f32,
    live_vs_replay_body_max_m: f32,
    live_vs_replay_pre_limp_soft_max_m: f32,
    live_vs_replay_pre_limp_body_max_m: f32,
    live_vs_replay_limp_soft_max_m: f32,
    live_vs_replay_limp_body_max_m: f32,
    motion: String,
    notes: Vec<String>,
}

fn is_sway_body(name: &str) -> bool {
    name == "pelvis"
        || name.starts_with("thigh")
        || name.starts_with("calf")
        || name.starts_with("foot")
        || name.starts_with("spine")
}

fn hip_sway(base: &ControlTargets, t: f32, period: f32, yaw_amp: f32, lat_amp: f32) -> ControlTargets {
    let phase = 2.0 * PI * t / period;
    let yaw = yaw_amp * phase.sin();
    let lat = lat_amp * phase.sin();
    let delta = Quat::from_axis_angle(Vec3::Y, yaw);
    let mut out = base.clone();
    for b in &mut out.bodies {
        if !is_sway_body(&b.body) {
            continue;
        }
        b.rotation = delta * b.rotation;
        if let Some(p) = b.translation.as_mut() {
            p.x += lat;
        }
    }
    out
}

fn ring_mean(pos: &[Vec3], rows_index: impl Fn(u32, u32, u32) -> usize, cols: u32, ring: u32) -> Vec3 {
    let mut s = Vec3::ZERO;
    for c in 0..cols {
        s += pos[rows_index(ring, c, 0)];
    }
    s / cols as f32
}

pub fn run(opts: ClothRunOptions) -> Result<()> {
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
    let mesh = extract_skinned_mesh(&asset_path, Some("Body.baked"))
        .or_else(|_| extract_skinned_mesh(&asset_path, None))
        .context("extract body mesh")?;
    let region =
        build_vita_skirt_region(&mesh, &physics).context("Vita skirt region (no *Skirt* joints?)")?;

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
        notes: "vita skirt cloth prototype".into(),
    });

    // 1. Rest drape.
    sim.step_seconds(1.2);
    let hold_pose = sim.curr_pose.clone();
    let hold_soft = sim.soft_positions();
    let waist = ring_mean(&hold_soft, |r, c, l| region.index(r, c, l), region.cols, 0);
    let hem = ring_mean(
        &hold_soft,
        |r, c, l| region.index(r, c, l),
        region.cols,
        region.rows - 1,
    );
    let rest_hem_drop = waist.y - hem.y;

    // 2. Scripted hip/leg sway — arm_wave barely moves the skirt. Gravity on, no kinematic lock.
    let period = 2.0;
    let yaw_amp = 40.0_f32.to_radians();
    let lat_amp = 0.08;
    // Half-period: peak velocity while crossing the rest heading — lag reads better than the peak-angle pose.
    let mid_steps = (1.0 * opts.hz as f32).round() as usize;
    let total_sway = (period * opts.hz as f32).round() as usize;
    let mut mid_pose = hold_pose.clone();
    let mut mid_soft = hold_soft.clone();
    for i in 0..total_sway {
        let t = (i + 1) as f32 / opts.hz as f32;
        sim.set_targets(hip_sway(&rest, t, period, yaw_amp, lat_amp));
        sim.step_once();
        if i + 1 == mid_steps {
            mid_pose = sim.curr_pose.clone();
            mid_soft = sim.soft_positions();
        }
    }
    let mid_hem = ring_mean(
        &mid_soft,
        |r, c, l| region.index(r, c, l),
        region.cols,
        region.rows - 1,
    );
    let mid_sway_hem_move = (mid_hem - hem).length();

    // 3. Settle.
    sim.set_targets(rest.clone());
    sim.step_seconds(2.4);
    let settled_pose = sim.curr_pose.clone();
    let settled_soft = sim.soft_positions();
    let set_hem = ring_mean(
        &settled_soft,
        |r, c, l| region.index(r, c, l),
        region.cols,
        region.rows - 1,
    );
    let settle_err = (set_hem - hem).length();

    // 4. Probe press.
    let pelvis_rest = physics.body("pelvis").unwrap().rest_world;
    let body_now = |sim: &Simulation| {
        sim.curr_pose
            .find("pelvis")
            .map(|b| {
                character_core::math::Transform3::from_translation_rotation(b.translation, b.rotation)
            })
            .unwrap_or(pelvis_rest)
    };
    let front = region.index(region.rows / 2, VITA_SKIRT_PRESS_COL, 0);
    let hold_front = settled_soft[front];
    let approach = (region.particles[front].rest_world - region.probe_rest).dot(region.press_dir);
    // Slightly stronger, better-aimed stroke than the first-slice official 03:
    // mid = 4 cm past the rest surface, deep = 7.5 cm. Aimed at meridian 10
    // (front-right wrap) so the ball hits cloth, not the thigh slit.
    let mid_depth = approach + 0.040;
    let deep_depth = approach + 0.075;
    let far = region.probe_rest;
    let mut press_probe = far;
    for i in 0..48 {
        let a = (i + 1) as f32 / 48.0;
        let mid = region.probe_world_at(pelvis_rest, body_now(&sim), mid_depth);
        press_probe = far.lerp(mid, a);
        sim.set_probe(Some(press_probe));
        sim.step_once();
    }
    sim.step_seconds(0.30);
    let mid_press_pose = sim.curr_pose.clone();
    let mid_press_soft = sim.soft_positions();
    let mid_press_probe = press_probe;
    let mid_dent = (mid_press_soft[front] - hold_front).dot(region.press_dir);


    for i in 0..36 {
        let a = (i + 1) as f32 / 36.0;
        let mid = region.probe_world_at(pelvis_rest, body_now(&sim), mid_depth);
        let deep = region.probe_world_at(pelvis_rest, body_now(&sim), deep_depth);
        press_probe = mid.lerp(deep, a);
        sim.set_probe(Some(press_probe));
        sim.step_once();
    }
    sim.step_seconds(0.30);
    let deep_press_pose = sim.curr_pose.clone();
    let deep_press_soft = sim.soft_positions();
    let deep_press_probe = press_probe;
    let deep_dent = (deep_press_soft[front] - hold_front).dot(region.press_dir);

    for i in 0..48 {
        let a = (i + 1) as f32 / 48.0;
        let deep = region.probe_world_at(pelvis_rest, body_now(&sim), deep_depth);
        sim.set_probe(Some(deep.lerp(far, a)));
        sim.step_once();
    }
    sim.set_probe(Some(far));
    sim.step_seconds(0.8);
    let rec_pose = sim.curr_pose.clone();
    let rec_soft = sim.soft_positions();
    let probe_recover = (rec_soft[front] - hold_front).length();

    // 5. Motors-off follow.
    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp_pose = sim.curr_pose.clone();
    let limp_soft = sim.soft_positions();
    let limp_hem = ring_mean(
        &limp_soft,
        |r, c, l| region.index(r, c, l),
        region.cols,
        region.rows - 1,
    );
    let limp_pelvis = limp_pose
        .find("pelvis")
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_follow = (limp_hem - limp_pelvis).length();

    let recording = sim.recording.clone().expect("recording");
    recording.save_json(opts.out.join("cloth-session.json"))?;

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
            _ => None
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
        .write_file(opts.out.join("timing-cloth-replay.log"))?;
    sim.timings.write_file(opts.out.join("timing-cloth.log"))?;

    let mut notes = vec![
        "Skirt is a 6×12 Rapier particle cloth with stretch/shear/bend SpringJoints.".into(),
        "Waist ring spring-attached to pelvis; hanging rings collide with thigh/calf/pelvis capsules and the ground.".into(),
        "arm_wave does not move the hips enough for a readable swing, so a scripted hip/leg yaw (±40°) plus 8 cm lateral sway was used. Gravity stayed on; the body was not kinematically locked. The mid-motion still is taken at peak velocity (half period).".into(),
        "Hair and bust stay welded. Visual Body.baked skirt verts follow the lattice; the rest of Vita is the existing ragdoll.".into(),
        "Probe is aimed at meridian 10 (front-right pointed flap), not the front slit; mid stroke 4 cm past the rest surface, deep 7.5 cm.".into(),
        "Limp live-vs-replay is not bit-exact: two live runs and two replays of the same recording also diverge once hanging cloth collides with the falling ragdoll. Rest/sway/press stay bit-exact.".into(),
    ];
    if region.self_collision {
        notes.push("Cloth self-collision was left on for this run.".into());
    } else {
        notes.push("Cloth self-collision was disabled.".into());
    }

    let report = ClothReport {
        region: region.name.clone(),
        attach_body: region.attach_body.clone(),
        method: "6x12 Rapier rigid particles, stretch/shear/bend impulse SpringJoints, waist attached to pelvis, hanging rings collide with body+ground+probe, kinematic probe, 120 Hz world step".into(),
        rows: region.rows,
        cols: region.cols,
        layers: region.layers,
        particles: region.particle_count(),
        springs: region.springs.len(),
        visual_vertices: region.vertices.len(),
        collide_with_body: region.collide_with_body,
        self_collision: region.self_collision,
        steps: sim.timings.steps(),
        physics_hz: physics.timestep_hz,
        cloth_substeps: sim.soft_substeps(),
        soft_substeps: sim.soft_substeps(),
        solver_iterations: sim.world.solver_iterations,
        mean_wall_ms: sim.timings.mean_wall_ms(),
        max_wall_ms: sim.timings.max_wall_ms(),
        overruns: sim.timings.overrun_count(),
        kept_target_hz: sim.timings.kept_target_hz(),
        rest_hem_drop_m: rest_hem_drop,
        rest_hem_y: hem.y,
        mid_sway_hem_move_m: mid_sway_hem_move,
        settle_err_m: settle_err,
        mid_dent_m: mid_dent,
        deep_dent_m: deep_dent,
        probe_recover_m: probe_recover,
        limp_hem_pelvis_m: limp_follow,
        live_vs_replay_soft_max_m: soft_max,
        live_vs_replay_body_max_m: body_cmp.max_position_error,
        live_vs_replay_pre_limp_soft_max_m: pre_soft,
        live_vs_replay_pre_limp_body_max_m: pre_body,
        live_vs_replay_limp_soft_max_m: limp_replay_soft,
        live_vs_replay_limp_body_max_m: limp_replay_body,
        motion: "scripted hip/leg yaw ±40 deg and 8 cm lateral sway (arm_wave does not move the skirt enough); mid still is at peak velocity".into(),
        notes,
    };
    std::fs::write(
        opts.out.join("cloth-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "cloth sim done: {} steps @ {} Hz, mean {:.4} ms, max {:.4} ms, overruns={}, kept_hz={}, cloth_substeps={}, hem drop {:.1} cm, sway hem {:.1} cm, mid dent {:.1} cm, deep dent {:.1} cm, recover {:.1} cm, limp follow {:.1} cm, replay pre-limp soft {:.6} m limp soft {:.6} m",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.max_wall_ms,
        report.overruns,
        report.kept_target_hz,
        report.cloth_substeps,
        rest_hem_drop * 100.0,
        mid_sway_hem_move * 100.0,
        mid_dent * 100.0,
        deep_dent * 100.0,
        probe_recover * 100.0,
        limp_follow * 100.0,
        pre_soft,
        limp_replay_soft
    );

    write_pose(opts.out.join("00-rest-drape.json"), "rest drape", 1.2, &hold_pose)?;
    write_pose(opts.out.join("01-mid-sway.json"), "mid sway", 1.7, &mid_pose)?;
    write_pose(opts.out.join("02-settled.json"), "settled", 0.0, &settled_pose)?;
    write_pose(opts.out.join("04-close-mid-press.json"), "mid press", 0.0, &mid_press_pose)?;
    write_pose(opts.out.join("05-close-deep-press.json"), "deep press", 0.0, &deep_press_pose)?;
    write_pose(opts.out.join("06-close-after-release.json"), "after release", 0.0, &rec_pose)?;
    write_pose(opts.out.join("07-motors-off.json"), "motors-off", 0.0, &limp_pose)?;

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let skirt_eye = Vec3::from_array(SKIRT_EYE);
        let skirt_look = Vec3::from_array(SKIRT_LOOK);
        let wide_eye = Vec3::from_array(WIDE_EYE);
        let wide_look = Vec3::from_array(WIDE_LOOK);
        let job = |name: &str,
                   pose: &PoseBuffer,
                   soft: Option<&[Vec3]>,
                   probe: Option<(Vec3, bool)>,
                   wide: bool|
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
            let (eye, look) = if wide {
                (wide_eye, wide_look)
            } else {
                (skirt_eye, skirt_look)
            };
            job.camera_eye = Some(bvec3(eye));
            job.camera_look_at = Some(bvec3(look));
            job
        };
        // Close 3/4 on the front-right flap so the probe and a local dent read
        // like the thigh soft-tissue stills, not a full-body long shot.
        let close_look = hold_front + region.press_dir * 0.01;
        // Stand outside the flap, slightly elevated, looking along the press.
        let close_eye = close_look - region.press_dir * 0.52 + Vec3::new(0.0, 0.10, 0.0);
        let close = |j: &mut StillJob| {
            j.camera_eye = Some(bvec3(close_eye));
            j.camera_look_at = Some(bvec3(close_look));
        };
        let jobs = vec![
            job("00-rest-drape.png", &hold_pose, Some(&hold_soft), None, false),
            job("00b-rest-welded.png", &hold_pose, None, None, false),
            job("01-mid-sway.png", &mid_pose, Some(&mid_soft), None, false),
            job("01b-mid-sway-welded.png", &mid_pose, None, None, false),
            job("02-settled.png", &settled_pose, Some(&settled_soft), None, false),
            {
                let mut j = job("03-close-rest.png", &settled_pose, Some(&settled_soft), None, false);
                close(&mut j);
                j
            },
            {
                let mut j = job(
                    "04-close-mid-press.png",
                    &mid_press_pose,
                    Some(&mid_press_soft),
                    Some((mid_press_probe, true)),
                    false,
                );
                close(&mut j);
                j
            },
            {
                let mut j = job(
                    "05-close-deep-press.png",
                    &deep_press_pose,
                    Some(&deep_press_soft),
                    Some((deep_press_probe, true)),
                    false,
                );
                close(&mut j);
                j
            },
            {
                let mut j = job(
                    "06-close-after-release.png",
                    &rec_pose,
                    Some(&rec_soft),
                    None,
                    false,
                );
                close(&mut j);
                j
            },
            {
                let mut j = job("07-motors-off.png", &limp_pose, Some(&limp_soft), None, true);
                let look = limp_pelvis + Vec3::new(0.0, 0.08, 0.0);
                let eye = limp_pelvis + Vec3::new(0.95, 0.62, -1.15);
                j.camera_eye = Some(bvec3(eye));
                j.camera_look_at = Some(bvec3(look));
                j
            },
        ];
        let _ = (VITA_CAMERA_EYE, VITA_LOOK_AT, wide_eye, wide_look);
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: bvec3(skirt_look),
            camera_eye: bvec3(skirt_eye),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        composite_side_by_side(
            &opts.out.join("00-rest-drape.png"),
            &opts.out.join("00b-rest-welded.png"),
            &opts.out.join("09-compare-rest-vs-welded.png"),
            "cloth rest drape",
            "welded skirt (same pose)",
        )?;
        composite_side_by_side(
            &opts.out.join("03-close-rest.png"),
            &opts.out.join("05-close-deep-press.png"),
            &opts.out.join("08-compare-close-rest-vs-deep.png"),
            "close rest",
            "close deep press",
        )?;
        composite_side_by_side(
            &opts.out.join("01-mid-sway.png"),
            &opts.out.join("01b-mid-sway-welded.png"),
            &opts.out.join("10-compare-sway-vs-welded.png"),
            "cloth mid-sway",
            "welded skirt (same pose)",
        )?;
        eprintln!("cloth stills written under {}", opts.out.display());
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

/// Bevy's glTF loader accepts `.glb` / `.gltf`, not `.vrm`. VRM 0.x is a GLB
/// container; copy it next to the stills as `_scene.glb` so the preview can
/// load it. Written only under the cloth out dir.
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
    // Keep the compositor out of the Rust crate; a short Python stitch is enough.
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
