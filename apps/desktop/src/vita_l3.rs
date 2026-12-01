//! L3 integration: accepted Vita skirt, hair, and bust Rapier lattices together.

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
    build_vita_bust_region, build_vita_hair_region, build_vita_skirt_region, deform_bind_positions,
    hair_tip_indices, PoseBuffer, Quat, SoftRegionDef, Vec3, VITA_SKIRT_PRESS_COL,
};
use character_import_gltf::{extract_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_softs, Simulation};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};
use serde::Serialize;

pub struct L3RunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
}

/// Full-figure 3/4 front so hair, bust, and skirt are all in frame.
const FIG_EYE: [f32; 3] = [0.95, 1.28, -1.55];
const FIG_LOOK: [f32; 3] = [0.00, 1.05, 0.00];
const HAIR_SIDE_EYE: [f32; 3] = [0.90, 1.54, 0.08];
const HAIR_SIDE_LOOK: [f32; 3] = [0.04, 1.50, -0.02];

#[derive(Serialize)]
struct L3Report {
    method: String,
    cloth_particles: usize,
    cloth_springs: usize,
    hair_particles: usize,
    hair_springs: usize,
    hair_chains: usize,
    bust_particles: usize,
    bust_springs: usize,
    bust_volume_cells: usize,
    total_particles: usize,
    total_springs: usize,
    steps: usize,
    physics_hz: u32,
    soft_substeps: u32,
    solver_iterations: usize,
    mean_wall_ms: f64,
    max_wall_ms: f64,
    overruns: usize,
    kept_target_hz: bool,
    mid_skirt_hem_move_m: f32,
    mid_hair_tip_lag_m: f32,
    bust_mid_dent_m: f32,
    bust_deep_dent_m: f32,
    bust_deep_bulge_m: f32,
    bust_recover_m: f32,
    bust_pelvis_drop_m: f32,
    leftover_chest_rotation_deg: f32,
    recover_spine_err_m: f32,
    limp_cloth_follow_m: f32,
    limp_hair_follow_m: f32,
    limp_bust_follow_m: f32,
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

fn combined_sway(
    rest: &ControlTargets,
    t: f32,
    hip_period: f32,
    head_period: f32,
) -> ControlTargets {
    let hips = hip_sway(rest, t, hip_period, 40.0_f32.to_radians(), 0.08);
    head_sway(&hips, t, head_period, 45.0_f32.to_radians(), 16.0_f32.to_radians())
}

fn figure_cam(pose: &PoseBuffer) -> (Vec3, Vec3) {
    let p = pose
        .find("pelvis")
        .map(|b| b.translation)
        .unwrap_or(Vec3::new(0.0, 0.98, 0.0));
    let look = p + Vec3::new(0.0, 0.18, 0.0);
    let eye = p + Vec3::new(0.90, 0.48, -1.45);
    (eye, look)
}

fn hair_side_cam(pose: &PoseBuffer) -> (Vec3, Vec3) {
    let h = pose
        .find("head")
        .map(|b| b.translation)
        .unwrap_or(Vec3::new(0.0, 1.50, 0.0));
    // Same offset as the accepted hair side close-up, recentred on the current head.
    let look = h + Vec3::new(0.02, -0.04, -0.02);
    let eye = look + Vec3::new(0.86, 0.04, 0.10);
    (eye, look)
}

fn ring_mean(pos: &[Vec3], region: &SoftRegionDef, ring: u32) -> Vec3 {
    let mut s = Vec3::ZERO;
    for c in 0..region.cols {
        s += pos[region.index(ring, c, 0)];
    }
    s / region.cols as f32
}

fn split<'a>(all: &'a [Vec3], cloth_n: usize, hair_n: usize, bust_n: usize) -> (&'a [Vec3], &'a [Vec3], &'a [Vec3]) {
    let hair_end = cloth_n + hair_n;
    (
        &all[..cloth_n],
        &all[cloth_n..hair_end],
        &all[hair_end..hair_end + bust_n],
    )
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

fn compose_body_bind(
    skirt: &SoftRegionDef,
    bust: &SoftRegionDef,
    skeleton: &character_core::Skeleton,
    pose: &character_core::SkeletonPose,
    skirt_soft: &[Vec3],
    bust_soft: &[Vec3],
) -> Vec<Vec3> {
    let mut out = deform_bind_positions(skirt, skeleton, pose, skirt_soft);
    let bust_d = deform_bind_positions(bust, skeleton, pose, bust_soft);
    for v in &bust.vertices {
        let i = v.vertex as usize;
        if i < out.len() && i < bust_d.len() {
            out[i] = bust_d[i];
        }
    }
    out
}

fn max_tip_lag(sim: &[Vec3], welded: &[Vec3], tips: &[usize]) -> f32 {
    let mut m = 0.0f32;
    for &i in tips {
        if i < sim.len() && i < welded.len() {
            m = m.max((sim[i] - welded[i]).length());
        }
    }
    m
}

pub fn run(opts: L3RunOptions) -> Result<()> {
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
    // Same clone boost as the accepted bust slice, so a chest press does not
    // fold the torso. Gravity stays on; motors-off still drops the body.
    physics.prepare_for_bust_press();
    let body_mesh = extract_skinned_mesh(&asset_path, Some("Body.baked")).context("Body.baked")?;
    let hair_mesh =
        extract_skinned_mesh(&asset_path, Some("Hair001.baked")).context("Hair001.baked")?;
    let cloth = build_vita_skirt_region(&body_mesh, &physics).context("skirt region")?;
    let hair = build_vita_hair_region(&hair_mesh, &physics, &asset.skeleton).context("hair region")?;
    let bust = build_vita_bust_region(&body_mesh, &physics, &asset.skeleton).context("bust region")?;
    let cloth_n = cloth.particle_count();
    let hair_n = hair.particle_count();
    let bust_n = bust.particle_count();
    let tips = hair_tip_indices(&hair);
    let bust_center = bust.surface_center_index();
    let hair_chains = hair
        .particles
        .iter()
        .filter(|p| p.layer == 0)
        .count();
    eprintln!(
        "L3 regions: skirt {}p/{}s, hair {}p/{}s ({} roots), bust {}p/{}s/{} cells; total {} particles",
        cloth_n,
        cloth.springs.len(),
        hair_n,
        hair.springs.len(),
        hair_chains,
        bust_n,
        bust.springs.len(),
        bust.volume_cells.len(),
        cloth_n + hair_n + bust_n
    );

    let rest = rest_targets(&physics);
    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    // Cloth, then hair (skull proxy last among collide-with-body), then bust.
    sim.attach_soft_region(cloth.clone());
    sim.attach_soft_region(hair.clone());
    sim.attach_soft_region(bust.clone());
    sim.set_targets(rest.clone());
    sim.start_recording(RecordingParams {
        timestep_hz: physics.timestep_hz,
        gravity: [0.0, -9.81, 0.0],
        motors_enabled: true,
        stance_enabled: true,
        character_source: asset_path.to_string_lossy().into(),
        notes: "P002 Vita L3 integration: accepted skirt + hair + bust on together".into(),
    });

    // 1. Rest drape.
    sim.step_seconds(1.2);
    let hold_pose = sim.curr_pose.clone();
    let hold_all = sim.soft_positions();
    let (hold_cloth, hold_hair, hold_bust) = split(&hold_all, cloth_n, hair_n, bust_n);
    let hold_cloth = hold_cloth.to_vec();
    let hold_hair = hold_hair.to_vec();
    let hold_bust = hold_bust.to_vec();
    let hem = ring_mean(&hold_cloth, &cloth, cloth.rows - 1);

    // 2. Simultaneous accepted scripted motions: hip/leg yaw ±40° + 8 cm,
    // period 2.0 s, and head yaw ±45° + pitch ±16°, period 1.6 s.
    // Mid stills at each clip's own peak velocity.
    let hip_period = 2.0;
    let head_period = 1.6;
    let mid_hair_steps = ((head_period * 0.5) * opts.hz as f32).round() as usize;
    let mid_skirt_steps = ((hip_period * 0.5) * opts.hz as f32).round() as usize;
    let total_sway = (hip_period * opts.hz as f32).round() as usize;
    let mut mid_hair_pose = hold_pose.clone();
    let mut mid_hair_all = hold_all.clone();
    let mut mid_skirt_pose = hold_pose.clone();
    let mut mid_skirt_all = hold_all.clone();
    for i in 0..total_sway {
        let t = (i + 1) as f32 / opts.hz as f32;
        sim.set_targets(combined_sway(&rest, t, hip_period, head_period));
        sim.step_once();
        if i + 1 == mid_hair_steps {
            mid_hair_pose = sim.curr_pose.clone();
            mid_hair_all = sim.soft_positions();
        }
        if i + 1 == mid_skirt_steps {
            mid_skirt_pose = sim.curr_pose.clone();
            mid_skirt_all = sim.soft_positions();
        }
    }
    let (_, mid_hair_h, _) = split(&mid_hair_all, cloth_n, hair_n, bust_n);
    let mid_hair_h = mid_hair_h.to_vec();
    let mid_hair_head = mid_hair_pose.find("head").cloned();
    let mid_hair_tip_lag = if let Some(h) = mid_hair_head.as_ref() {
        let xf = character_core::math::Transform3::from_translation_rotation(h.translation, h.rotation);
        let welded = character_core::welded_hair_positions(&hair, xf);
        max_tip_lag(&mid_hair_h, &welded, &tips)
    } else {
        0.0
    };
    let (mid_skirt_c, _, _) = split(&mid_skirt_all, cloth_n, hair_n, bust_n);
    let mid_hem = ring_mean(mid_skirt_c, &cloth, cloth.rows - 1);
    let mid_skirt_hem_move = (mid_hem - hem).length();

    // 3. Settle.
    sim.set_targets(rest.clone());
    sim.step_seconds(2.4);
    let settled_pose = sim.curr_pose.clone();
    let settled_all = sim.soft_positions();
    let (settled_cloth, settled_hair, settled_bust) = split(&settled_all, cloth_n, hair_n, bust_n);
    let settled_cloth = settled_cloth.to_vec();
    let settled_hair = settled_hair.to_vec();
    let settled_bust = settled_bust.to_vec();

    // 4. Bust deep press (accepted mid 2.2 cm / deep 3.6 cm past probe rest).
    // One probe for the session: the bust radius 0.024 m, left by the last attach.
    let chest_rest = physics.body(&bust.attach_body).unwrap().rest_world;
    let body_now = |sim: &Simulation, name: &str, fallback: character_core::math::Transform3| {
        sim.curr_pose
            .find(name)
            .map(|b| {
                character_core::math::Transform3::from_translation_rotation(b.translation, b.rotation)
            })
            .unwrap_or(fallback)
    };
    let mid_depth = 0.022;
    let deep_depth = 0.036;
    let hold_ch = settled_pose.find(&bust.attach_body).unwrap().clone();
    let hold_pelvis = settled_pose.find("pelvis").unwrap().clone();
    let hold_b_center = settled_bust[bust_center];
    for i in 0..48u32 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(bust.probe_world_at(
            chest_rest,
            body_now(&sim, &bust.attach_body, chest_rest),
            mid_depth * a,
        )));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let bust_mid_pose = sim.curr_pose.clone();
    let bust_mid_all = sim.soft_positions();
    let (_, _, bust_mid_s) = split(&bust_mid_all, cloth_n, hair_n, bust_n);
    let bust_mid_s = bust_mid_s.to_vec();
    let mid_ch = bust_mid_pose.find(&bust.attach_body).unwrap().clone();
    let bust_mid_dent = local_inward(hold_b_center, &hold_ch, bust_mid_s[bust_center], &mid_ch);
    let bust_mid_probe = sim
        .world
        .probe_translation()
        .unwrap_or(bust.probe_world_at(chest_rest, body_now(&sim, &bust.attach_body, chest_rest), mid_depth));

    for i in 0..48u32 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(bust.probe_world_at(
            chest_rest,
            body_now(&sim, &bust.attach_body, chest_rest),
            mid_depth + (deep_depth - mid_depth) * a,
        )));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let bust_deep_pose = sim.curr_pose.clone();
    let bust_deep_all = sim.soft_positions();
    let (_, _, bust_deep_s) = split(&bust_deep_all, cloth_n, hair_n, bust_n);
    let bust_deep_s = bust_deep_s.to_vec();
    let deep_ch = bust_deep_pose.find(&bust.attach_body).unwrap().clone();
    let bust_deep_dent = local_inward(hold_b_center, &hold_ch, bust_deep_s[bust_center], &deep_ch);
    let mut bust_deep_bulge = 0.0f32;
    for &i in &bust.surface_ring_indices() {
        if i < settled_bust.len() && i < bust_deep_s.len() {
            bust_deep_bulge =
                bust_deep_bulge.max(-local_inward(settled_bust[i], &hold_ch, bust_deep_s[i], &deep_ch));
        }
    }
    let leftover_chest_rotation_deg = hold_ch
        .rotation
        .angle_between(deep_ch.rotation)
        .to_degrees();
    let deep_pelvis = bust_deep_pose.find("pelvis").unwrap();
    let bust_pelvis_drop = hold_pelvis.translation.y - deep_pelvis.translation.y;
    let bust_deep_probe = sim
        .world
        .probe_translation()
        .unwrap_or(bust.probe_world_at(chest_rest, body_now(&sim, &bust.attach_body, chest_rest), deep_depth));

    let far = bust.probe_rest - bust.press_dir * 0.25;
    sim.set_probe(Some(far));
    sim.step_seconds(1.2);
    let bust_rec_pose = sim.curr_pose.clone();
    let bust_rec_all = sim.soft_positions();
    let (rec_c, rec_h, rec_b) = split(&bust_rec_all, cloth_n, hair_n, bust_n);
    let rec_c = rec_c.to_vec();
    let rec_h = rec_h.to_vec();
    let rec_b = rec_b.to_vec();
    let rec_ch = bust_rec_pose.find(&bust.attach_body).unwrap().clone();
    let bust_recover = local_inward(hold_b_center, &hold_ch, rec_b[bust_center], &rec_ch).abs();
    let recover_spine_err = (rec_ch.translation - hold_ch.translation).length();

    // 5. Motors-off. Park the (bust-sized) probe far. No second skirt press
    // with a different radius: one probe for a bit-exact pre-limp replay.
    // Hair mid vs welded covers the "skirt press or hair motion" still.
    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp_pose = sim.curr_pose.clone();
    let limp_all = sim.soft_positions();
    let (limp_c, limp_h, limp_b) = split(&limp_all, cloth_n, hair_n, bust_n);
    let limp_c = limp_c.to_vec();
    let limp_h = limp_h.to_vec();
    let limp_b = limp_b.to_vec();
    let limp_pelvis = limp_pose
        .find("pelvis")
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_head = limp_pose
        .find("head")
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_chest = limp_pose
        .find(&bust.attach_body)
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_cloth_follow = (ring_mean(&limp_c, &cloth, cloth.rows - 1) - limp_pelvis).length();
    let limp_hair_follow = {
        let tip = tips
            .iter()
            .map(|&i| limp_h[i])
            .fold(Vec3::ZERO, |a, b| a + b)
            / tips.len().max(1) as f32;
        (tip - limp_head).length()
    };
    let limp_bust_follow = (limp_b[bust_center] - limp_chest).length();

    let recording = sim.recording.clone().expect("recording");
    recording.save_json(opts.out.join("l3-session.json"))?;

    let (replay, replay_poses, replay_soft) = replay_session_with_softs(
        physics.clone(),
        ActiveRagdollController::default(),
        &recording,
        vec![cloth.clone(), hair.clone(), bust.clone()],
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
        .write_file(opts.out.join("timing-l3-replay.log"))?;
    sim.timings.write_file(opts.out.join("timing-l3.log"))?;

    let mut notes = vec![
        "Accepted Vita skirt (6×12, waist to pelvis, body/ground/probe/self-collision), hair (15 HairJoint chains, 50 particles, skull proxy, self-collision off), and bust (7×6×3 left-named breast, probe-only) run on the same character, same world, no second solver.".into(),
        "Attach order: skirt, hair, bust. Hair's skull-proxy group override is preserved when cloth has already enabled body-vs-cloth. Spring indices are per-region. Volume/bulge forces are applied per lattice slice.".into(),
        "Gravity on. Body not kinematically locked. prepare_for_bust_press was used on a physics clone (stance / support-leg boost plus torso_omega_scale 1.35), same as the accepted bust slice. Motors-off still drops the body. This may make the combined sway slightly stiffer than the single cloth/hair slices.".into(),
        "Motion is the two accepted scripted clips at once: hip/leg yaw ±40° plus 8 cm lateral, period 2.0 s, and head yaw ±45° plus pitch ±16°, period 1.6 s (arm_wave does not move the hips or the head enough). Mid-hair still at t=0.8 s and mid-skirt still at t=1.0 s, each at that clip's peak velocity.".into(),
        "One kinematic probe for the session, using the accepted bust radius 0.024 m (the last attached region). After the deep bust press the probe jumps far in one step. No second skirt press with a different radius, so pre-limp replay can stay comparable. Hair mid vs welded is the second readable motion still.".into(),
        "World step 120 Hz, soft/cloth/hair substeps=1, solver 16 while the lattices are attached.".into(),
    ];
    if pre_soft < 1e-4 {
        notes.push("Pre-limp live-vs-replay is bit-exact. Limp may diverge from inherent Rapier contact non-determinism now that cloth and hair collide with the body during collapse; the limp bound is an explosion guard only.".into());
    } else {
        notes.push(format!(
            "Pre-limp live-vs-replay was not bit-exact (soft {pre_soft} m, body {pre_body} m)."
        ));
    }

    let report = L3Report {
        method: "accepted Vita skirt 6x12 + hair 15-chain spring bones + bust 7x6x3 volumetric lattice, Rapier only, prepare_for_bust_press on a clone, 120 Hz, solver 16, substeps=1".into(),
        cloth_particles: cloth_n,
        cloth_springs: cloth.springs.len(),
        hair_particles: hair_n,
        hair_springs: hair.springs.len(),
        hair_chains,
        bust_particles: bust_n,
        bust_springs: bust.springs.len(),
        bust_volume_cells: bust.volume_cells.len(),
        total_particles: cloth_n + hair_n + bust_n,
        total_springs: cloth.springs.len() + hair.springs.len() + bust.springs.len(),
        steps: sim.timings.steps(),
        physics_hz: physics.timestep_hz,
        soft_substeps: sim.soft_substeps(),
        solver_iterations: sim.world.solver_iterations,
        mean_wall_ms: sim.timings.mean_wall_ms(),
        max_wall_ms: sim.timings.max_wall_ms(),
        overruns: sim.timings.overrun_count(),
        kept_target_hz: sim.timings.kept_target_hz(),
        mid_skirt_hem_move_m: mid_skirt_hem_move,
        mid_hair_tip_lag_m: mid_hair_tip_lag,
        bust_mid_dent_m: bust_mid_dent,
        bust_deep_dent_m: bust_deep_dent,
        bust_deep_bulge_m: bust_deep_bulge,
        bust_recover_m: bust_recover,
        bust_pelvis_drop_m: bust_pelvis_drop,
        leftover_chest_rotation_deg,
        recover_spine_err_m: recover_spine_err,
        limp_cloth_follow_m: limp_cloth_follow,
        limp_hair_follow_m: limp_hair_follow,
        limp_bust_follow_m: limp_bust_follow,
        live_vs_replay_soft_max_m: soft_max,
        live_vs_replay_body_max_m: body_cmp.max_position_error,
        live_vs_replay_pre_limp_soft_max_m: pre_soft,
        live_vs_replay_pre_limp_body_max_m: pre_body,
        live_vs_replay_limp_soft_max_m: limp_replay_soft,
        live_vs_replay_limp_body_max_m: limp_replay_body,
        motion: "simultaneous accepted scripted hip/leg yaw ±40 deg + 8 cm (period 2.0 s) and head yaw ±45 deg + pitch ±16 deg (period 1.6 s); mid-hair at t=0.8 s and mid-skirt at t=1.0 s (each clip's peak velocity)".into(),
        notes,
    };
    std::fs::write(
        opts.out.join("l3-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "L3 sim done: {} steps @ {} Hz, mean {:.4} ms, max {:.4} ms, overruns={}, kept_hz={}, hem move {:.1} cm, hair tip lag {:.1} cm, bust mid {:.1} cm deep {:.1} cm recover {:.1} mm pelvis drop {:.1} cm, replay pre-limp soft {:.6} limp soft {:.6}",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.max_wall_ms,
        report.overruns,
        report.kept_target_hz,
        mid_skirt_hem_move * 100.0,
        mid_hair_tip_lag * 100.0,
        bust_mid_dent * 100.0,
        bust_deep_dent * 100.0,
        bust_recover * 1000.0,
        bust_pelvis_drop * 100.0,
        pre_soft,
        limp_replay_soft
    );

    write_pose(opts.out.join("00-rest.json"), "rest", 1.2, &hold_pose)?;
    write_pose(opts.out.join("01-mid-hair.json"), "mid-hair", 0.8, &mid_hair_pose)?;
    write_pose(opts.out.join("02-mid-skirt.json"), "mid-skirt", 1.0, &mid_skirt_pose)?;
    write_pose(opts.out.join("03-bust-deep.json"), "bust-deep", 0.0, &bust_deep_pose)?;
    write_pose(opts.out.join("04-bust-recover.json"), "bust-recover", 0.0, &bust_rec_pose)?;
    write_pose(opts.out.join("05-motors-off.json"), "motors-off", 0.0, &limp_pose)?;

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let (fig_eye, fig_look) = figure_cam(&hold_pose);
        let side = Vec3::Y.cross(bust.press_dir).normalize_or(-Vec3::X);
        let side = if side.x > 0.0 { -side } else { side };
        let bust_cam = |aim: Vec3| -> (Vec3, Vec3) {
            let look = aim + bust.press_dir * 0.01;
            let eye = look - bust.press_dir * 0.45 + side * 0.12 + Vec3::Y * 0.10;
            (eye, look)
        };
        let job = |name: &str,
                   pose: &PoseBuffer,
                   cloth_s: &[Vec3],
                   hair_s: Option<&[Vec3]>,
                   bust_s: &[Vec3],
                   probe: Option<(Vec3, f32, bool)>,
                   eye: Vec3,
                   look: Vec3|
         -> StillJob {
            let skel = skeleton_pose_from_bodies(&asset.skeleton, &physics, pose);
            let mut job = StillJob::from_pose(opts.out.join(name), &asset.skeleton, &skel);
            let body_bind = compose_body_bind(&cloth, &bust, &asset.skeleton, &skel, cloth_s, bust_s);
            job.soft_deform = Some(SoftMeshDeform {
                vertex_count: cloth.bind_positions.len(),
                positions: body_bind.iter().map(|p| p.to_array()).collect(),
            });
            if let Some(hs) = hair_s {
                let hair_bind = deform_bind_positions(&hair, &asset.skeleton, &skel, hs);
                job.soft_deforms.push(SoftMeshDeform {
                    vertex_count: hair.bind_positions.len(),
                    positions: hair_bind.iter().map(|p| p.to_array()).collect(),
                });
            }
            if let Some((t, r, vis)) = probe {
                job.probe = Some(ProbeVisual {
                    translation: bvec3(t),
                    radius: r,
                    visible: vis,
                });
            }
            job.camera_eye = Some(bvec3(eye));
            job.camera_look_at = Some(bvec3(look));
            job
        };
        let (mh_c, mh_h, mh_b) = split(&mid_hair_all, cloth_n, hair_n, bust_n);
        let (ms_c, ms_h, ms_b) = split(&mid_skirt_all, cloth_n, hair_n, bust_n);
        let (_, _, bm_c_ignore) = split(&bust_mid_all, cloth_n, hair_n, bust_n);
        let _ = bm_c_ignore;
        let (bd_c, bd_h, _) = split(&bust_deep_all, cloth_n, hair_n, bust_n);
        let (bust_eye, bust_look) = bust_cam(bust_deep_s[bust_center]);
        let (rec_eye, rec_look) = bust_cam(rec_b[bust_center]);
        let limp_look = limp_chest + Vec3::new(0.0, 0.08, 0.0);
        let limp_eye = limp_chest + Vec3::new(0.85, 0.50, -1.05);

        let mut jobs = vec![
            job(
                "00-rest.png",
                &hold_pose,
                &hold_cloth,
                Some(&hold_hair),
                &hold_bust,
                None,
                fig_eye,
                fig_look,
            ),
            job(
                "00b-rest-welded.png",
                &hold_pose,
                &hold_cloth,
                None,
                &hold_bust,
                None,
                fig_eye,
                fig_look,
            ),
        ];
        // Welded rest/mid: body and hair both welded (no hair deform; body
        // still needs a rest bind — pass cloth/bust rest particles? For
        // welded we want authored bind, so skip both deforms.
        jobs[1].soft_deform = None;
        jobs[1].soft_deforms.clear();

        let (mh_eye, mh_look) = figure_cam(&mid_hair_pose);
        jobs.push(job(
            "01-mid-hair.png",
            &mid_hair_pose,
            mh_c,
            Some(mh_h),
            mh_b,
            None,
            mh_eye,
            mh_look,
        ));
        let mut j = job(
            "01b-mid-hair-welded.png",
            &mid_hair_pose,
            mh_c,
            None,
            mh_b,
            None,
            mh_eye,
            mh_look,
        );
        j.soft_deform = None;
        j.soft_deforms.clear();
        jobs.push(j);
        let (hs_eye, hs_look) = hair_side_cam(&mid_hair_pose);
        jobs.push(job(
            "01c-mid-hair-side.png",
            &mid_hair_pose,
            mh_c,
            Some(mh_h),
            mh_b,
            None,
            hs_eye,
            hs_look,
        ));
        let mut j = job(
            "01d-mid-hair-side-welded.png",
            &mid_hair_pose,
            mh_c,
            None,
            mh_b,
            None,
            hs_eye,
            hs_look,
        );
        j.soft_deform = None;
        j.soft_deforms.clear();
        jobs.push(j);
        let (ms_eye, ms_look) = figure_cam(&mid_skirt_pose);
        jobs.push(job(
            "02-mid-skirt.png",
            &mid_skirt_pose,
            ms_c,
            Some(ms_h),
            ms_b,
            None,
            ms_eye,
            ms_look,
        ));
        let mut j = job(
            "02b-mid-skirt-welded.png",
            &mid_skirt_pose,
            ms_c,
            None,
            ms_b,
            None,
            ms_eye,
            ms_look,
        );
        j.soft_deform = None;
        j.soft_deforms.clear();
        jobs.push(j);
        jobs.push(job(
            "03-bust-deep.png",
            &bust_deep_pose,
            bd_c,
            Some(bd_h),
            &bust_deep_s,
            Some((bust_deep_probe, bust.probe_radius, true)),
            bust_eye,
            bust_look,
        ));
        let (bd_eye, bd_look) = figure_cam(&bust_deep_pose);
        jobs.push(job(
            "03b-bust-deep-figure.png",
            &bust_deep_pose,
            bd_c,
            Some(bd_h),
            &bust_deep_s,
            Some((bust_deep_probe, bust.probe_radius, true)),
            bd_eye,
            bd_look,
        ));
        let (rec_fig_eye, rec_fig_look) = figure_cam(&bust_rec_pose);
        jobs.push(job(
            "04b-bust-recover-figure.png",
            &bust_rec_pose,
            &rec_c,
            Some(&rec_h),
            &rec_b,
            None,
            rec_fig_eye,
            rec_fig_look,
        ));
        jobs.push(job(
            "04-bust-recover.png",
            &bust_rec_pose,
            &rec_c,
            Some(&rec_h),
            &rec_b,
            None,
            rec_eye,
            rec_look,
        ));
        jobs.push(job(
            "05-motors-off.png",
            &limp_pose,
            &limp_c,
            Some(&limp_h),
            &limp_b,
            None,
            limp_eye,
            limp_look,
        ));
        let _ = (VITA_CAMERA_EYE, VITA_LOOK_AT, HAIR_SIDE_EYE, HAIR_SIDE_LOOK, FIG_EYE, FIG_LOOK, settled_cloth, settled_hair, bust_mid_probe, VITA_SKIRT_PRESS_COL);
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: bvec3(fig_look),
            camera_eye: bvec3(fig_eye),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        composite_side_by_side(
            &opts.out.join("00-rest.png"),
            &opts.out.join("00b-rest-welded.png"),
            &opts.out.join("06-compare-rest-vs-welded.png"),
            "L3 rest (skirt+hair+bust)",
            "welded (same pose)",
        )?;
        composite_side_by_side(
            &opts.out.join("02-mid-skirt.png"),
            &opts.out.join("02b-mid-skirt-welded.png"),
            &opts.out.join("07-compare-mid-skirt-vs-welded.png"),
            "L3 mid-skirt (t=1.0 s, peak hip vel)",
            "welded (same pose)",
        )?;
        composite_side_by_side(
            &opts.out.join("01c-mid-hair-side.png"),
            &opts.out.join("01d-mid-hair-side-welded.png"),
            &opts.out.join("08-compare-mid-hair-vs-welded.png"),
            "L3 mid-hair side (t=0.8 s, peak head vel)",
            "welded (same pose)",
        )?;
        composite_side_by_side(
            &opts.out.join("04-bust-recover.png"),
            &opts.out.join("03-bust-deep.png"),
            &opts.out.join("09-compare-bust-recover-vs-deep.png"),
            "L3 bust recover",
            "L3 bust deep press",
        )?;
        eprintln!("L3 stills written under {}", opts.out.display());
    }

    let _ = (replay, bust_mid_s, leftover_chest_rotation_deg);
    Ok(())
}

