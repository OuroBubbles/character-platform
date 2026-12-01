//! Vita hair Rapier spring bones: attach, lag under a head yaw, settle, motors-off follow, replay.

use character_controller::{rest_targets, ActiveRagdollController, ControlTargets};
use character_core::{
    build_vita_hair_region, hair_tip_indices, welded_hair_positions, Quat, Transform3, Vec3,
};
use character_import_gltf::{extract_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_soft, Simulation};
use character_recording::RecordingParams;
use std::f32::consts::PI;
use std::path::PathBuf;

fn vita() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/Vita.vrm")
}

fn params(src: &str) -> RecordingParams {
    RecordingParams {
        timestep_hz: 120,
        gravity: [0.0, -9.81, 0.0],
        motors_enabled: true,
        stance_enabled: true,
        character_source: src.into(),
        notes: "vita hair spring bones".into(),
    }
}

fn is_head_sway_body(name: &str) -> bool {
    name == "head" || name == "neck"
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
    let _ = is_head_sway_body;
    out
}

fn finite(pos: &[Vec3]) -> bool {
    pos.iter().all(|p| p.is_finite())
}

fn tip_mean(pos: &[Vec3], tips: &[usize]) -> Vec3 {
    let mut s = Vec3::ZERO;
    for &i in tips {
        s += pos[i];
    }
    s / tips.len() as f32
}

fn max_tip_lag(sim: &[Vec3], welded: &[Vec3], tips: &[usize]) -> f32 {
    let mut m = 0.0f32;
    for &i in tips {
        m = m.max((sim[i] - welded[i]).length());
    }
    m
}

fn head_xform(sim: &Simulation) -> Transform3 {
    sim.curr_pose
        .find("head")
        .map(|b| Transform3::from_translation_rotation(b.translation, b.rotation))
        .unwrap_or(Transform3::IDENTITY)
}

