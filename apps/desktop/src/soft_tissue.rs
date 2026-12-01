//! Prototype Stage 3 / L3 r2: volumetric Rapier lattice on the MPFB2 left thigh.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{
    render_stills, ProbeVisual, RenderConfig, SoftMeshDeform, StillJob, P001_CAMERA_EYE,
    P001_LOOK_AT,
};
use character_controller::{rest_targets, ActiveRagdollController};
use character_core::pose::skeleton_pose_from_bodies;
use character_core::{
    build_front_thigh_region, deform_bind_positions, PoseBuffer, Vec3,
};
use character_import_gltf::{extract_first_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_soft, Simulation};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};
use serde::Serialize;

pub struct SoftRunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
}

const CLOSE_EYE: [f32; 3] = [0.72, 0.78, 1.05];
const CLOSE_LOOK: [f32; 3] = [0.11, 0.64, 0.08];
const WIDE_EYE: [f32; 3] = [1.65, 1.25, 2.35];
const WIDE_LOOK: [f32; 3] = [0.0, 0.95, 0.05];

#[derive(Serialize)]
struct SoftReport {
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
    border_deep_move_m: f32,
    recover_err_m: f32,
    limp_follow_err_m: f32,
    leftover_thigh_rotation_deg: f32,
    pelvis_drop_m: f32,
    hip_slide_m: f32,
    foot_l_shift_m: f32,
    foot_r_shift_m: f32,
    live_vs_replay_soft_max_m: f32,
    live_vs_replay_body_max_m: f32,
    notes: Vec<String>,
}