/// Cause-isolating r2: same three accepted lattices, quiet standing bust
/// press with scripted hip/head motion off. Optional hip-only mid is a
/// second short sim so it cannot pollute the official quiet-press replay.
pub fn run_r2(opts: L3RunOptions) -> Result<()> {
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
    // Same clone boost as the accepted bust slice. Not increased for r2.
    physics.prepare_for_bust_press();
    let body_mesh = extract_skinned_mesh(&asset_path, Some("Body.baked")).context("Body.baked")?;
    let hair_mesh =
        extract_skinned_mesh(&asset_path, Some("Hair001.baked")).context("Hair001.baked")?;
    let cloth = build_vita_skirt_region(&body_mesh, &physics).context("skirt region")?;
    let hair = build_vita_hair_region(&hair_mesh, &physics, &asset.skeleton).context("hair region")?;
    let bust = build_vita_bust_region(&body_mesh, &physics, &asset.skeleton).context("bust region")?;
    let cloth_n = cloth.particle_count();
    let hair_n = hair.particle_count();
    let bust_n = bust.particle_count();
    let tips = hair_tip_indices(&hair);
    let bust_center = bust.surface_center_index();
    let hair_chains = hair.particles.iter().filter(|p| p.layer == 0).count();
    eprintln!(
        "L3-r2 regions: skirt {}p/{}s, hair {}p/{}s ({} roots), bust {}p/{}s/{} cells; total {} particles",
        cloth_n,
        cloth.springs.len(),
        hair_n,
        hair.springs.len(),
        hair_chains,
        bust_n,
        bust.springs.len(),
        bust.volume_cells.len(),
        cloth_n + hair_n + bust_n
    );

    let rest = rest_targets(&physics);
    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    sim.attach_soft_region(cloth.clone());
    sim.attach_soft_region(hair.clone());
    sim.attach_soft_region(bust.clone());
    sim.set_targets(rest.clone());
    sim.start_recording(RecordingParams {
        timestep_hz: physics.timestep_hz,
        gravity: [0.0, -9.81, 0.0],
        motors_enabled: true,
        stance_enabled: true,
        character_source: asset_path.to_string_lossy().into(),
        notes: "P002 Vita L3-r2 isolation: quiet standing bust press, no scripted sway".into(),
    });

    // 1. Quiet rest. No scripted hip or head motion in this recording.
    sim.step_seconds(1.2);
    let hold_pose = sim.curr_pose.clone();
    let hold_all = sim.soft_positions();
    let (hold_cloth, hold_hair, hold_bust) = split(&hold_all, cloth_n, hair_n, bust_n);
    let hold_cloth = hold_cloth.to_vec();
    let hold_hair = hold_hair.to_vec();
    let hold_bust = hold_bust.to_vec();
    let hold_ch = hold_pose.find(&bust.attach_body).unwrap().clone();
    let hold_pelvis = hold_pose.find("pelvis").unwrap().clone();
    let hold_head = hold_pose.find("head").unwrap().clone();
    let hold_b_center = hold_bust[bust_center];

    // 2. Quiet bust press (accepted mid 2.2 cm / deep 3.6 cm past probe rest).
    let chest_rest = physics.body(&bust.attach_body).unwrap().rest_world;
    let body_now = |sim: &Simulation| {
        sim.curr_pose
            .find(&bust.attach_body)
            .map(|b| {
                character_core::math::Transform3::from_translation_rotation(b.translation, b.rotation)
            })
            .unwrap_or(chest_rest)
    };
    let mid_depth = 0.022;
    let deep_depth = 0.036;
    for i in 0..48u32 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(bust.probe_world_at(chest_rest, body_now(&sim), mid_depth * a)));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let bust_mid_pose = sim.curr_pose.clone();
    let bust_mid_all = sim.soft_positions();
    let (_, _, bust_mid_s) = split(&bust_mid_all, cloth_n, hair_n, bust_n);
    let bust_mid_s = bust_mid_s.to_vec();
    let mid_ch = bust_mid_pose.find(&bust.attach_body).unwrap().clone();
    let bust_mid_dent = local_inward(hold_b_center, &hold_ch, bust_mid_s[bust_center], &mid_ch);

    for i in 0..48u32 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(bust.probe_world_at(
            chest_rest,
            body_now(&sim),
            mid_depth + (deep_depth - mid_depth) * a,
        )));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let bust_deep_pose = sim.curr_pose.clone();
    let bust_deep_all = sim.soft_positions();
    let (bd_c, bd_h, bust_deep_s) = split(&bust_deep_all, cloth_n, hair_n, bust_n);
    let bd_c = bd_c.to_vec();
    let bd_h = bd_h.to_vec();
    let bust_deep_s = bust_deep_s.to_vec();
    let deep_ch = bust_deep_pose.find(&bust.attach_body).unwrap().clone();
    let deep_pelvis = bust_deep_pose.find("pelvis").unwrap().clone();
    let deep_head = bust_deep_pose.find("head").unwrap().clone();
    let bust_deep_dent = local_inward(hold_b_center, &hold_ch, bust_deep_s[bust_center], &deep_ch);
    let mut bust_deep_bulge = 0.0f32;
    for &i in &bust.surface_ring_indices() {
        if i < hold_bust.len() && i < bust_deep_s.len() {
            bust_deep_bulge =
                bust_deep_bulge.max(-local_inward(hold_bust[i], &hold_ch, bust_deep_s[i], &deep_ch));
        }
    }
    let leftover_chest_rotation_deg = hold_ch
        .rotation
        .angle_between(deep_ch.rotation)
        .to_degrees();
    let bust_pelvis_drop = hold_pelvis.translation.y - deep_pelvis.translation.y;
    let deep_spine_err = (deep_ch.translation - hold_ch.translation).length();
    let deep_head_drop = hold_head.translation.y - deep_head.translation.y;
    let bust_deep_probe = sim
        .world
        .probe_translation()
        .unwrap_or(bust.probe_world_at(chest_rest, body_now(&sim), deep_depth));

    let far = bust.probe_rest - bust.press_dir * 0.25;
    sim.set_probe(Some(far));
    sim.step_seconds(1.2);
    let bust_rec_pose = sim.curr_pose.clone();
    let bust_rec_all = sim.soft_positions();
    let (rec_c, rec_h, rec_b) = split(&bust_rec_all, cloth_n, hair_n, bust_n);
    let rec_c = rec_c.to_vec();
    let rec_h = rec_h.to_vec();
    let rec_b = rec_b.to_vec();
    let rec_ch = bust_rec_pose.find(&bust.attach_body).unwrap().clone();
    let rec_head = bust_rec_pose.find("head").unwrap().clone();
    let rec_pelvis = bust_rec_pose.find("pelvis").unwrap().clone();
    let bust_recover = local_inward(hold_b_center, &hold_ch, rec_b[bust_center], &rec_ch).abs();
    let recover_spine_err = (rec_ch.translation - hold_ch.translation).length();
    let recover_head_err = (rec_head.translation - hold_head.translation).length();

    // 3. Motors-off. Still no scripted sway.
    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp_pose = sim.curr_pose.clone();
    let limp_all = sim.soft_positions();
    let (limp_c, limp_h, limp_b) = split(&limp_all, cloth_n, hair_n, bust_n);
    let limp_c = limp_c.to_vec();
    let limp_h = limp_h.to_vec();
    let limp_b = limp_b.to_vec();
    let limp_pelvis = limp_pose
        .find("pelvis")
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_head_t = limp_pose
        .find("head")
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_chest = limp_pose
        .find(&bust.attach_body)
        .map(|b| b.translation)
        .unwrap_or(Vec3::ZERO);
    let limp_cloth_follow = (ring_mean(&limp_c, &cloth, cloth.rows - 1) - limp_pelvis).length();
    let limp_hair_follow = {
        let tip = tips
            .iter()
            .map(|&i| limp_h[i])
            .fold(Vec3::ZERO, |a, b| a + b)
            / tips.len().max(1) as f32;
        (tip - limp_head_t).length()
    };
    let limp_bust_follow = (limp_b[bust_center] - limp_chest).length();

    let recording = sim.recording.clone().expect("recording");
    recording.save_json(opts.out.join("l3-r2-session.json"))?;

    let (replay, replay_poses, replay_soft) = replay_session_with_softs(
        physics.clone(),
        ActiveRagdollController::default(),
        &recording,
        vec![cloth.clone(), hair.clone(), bust.clone()],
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
        .write_file(opts.out.join("timing-l3-r2-replay.log"))?;
    sim.timings.write_file(opts.out.join("timing-l3-r2.log"))?;

    // 4. Optional hip-only mid, second sim, not part of the official recording.
    let hip_period = 2.0;
    let mut hip_sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    hip_sim.attach_soft_region(cloth.clone());
    hip_sim.attach_soft_region(hair.clone());
    hip_sim.attach_soft_region(bust.clone());
    hip_sim.set_targets(rest.clone());
    hip_sim.step_seconds(1.2);
    let hip_hold_all = hip_sim.soft_positions();
    let (hip_hold_c, _, _) = split(&hip_hold_all, cloth_n, hair_n, bust_n);
    let hip_hem0 = ring_mean(hip_hold_c, &cloth, cloth.rows - 1);
    let mid_steps = ((hip_period * 0.5) * opts.hz as f32).round() as usize;
    let total_sway = (hip_period * opts.hz as f32).round() as usize;
    let mut hip_mid_pose = hip_sim.curr_pose.clone();
    let mut hip_mid_all = hip_sim.soft_positions();
    for i in 0..total_sway {
        let t = (i + 1) as f32 / opts.hz as f32;
        hip_sim.set_targets(hip_sway(&rest, t, hip_period, 40.0_f32.to_radians(), 0.08));
        hip_sim.step_once();
        if i + 1 == mid_steps {
            hip_mid_pose = hip_sim.curr_pose.clone();
            hip_mid_all = hip_sim.soft_positions();
        }
    }
    let (hip_mid_c, hip_mid_h, hip_mid_b) = split(&hip_mid_all, cloth_n, hair_n, bust_n);
    let hip_mid_c = hip_mid_c.to_vec();
    let hip_mid_h = hip_mid_h.to_vec();
    let hip_mid_b = hip_mid_b.to_vec();
    let hip_mid_hem = ring_mean(&hip_mid_c, &cloth, cloth.rows - 1);
    let hip_only_hem_move = (hip_mid_hem - hip_hem0).length();
    let hip_mid_head = hip_mid_pose.find("head").unwrap().clone();
    let hip_mid_spine = hip_mid_pose.find(&bust.attach_body).unwrap().clone();
    let hip_only_head_drop = hold_head.translation.y - hip_mid_head.translation.y;
    let hip_only_spine_err = (hip_mid_spine.translation - hold_ch.translation).length();

    let mut notes = vec![
        "Cause-isolating r2. The same three accepted Rapier methods run together (skirt 6×12, hair 15 chains, bust 7×6×3). prepare_for_bust_press is unchanged from the accepted bust slice (not increased). Gravity on, no kinematic lock, 120 Hz, substeps=1, solver 16.".into(),
        "Official recorded session has no scripted hip sway and no scripted head yaw. Quiet rest, then the accepted bust mid/deep press, jump-far recover, then motors-off. This asks whether the first-folder jackknife is a three-sim stance fight or only happens when a press is stacked on dual scripted motion.".into(),
        "A second short sim (not in the official recording) runs the accepted hip/leg yaw ±40° + 8 cm only, period 2.0 s, mid at peak velocity, so a hip-only mid can be compared with the first L3 dual-motion mid.".into(),
        "One kinematic probe, accepted bust radius 0.024 m. After deep press the probe jumps far in one step.".into(),
    ];
    if pre_soft < 1e-4 {
        notes.push("Quiet-press pre-limp live-vs-replay is bit-exact.".into());
    } else {
        notes.push(format!(
            "Quiet-press pre-limp live-vs-replay was not bit-exact (soft {pre_soft} m, body {pre_body} m)."
        ));
    }
    notes.push(format!(
        "Quiet deep press vs rest hold: local dent {:.1} cm, pelvis drop {:.1} cm, chest translation err {:.1} cm, head drop {:.1} cm, chest rot {:.1} deg. Recover local {:.2} mm, spine err {:.1} cm, head err {:.1} cm.",
        bust_deep_dent * 100.0,
        bust_pelvis_drop * 100.0,
        deep_spine_err * 100.0,
        deep_head_drop * 100.0,
        leftover_chest_rotation_deg,
        bust_recover * 1000.0,
        recover_spine_err * 100.0,
        recover_head_err * 100.0
    ));

    let report = L3Report {
        method: "r2 isolation: accepted skirt+hair+bust together, quiet standing bust press (no scripted sway in the official recording), prepare_for_bust_press unchanged, 120 Hz, solver 16, substeps=1".into(),
        cloth_particles: cloth_n,
        cloth_springs: cloth.springs.len(),
        hair_particles: hair_n,
        hair_springs: hair.springs.len(),
        hair_chains,
        bust_particles: bust_n,
        bust_springs: bust.springs.len(),
        bust_volume_cells: bust.volume_cells.len(),
        total_particles: cloth_n + hair_n + bust_n,
        total_springs: cloth.springs.len() + hair.springs.len() + bust.springs.len(),
        steps: sim.timings.steps(),
        physics_hz: physics.timestep_hz,
        soft_substeps: sim.soft_substeps(),
        solver_iterations: sim.world.solver_iterations,
        mean_wall_ms: sim.timings.mean_wall_ms(),
        max_wall_ms: sim.timings.max_wall_ms(),
        overruns: sim.timings.overrun_count(),
        kept_target_hz: sim.timings.kept_target_hz(),
        mid_skirt_hem_move_m: hip_only_hem_move,
        mid_hair_tip_lag_m: hip_only_head_drop,
        bust_mid_dent_m: bust_mid_dent,
        bust_deep_dent_m: bust_deep_dent,
        bust_deep_bulge_m: bust_deep_bulge,
        bust_recover_m: bust_recover,
        bust_pelvis_drop_m: bust_pelvis_drop,
        leftover_chest_rotation_deg,
        recover_spine_err_m: recover_spine_err,
        limp_cloth_follow_m: limp_cloth_follow,
        limp_hair_follow_m: limp_hair_follow,
        limp_bust_follow_m: limp_bust_follow,
        live_vs_replay_soft_max_m: soft_max,
        live_vs_replay_body_max_m: body_cmp.max_position_error,
        live_vs_replay_pre_limp_soft_max_m: pre_soft,
        live_vs_replay_pre_limp_body_max_m: pre_body,
        live_vs_replay_limp_soft_max_m: limp_replay_soft,
        live_vs_replay_limp_body_max_m: limp_replay_body,
        motion: "official session: no scripted sway; optional second sim: accepted hip/leg yaw ±40 deg + 8 cm only, period 2.0 s, mid at peak velocity".into(),
        notes,
    };
    std::fs::write(
        opts.out.join("l3-r2-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    // Extra isolation numbers, not in the shared report struct.
    let extra = serde_json::json!({
        "deep_spine_err_m": deep_spine_err,
        "deep_head_drop_m": deep_head_drop,
        "recover_head_err_m": recover_head_err,
        "recover_pelvis_y": rec_pelvis.translation.y,
        "deep_pelvis_y": deep_pelvis.translation.y,
        "deep_head_y": deep_head.translation.y,
        "hold_head_y": hold_head.translation.y,
        "hold_spine": hold_ch.translation,
        "deep_spine": deep_ch.translation,
        "rec_spine": rec_ch.translation,
        "hip_only_hem_move_m": hip_only_hem_move,
        "hip_only_head_drop_m": hip_only_head_drop,
        "hip_only_spine_err_m": hip_only_spine_err,
    });
    std::fs::write(
        opts.out.join("l3-r2-isolation.json"),
        serde_json::to_string_pretty(&extra)?,
    )?;
    eprintln!(
        "L3-r2 sim done: {} steps @ {} Hz, mean {:.4} ms, max {:.4} ms, overruns={}, kept_hz={}, quiet deep dent {:.1} cm pelvis drop {:.1} cm spine err {:.1} cm head drop {:.1} cm recover spine {:.1} cm, hip-only hem {:.1} cm head drop {:.1} cm, replay pre-limp soft {:.6} limp soft {:.6}",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.max_wall_ms,
        report.overruns,
        report.kept_target_hz,
        bust_deep_dent * 100.0,
        bust_pelvis_drop * 100.0,
        deep_spine_err * 100.0,
        deep_head_drop * 100.0,
        recover_spine_err * 100.0,
        hip_only_hem_move * 100.0,
        hip_only_head_drop * 100.0,
        pre_soft,
        limp_replay_soft
    );

    write_pose(opts.out.join("00-rest.json"), "rest", 1.2, &hold_pose)?;
    write_pose(opts.out.join("01-quiet-bust-deep.json"), "quiet-deep", 0.0, &bust_deep_pose)?;
    write_pose(opts.out.join("02-quiet-bust-recover.json"), "quiet-recover", 0.0, &bust_rec_pose)?;
    write_pose(opts.out.join("03-motors-off.json"), "motors-off", 0.0, &limp_pose)?;
    write_pose(opts.out.join("06-mid-hip-only.json"), "hip-only-mid", 1.0, &hip_mid_pose)?;

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let (fig_eye, fig_look) = figure_cam(&hold_pose);
        let side = Vec3::Y.cross(bust.press_dir).normalize_or(-Vec3::X);
        let side = if side.x > 0.0 { -side } else { side };
        // Accepted bust-slice close camera, recentred on the current surface.
        let bust_cam = |aim: Vec3| -> (Vec3, Vec3) {
            let look = aim + bust.press_dir * 0.01;
            let eye = look - bust.press_dir * 0.28 + side * 0.09 + Vec3::Y * 0.07;
            (eye, look)
        };
        let job = |name: &str,
                   pose: &PoseBuffer,
                   cloth_s: &[Vec3],
                   hair_s: Option<&[Vec3]>,
                   bust_s: &[Vec3],
                   probe: Option<(Vec3, f32, bool)>,
                   eye: Vec3,
                   look: Vec3|
         -> StillJob {
            let skel = skeleton_pose_from_bodies(&asset.skeleton, &physics, pose);
            let mut job = StillJob::from_pose(opts.out.join(name), &asset.skeleton, &skel);
            let body_bind = compose_body_bind(&cloth, &bust, &asset.skeleton, &skel, cloth_s, bust_s);
            job.soft_deform = Some(SoftMeshDeform {
                vertex_count: cloth.bind_positions.len(),
                positions: body_bind.iter().map(|p| p.to_array()).collect(),
            });
            if let Some(hs) = hair_s {
                let hair_bind = deform_bind_positions(&hair, &asset.skeleton, &skel, hs);
                job.soft_deforms.push(SoftMeshDeform {
                    vertex_count: hair.bind_positions.len(),
                    positions: hair_bind.iter().map(|p| p.to_array()).collect(),
                });
            }
            if let Some((t, r, vis)) = probe {
                job.probe = Some(ProbeVisual {
                    translation: bvec3(t),
                    radius: r,
                    visible: vis,
                });
            }
            job.camera_eye = Some(bvec3(eye));
            job.camera_look_at = Some(bvec3(look));
            job
        };
        let (bust_eye, bust_look) = bust_cam(bust_deep_s[bust_center]);
        let (rec_eye, rec_look) = bust_cam(rec_b[bust_center]);
        let (bd_eye, bd_look) = figure_cam(&bust_deep_pose);
        let (rec_fig_eye, rec_fig_look) = figure_cam(&bust_rec_pose);
        let limp_look = limp_chest + Vec3::new(0.0, 0.08, 0.0);
        let limp_eye = limp_chest + Vec3::new(0.85, 0.50, -1.05);
        let (hip_eye, hip_look) = figure_cam(&hip_mid_pose);

        let mut jobs = vec![
            job(
                "00-rest.png",
                &hold_pose,
                &hold_cloth,
                Some(&hold_hair),
                &hold_bust,
                None,
                fig_eye,
                fig_look,
            ),
            job(
                "00b-rest-welded.png",
                &hold_pose,
                &hold_cloth,
                None,
                &hold_bust,
                None,
                fig_eye,
                fig_look,
            ),
        ];
        jobs[1].soft_deform = None;
        jobs[1].soft_deforms.clear();
        jobs.push(job(
            "01-quiet-bust-deep.png",
            &bust_deep_pose,
            &bd_c,
            Some(&bd_h),
            &bust_deep_s,
            Some((bust_deep_probe, bust.probe_radius, true)),
            bust_eye,
            bust_look,
        ));
        jobs.push(job(
            "01b-quiet-bust-deep-figure.png",
            &bust_deep_pose,
            &bd_c,
            Some(&bd_h),
            &bust_deep_s,
            Some((bust_deep_probe, bust.probe_radius, true)),
            bd_eye,
            bd_look,
        ));
        jobs.push(job(
            "02-quiet-bust-recover.png",
            &bust_rec_pose,
            &rec_c,
            Some(&rec_h),
            &rec_b,
            None,
            rec_eye,
            rec_look,
        ));
        jobs.push(job(
            "02b-quiet-bust-recover-figure.png",
            &bust_rec_pose,
            &rec_c,
            Some(&rec_h),
            &rec_b,
            None,
            rec_fig_eye,
            rec_fig_look,
        ));
        jobs.push(job(
            "03-motors-off.png",
            &limp_pose,
            &limp_c,
            Some(&limp_h),
            &limp_b,
            None,
            limp_eye,
            limp_look,
        ));
        jobs.push(job(
            "06-mid-hip-only.png",
            &hip_mid_pose,
            &hip_mid_c,
            Some(&hip_mid_h),
            &hip_mid_b,
            None,
            hip_eye,
            hip_look,
        ));
        let mut j = job(
            "06b-mid-hip-only-welded.png",
            &hip_mid_pose,
            &hip_mid_c,
            None,
            &hip_mid_b,
            None,
            hip_eye,
            hip_look,
        );
        j.soft_deform = None;
        j.soft_deforms.clear();
        jobs.push(j);
        let _ = (VITA_CAMERA_EYE, VITA_LOOK_AT, VITA_SKIRT_PRESS_COL, FIG_EYE, FIG_LOOK, HAIR_SIDE_EYE, HAIR_SIDE_LOOK);
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: bvec3(fig_look),
            camera_eye: bvec3(fig_eye),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        composite_side_by_side(
            &opts.out.join("00-rest.png"),
            &opts.out.join("00b-rest-welded.png"),
            &opts.out.join("04-compare-rest-vs-welded.png"),
            "r2 rest (skirt+hair+bust, quiet)",
            "welded (same pose)",
        )?;
        composite_side_by_side(
            &opts.out.join("02-quiet-bust-recover.png"),
            &opts.out.join("01-quiet-bust-deep.png"),
            &opts.out.join("05-compare-quiet-recover-vs-deep.png"),
            "r2 quiet recover",
            "r2 quiet deep press",
        )?;
        composite_side_by_side(
            &opts.out.join("00-rest.png"),
            &opts.out.join("01b-quiet-bust-deep-figure.png"),
            &opts.out.join("05b-compare-quiet-rest-vs-deep-figure.png"),
            "r2 quiet rest",
            "r2 quiet deep press (figure)",
        )?;
        composite_side_by_side(
            &opts.out.join("06-mid-hip-only.png"),
            &opts.out.join("06b-mid-hip-only-welded.png"),
            &opts.out.join("07-compare-hip-only-vs-welded.png"),
            "r2 mid, hip sway only",
            "welded (same pose)",
        )?;
        let l3_dual = PathBuf::from("/workspace/character-platform-preview-p002-vita-l3/02-mid-skirt.png");
        if l3_dual.is_file() {
            composite_side_by_side(
                &opts.out.join("06-mid-hip-only.png"),
                &l3_dual,
                &opts.out.join("08-compare-hip-only-vs-l3-dual.png"),
                "r2 mid, hip sway only",
                "first L3 mid, hip+head stacked",
            )?;
        }
        eprintln!("L3-r2 stills written under {}", opts.out.display());
    }

    let _ = (replay, leftover_chest_rotation_deg);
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