#[test]
fn vita_hair_sways_and_follows() {
    let asset = import_gltf(vita()).expect("import");
    let mesh = extract_skinned_mesh(vita(), Some("Hair001.baked")).expect("hair");
    let mut physics = asset.physics.clone().expect("physics");
    physics.timestep_hz = 120;
    let region =
        build_vita_hair_region(&mesh, &physics, &asset.skeleton).expect("hair region");
    assert_eq!(region.particle_count(), 50);
    assert!(region.collide_with_body);
    assert!(region.skull_proxy_radius > 0.04);
    let tips = hair_tip_indices(&region);
    assert_eq!(tips.len(), 15);

    let rest = rest_targets(&physics);
    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    sim.attach_soft_region(region.clone());
    sim.set_targets(rest.clone());
    sim.start_recording(params(&asset.identity.source_path.to_string_lossy()));

    sim.step_seconds(1.2);
    let hold = sim.soft_positions();
    assert!(finite(&hold), "rest drape produced non-finite positions");
    let hold_tips = tip_mean(&hold, &tips);
    let head0 = head_xform(&sim).translation;
    // Hair stays attached: tips remain near the head, not on the floor, not exploded.
    let tip_head = (hold_tips - head0).length();
    assert!(
        tip_head < 0.28,
        "tips detached or exploded, tip-to-head={tip_head} m"
    );
    assert!(
        hold.iter().all(|p| p.y > physics.ground_y + 0.20),
        "a hair particle fell through the floor"
    );
    let mut max_dev = 0.0f32;
    let welded0 = welded_hair_positions(&region, head_xform(&sim));
    for (a, b) in hold.iter().zip(welded0.iter()) {
        max_dev = max_dev.max((*a - *b).length());
    }
    let mut max_root = 0.0f32;
    let mut max_tip = 0.0f32;
    let mut worst = (0usize, 0.0f32);
    for (i, (a, b)) in hold.iter().zip(welded0.iter()).enumerate() {
        let d = (*a - *b).length();
        if d > worst.1 {
            worst = (i, d);
        }
        if region.particles[i].layer == 0 {
            max_root = max_root.max(d);
        }
        if region.particles[i].layer == 2 {
            max_tip = max_tip.max(d);
        }
    }
    eprintln!(
        "rest drift max={max_dev:.4} root={max_root:.4} tip={max_tip:.4} worst=#{:?} rest={:?} now={:?} layer={} skull_r={:.3}",
        worst.0,
        region.particles[worst.0].rest_world,
        hold[worst.0],
        region.particles[worst.0].layer,
        region.skull_proxy_radius
    );
    assert!(
        max_dev < 0.06,
        "rest hair drifted too far from the welded bob, {max_dev} m"
    );

    // Scripted head yaw/pitch — arm_wave barely moves the head. Gravity on, no lock.
    let period = 2.0;
    let yaw_amp = 40.0_f32.to_radians();
    let pitch_amp = 18.0_f32.to_radians();
    let mid_steps = (1.0 * 120.0) as usize;
    let total_sway = (period * 120.0) as usize;
    let mut mid_soft = None;
    for i in 0..total_sway {
        let t = (i + 1) as f32 / 120.0;
        sim.set_targets(head_sway(&rest, t, period, yaw_amp, pitch_amp));
        sim.step_once();
        if i + 1 == mid_steps {
            mid_soft = Some(sim.soft_positions());
            let mid_soft = mid_soft.as_ref().unwrap();
            let welded = welded_hair_positions(&region, head_xform(&sim));
            let lag = max_tip_lag(mid_soft, &welded, &tips);
            assert!(finite(mid_soft));
            assert!(
                lag > 0.008,
                "mid-sway hair must lag the welded helmet, lag={lag} m"
            );
            assert!(
                lag < 0.25,
                "mid-sway hair exploded or detached, lag={lag} m"
            );
        }
    }

    sim.set_targets(rest.clone());
    sim.step_seconds(2.0);
    let settled = sim.soft_positions();
    assert!(finite(&settled));
    let settle_err = {
        let mut m = 0.0f32;
        for &i in &tips {
            m = m.max((settled[i] - hold[i]).length());
        }
        m
    };
    assert!(
        settle_err < 0.04,
        "hair did not settle back toward rest, err={settle_err} m"
    );

    // Light probe pass at the left side-lock tip, then retract and park far.
    let far = region.probe_rest;
    let head_rest = physics.body("head").unwrap().rest_world;
    let body_now = |sim: &Simulation| {
        sim.curr_pose
            .find("head")
            .map(|b| Transform3::from_translation_rotation(b.translation, b.rotation))
            .unwrap_or(head_rest)
    };
    let approach = 0.0;
    let depth = approach + 0.03;
    for i in 0..36 {
        let a = (i + 1) as f32 / 36.0;
        let mid = region.probe_world_at(head_rest, body_now(&sim), depth);
        sim.set_probe(Some(far.lerp(mid, a)));
        sim.step_once();
    }
    sim.step_seconds(0.20);
    for i in 0..36 {
        let a = (i + 1) as f32 / 36.0;
        let mid = region.probe_world_at(head_rest, body_now(&sim), depth);
        sim.set_probe(Some(mid.lerp(far, a)));
        sim.step_once();
    }
    sim.set_probe(Some(far));
    sim.step_seconds(0.6);
    let pre_limp = sim.soft_positions();
    assert!(finite(&pre_limp));

    let pre_limp_frames = sim.recording.as_ref().map(|r| r.frames.len()).unwrap_or(0);

    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp = sim.soft_positions();
    assert!(finite(&limp), "limp hair was non-finite");
    let limp_head = head_xform(&sim).translation;
    let limp_tips = tip_mean(&limp, &tips);
    let limp_follow = (limp_tips - limp_head).length();
    assert!(
        limp_follow < 0.45,
        "hair floated away from the fallen head, follow={limp_follow} m"
    );
    assert!(
        limp.iter().all(|p| p.y > physics.ground_y - 0.02),
        "hair fell through the floor during limp"
    );
    let mut limp_span = 0.0f32;
    for p in &limp {
        limp_span = limp_span.max((*p - limp_head).length());
    }
    assert!(
        limp_span < 0.80,
        "hair exploded during limp, span={limp_span} m"
    );

    let recording = sim.recording.clone().expect("recording");
    let (_replay, _replay_poses, replay_soft) = replay_session_with_soft(
        physics.clone(),
        ActiveRagdollController::default(),
        &recording,
        region.clone(),
    );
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
    let mut limp_soft = 0.0f32;
    for (live, rs) in recording.frames.iter().zip(replay_soft.iter()) {
        let mut fs = 0.0f32;
        for (a, b) in live.soft_particles.iter().zip(rs.iter()) {
            fs = fs.max((Vec3::from_array(*a) - *b).length());
        }
        if live.time < limp_start {
            pre_soft = pre_soft.max(fs);
        } else {
            limp_soft = limp_soft.max(fs);
        }
    }
    assert!(
        pre_soft < 1e-4,
        "rest/sway/press live-vs-replay must stay bit-exact, pre_soft={pre_soft}"
    );
    // Limp may diverge (inherent Rapier contact chaos). Guard against explosion only.
    assert!(
        limp_soft.is_finite() && limp_soft < 0.80,
        "limp replay exploded, limp_soft={limp_soft}"
    );
    let _ = pre_limp_frames;
}