pub fn run(opts: SoftRunOptions) -> Result<()> {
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
    physics.prepare_for_soft_press();
    let mesh = extract_first_skinned_mesh(&asset_path)?;
    let region = build_front_thigh_region(&asset.skeleton, &physics, &mesh)
        .context("could not build a front-thigh soft region")?;
    eprintln!(
        "soft region '{}' on {} ({}x{}x{} = {} particles, {} springs, {} vis verts, mesh {})",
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
        notes: "P002-r3 volumetric Rapier lattice, standing press, front left thigh".into(),
    });

    // 00 rest, undeformed (after a short hold so gravity has settled).
    sim.step_seconds(0.8);
    let hold_pose = sim.curr_pose.clone();
    let hold_soft = sim.soft_positions();
    let hold_sag = (region.particles[center].rest_world - hold_soft[center]).length();

    // Press in over 0.5 s to mid (2.8 cm), hold, then to deep (5.5 cm).
    let rest_probe = region.probe_rest;
    let _dir = region.press_dir;
    let mid_depth = 0.042;
    let deep_depth = 0.075;
    let thigh_rest = physics.body(&region.attach_body).unwrap().rest_world;
    let body_now = |sim: &Simulation| {
        sim.curr_pose
            .find(&region.attach_body)
            .map(|b| character_core::math::Transform3::from_translation_rotation(b.translation, b.rotation))
            .unwrap_or(thigh_rest)
    };
    let n_in = 48u32;
    for i in 0..n_in {
        let a = (i + 1) as f32 / n_in as f32;
        let now = body_now(&sim);
        sim.set_probe(Some(region.probe_world_at(thigh_rest, now, mid_depth * a)));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let mid_pose = sim.curr_pose.clone();
    let mid_soft = sim.soft_positions();
    let mid_probe = sim.world.probe_translation().unwrap_or(rest_probe + _dir * mid_depth);
    let mid_dent = local_inward(hold_soft[center], hold_pose.find(&region.attach_body).unwrap(), mid_soft[center], mid_pose.find(&region.attach_body).unwrap());

    let n_deep = 48u32;
    for i in 0..n_deep {
        let a = (i + 1) as f32 / n_deep as f32;
        let now = body_now(&sim);
        sim.set_probe(Some(region.probe_world_at(
            thigh_rest,
            now,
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
        .unwrap_or(rest_probe + _dir * deep_depth);
    let hold_th = hold_pose.find(&region.attach_body).unwrap();
    let deep_th = deep_pose.find(&region.attach_body).unwrap();
    let mid_th = mid_pose.find(&region.attach_body).unwrap();
    let deep_dent = local_inward(hold_soft[center], hold_th, deep_soft[center], deep_th);
    let border = region.index(2, region.cols.saturating_sub(1), 0);
    let border_move = local_inward(hold_soft[border], hold_th, deep_soft[border], deep_th);
    let mut bulge = 0.0f32;
    for &i in &region.surface_ring_indices() {
        if i >= hold_soft.len() || i >= deep_soft.len() {
            continue;
        }
        bulge = bulge.max(-local_inward(hold_soft[i], hold_th, deep_soft[i], deep_th));
    }
    let leftover_thigh_rotation_deg = hold_th
        .rotation
        .angle_between(deep_th.rotation)
        .to_degrees();
    let (pelvis_drop_m, hip_slide_m) = match (hold_pose.find("pelvis"), deep_pose.find("pelvis")) {
        (Some(a), Some(b)) => (a.translation.y - b.translation.y, (a.translation - b.translation).length()),
        _ => (0.0, 0.0),
    };
    let foot_shift = |name: &str| -> f32 {
        match (hold_pose.find(name), deep_pose.find(name)) {
            (Some(a), Some(b)) => (a.translation - b.translation).length(),
            _ => 0.0,
        }
    };
    let foot_l_shift_m = foot_shift("foot_l");
    let foot_r_shift_m = foot_shift("foot_r");
    let _ = mid_th;

    // Release: retract and recover.
    let n_out = 72u32;
    for i in 0..n_out {
        let a = 1.0 - (i + 1) as f32 / n_out as f32;
        let now = body_now(&sim);
        sim.set_probe(Some(region.probe_world_at(thigh_rest, now, deep_depth * a)));
        sim.step_once();
    }
    sim.set_probe(None);
    sim.step_seconds(0.8);
    let rec_pose = sim.curr_pose.clone();
    let rec_soft = sim.soft_positions();
    let recover_err = local_inward(hold_soft[center], hold_pose.find(&region.attach_body).unwrap(), rec_soft[center], rec_pose.find(&region.attach_body).unwrap()).abs();

    // Motors-off: region must stay on the thigh as the body collapses.
    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    // Park the probe well away so it does not hold the body up.
    sim.set_probe(None);
    sim.step_seconds(1.6);
    let limp_pose = sim.curr_pose.clone();
    let limp_soft = sim.soft_positions();
    let thigh_rest = physics.body(&region.attach_body).unwrap().rest_world.translation;
    let thigh_limp = limp_pose
        .find(&region.attach_body)
        .map(|b| b.translation)
        .unwrap_or(thigh_rest);
    let rest_off = (region.particles[center].rest_world - thigh_rest).length();
    let limp_off = (limp_soft[center] - thigh_limp).length();
    let limp_follow_err = (limp_off - rest_off).abs();

    let recording = sim.recording.clone().expect("recording");
    recording.save_json(opts.out.join("soft-session.json"))?;

    // Replay from events, including the probe path and soft lattice.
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
    replay
        .timings
        .write_file(opts.out.join("timing-soft-replay.log"))?;
    sim.timings.write_file(opts.out.join("timing-soft.log"))?;

    let report = SoftReport {
        region: region.name.clone(),
        attach_body: region.attach_body.clone(),
        method: "8x7x3 Rapier rigid particles, in-layer + through-thickness impulse SpringJoints, hex volume add_force, Poisson annulus add_force, kinematic probe".into(),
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
        border_deep_move_m: border_move,
        recover_err_m: recover_err,
        limp_follow_err_m: limp_follow_err,
        leftover_thigh_rotation_deg,
        pelvis_drop_m,
        hip_slide_m,
        foot_l_shift_m,
        foot_r_shift_m,
        live_vs_replay_soft_max_m: soft_max,
        live_vs_replay_body_max_m: body_cmp.max_position_error,
        notes: vec![
            "Animation Target → Character Controller → Joint PD Motors → Physics (rigid + Rapier soft lattice) → Physics Pose → Skinning + bind-space lattice deform".into(),
            "World step stays 120 Hz. soft_substeps=1 means no extra time integration; solver iterations are 16 while the lattice is attached.".into(),
            "Probe is kinematic (set_next_kinematic_translation only); soft particles and the thigh rigid body are never teleported. The left thigh is not kinematic-locked. Stance and support-leg PD are raised on a physics clone so the character stays standing under the probe; motors-off still drops the body. No IK writes bone locals.".into(),
            "Visual skin in the region follows the surface layer of the lattice; the rest of the body is unchanged skeletal skinning.".into(),
            "Volume term plus a Poisson annulus force (Rapier add_force, not XPBD/FEM) raise a surrounding bulge; mid/deep particles do not collide with the probe.".into(),
        ],
    };
    std::fs::write(
        opts.out.join("soft-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "soft sim done: {} steps @ {} Hz, mean {:.4} ms, max {:.4} ms, overruns={}, kept_hz={}, mid dent {:.3} cm, deep {:.3} cm, bulge {:.3} cm, recover {:.3} cm, thigh rot {:.1} deg, pelvis drop {:.2} cm, feet L/R {:.2}/{:.2} cm, replay soft max {:.6} m",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.max_wall_ms,
        report.overruns,
        report.kept_target_hz,
        mid_dent * 100.0,
        deep_dent * 100.0,
        bulge * 100.0,
        recover_err * 100.0,
        leftover_thigh_rotation_deg,
        pelvis_drop_m * 100.0,
        foot_l_shift_m * 100.0,
        foot_r_shift_m * 100.0,
        soft_max
    );

    write_pose(opts.out.join("00-rest-undeformed.json"), "rest", 1.0, &hold_pose)?;
    write_pose(opts.out.join("01-mid-press.json"), "mid-press", 0.0, &mid_pose)?;
    write_pose(opts.out.join("02-deep-press.json"), "deep-press", 0.0, &deep_pose)?;
    write_pose(opts.out.join("03-after-release.json"), "release", 0.0, &rec_pose)?;
    write_pose(opts.out.join("04-motors-off-follows.json"), "motors-off", 0.0, &limp_pose)?;

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let close_eye = Vec3::from_array(CLOSE_EYE);
        let close_look = Vec3::from_array(CLOSE_LOOK);
        let wide_eye = Vec3::from_array(WIDE_EYE);
        let wide_look = Vec3::from_array(WIDE_LOOK);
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
                    translation: character_bevy_adapter_vec3(t),
                    radius: region.probe_radius,
                    visible: vis,
                });
            }
            let (eye, look) = if close {
                (close_eye, close_look)
            } else {
                (wide_eye, wide_look)
            };
            job.camera_eye = Some(character_bevy_adapter_vec3(eye));
            job.camera_look_at = Some(character_bevy_adapter_vec3(look));
            job
        };
        let jobs = vec![
            job(
                "00-rest-undeformed.png",
                &hold_pose,
                &hold_soft,
                Some((rest_probe, true)),
                true,
            ),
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
            job(
                "03-after-release.png",
                &rec_pose,
                &rec_soft,
                Some((rest_probe + Vec3::new(0.0, 0.0, 0.18), false)),
                true,
            ),
            job(
                "04-motors-off-follows.png",
                &limp_pose,
                &limp_soft,
                None,
                false,
            ),
        ];
        let _ = (P001_CAMERA_EYE, P001_LOOK_AT);
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: character_bevy_adapter_vec3(close_look),
            camera_eye: character_bevy_adapter_vec3(close_eye),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        eprintln!("soft stills written under {}", opts.out.display());
    }

    let _ = replay;
    Ok(())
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

fn character_bevy_adapter_vec3(v: Vec3) -> bevy::prelude::Vec3 {
    bevy::prelude::Vec3::new(v.x, v.y, v.z)
}

fn stage_render_asset(asset_path: &Path, out: &Path) -> Result<(PathBuf, String)> {
    let ext = asset_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("glb")
        .to_ascii_lowercase();
    if ext == "glb" || ext == "gltf" {
        let dir = asset_path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let file = asset_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let _ = out;
        return Ok((dir, file));
    }
    let dest = out.join("_scene.glb");
    std::fs::copy(asset_path, &dest)?;
    Ok((out.to_path_buf(), "_scene.glb".into()))
}

fn write_pose(path: impl AsRef<Path>, label: &str, time: f32, pose: &PoseBuffer) -> Result<()> {
    #[derive(Serialize)]
    struct Dump<'a> {
        label: &'a str,
        time: f32,
        bodies: &'a Vec<character_core::pose::BodyState>,
    }
    std::fs::write(
        path,
        serde_json::to_string_pretty(&Dump {
            label,
            time,
            bodies: &pose.bodies,
        })?,
    )?;
    Ok(())
}