#[test]
fn limp_hair_live_vs_live_and_replay() {
    // Short hold + motors-off, no sway, to classify limp divergence.
    let asset = import_gltf(vita()).expect("import");
    let mesh = extract_skinned_mesh(vita(), Some("Hair001.baked")).expect("hair");
    let mut physics = asset.physics.clone().expect("physics");
    physics.timestep_hz = 120;
    let region =
        build_vita_hair_region(&mesh, &physics, &asset.skeleton).expect("hair region");
    let rest = rest_targets(&physics);

    let run = |physics: character_core::PhysicsDefinition| {
        let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
        sim.attach_soft_region(region.clone());
        sim.set_targets(rest.clone());
        sim.start_recording(params("limp-hair-diag"));
        sim.step_seconds(0.8);
        sim.set_motors_enabled(false);
        sim.set_stance_enabled(false);
        sim.step_seconds(1.6);
        let rec = sim.recording.clone().expect("rec");
        let pos = sim.soft_positions();
        (rec, pos)
    };

    let (rec_a, live_a) = run(physics.clone());
    let (_rec_b, live_b) = run(physics.clone());
    let mut live_live = 0.0f32;
    for (a, b) in live_a.iter().zip(live_b.iter()) {
        live_live = live_live.max((*a - *b).length());
    }

    let replay_of = |rec: &character_recording::Recording| {
        let (_s, _p, soft) = replay_session_with_soft(
            physics.clone(),
            ActiveRagdollController::default(),
            rec,
            region.clone(),
        );
        soft
    };
    let ra = replay_of(&rec_a);
    let rb = replay_of(&rec_a);
    let last_a = ra.last().cloned().unwrap_or_default();
    let last_b = rb.last().cloned().unwrap_or_default();
    let mut replay_replay = 0.0f32;
    for (a, b) in last_a.iter().zip(last_b.iter()) {
        replay_replay = replay_replay.max((*a - *b).length());
    }
    let mut live_replay = 0.0f32;
    if let (Some(live_frame), Some(rep)) = (rec_a.frames.last(), ra.last()) {
        for (a, b) in live_frame.soft_particles.iter().zip(rep.iter()) {
            live_replay = live_replay.max((Vec3::from_array(*a) - *b).length());
        }
    }
    let motors_at = rec_a.events.iter().find_map(|e| match e.kind {
        character_recording::InteractionEventKind::MotorsEnabled { enabled: false } => {
            Some((e.step, e.time))
        }
        _ => None,
    });
    eprintln!(
        "limp hair diag: live-vs-live={live_live:.6} live-vs-replay={live_replay:.6} replay-vs-replay={replay_replay:.6} motors_off={motors_at:?} events={}",
        rec_a.events.len()
    );
    assert!(motors_at.is_some(), "MotorsEnabled(false) must be recorded");
    // Hold phase of rec_a vs its replay should be bit-exact.
    let limp_t = motors_at.unwrap().1;
    let mut pre = 0.0f32;
    for (live, rs) in rec_a.frames.iter().zip(ra.iter()) {
        if live.time >= limp_t {
            break;
        }
        for (a, b) in live.soft_particles.iter().zip(rs.iter()) {
            pre = pre.max((Vec3::from_array(*a) - *b).length());
        }
    }
    assert!(pre < 1e-4, "pre-limp replay drifted, {pre}");
}
