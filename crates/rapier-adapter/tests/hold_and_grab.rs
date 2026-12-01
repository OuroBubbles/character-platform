use character_controller::ActiveRagdollController;
use character_core::math::Vec3;
use character_import_gltf::import_gltf;
use character_rapier_adapter::{replay_from_events, GrabCommand, Simulation};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};

fn sample_glb() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/samples/MPFB2-Adult.glb")
}

fn load_sim(motors: bool, stance: bool) -> Simulation {
    let asset = import_gltf(sample_glb()).expect("import");
    let def = asset.physics.expect("physics definition");
    let controller = ActiveRagdollController {
        motors_enabled: motors,
        stance_enabled: stance,
    };
    Simulation::new(def, controller)
}

fn recording_params(sim: &Simulation, notes: &str) -> RecordingParams {
    RecordingParams {
        timestep_hz: sim.def.timestep_hz,
        gravity: sim.def.gravity.to_array(),
        motors_enabled: sim.controller.motors_enabled,
        stance_enabled: sim.controller.stance_enabled,
        character_source: "MPFB2-Adult.glb".into(),
        notes: notes.into(),
    }
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Scripted wrist pull used by tests and the Prototype 001 stills.
pub fn grab_target_at(start: Vec3, t: f32, duration: f32) -> Vec3 {
    let u = smoothstep(t / duration);
    let delta = Vec3::new(0.12, 0.38, 0.32);
    start + delta * u
}

#[test]
fn physics_holds_pose_under_motors() {
    let mut sim = load_sim(true, true);
    let rest_pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    let rest_head = sim.curr_pose.find("head").unwrap().translation;
    sim.step_seconds(1.5);
    let pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    let head = sim.curr_pose.find("head").unwrap().translation;
    let drop = rest_pelvis.y - pelvis.y;
    let head_drop = rest_head.y - head.y;
    assert!(
        drop.abs() < 0.12 && head_drop.abs() < 0.18,
        "pose not held: pelvis drop {drop:.3} head drop {head_drop:.3}"
    );
}

#[test]
fn motors_off_character_settles_down() {
    let mut held = load_sim(true, true);
    held.step_seconds(1.0);
    let held_head = held.curr_pose.find("head").unwrap().translation.y;

    let mut limp = load_sim(false, false);
    limp.step_seconds(1.0);
    let limp_head = limp.curr_pose.find("head").unwrap().translation.y;
    assert!(
        limp_head < held_head - 0.15,
        "collapse was not visible: limp head y={limp_head:.3} held y={held_head:.3}"
    );
}

#[test]
fn grab_is_constraint_not_teleport_and_chain_responds() {
    let mut sim = load_sim(true, true);
    sim.step_seconds(0.5);
    let start = sim.curr_pose.find("hand_l").unwrap().translation;
    let rest_hand = start;
    let rest_upper = sim.curr_pose.find("upperarm_l").unwrap().translation;
    let rest_spine = sim.curr_pose.find("spine_03").unwrap().rotation;

    let duration = 1.2;
    let steps = (duration / sim.dt()).ceil() as u32;
    let mut last_hand = start;
    let mut max_jump = 0.0f32;
    for i in 0..=steps {
        let t = i as f32 * sim.dt();
        let target = grab_target_at(start, t, duration);
        sim.set_grab(Some(GrabCommand {
            body: "hand_l".into(),
            local_anchor: Vec3::ZERO,
            target_world: target,
            stiffness: 600.0,
            damping: 40.0,
        }));
        sim.step_once();
        let hand = sim.curr_pose.find("hand_l").unwrap().translation;
        max_jump = max_jump.max((hand - last_hand).length());
        last_hand = hand;
    }

    let hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let target = grab_target_at(start, duration, duration);
    // Must have moved toward the target, but not jumped there in one step.
    assert!(
        max_jump < 0.08,
        "wrist teleported (max per-step jump {max_jump:.3} m); grab must be a constraint/force"
    );
    let toward = (hand - rest_hand).dot((target - rest_hand).normalize());
    assert!(
        toward > 0.12,
        "wrist did not move toward the grab target (progress {toward:.3} m), hand={hand}"
    );
    let upper = sim.curr_pose.find("upperarm_l").unwrap().translation;
    let spine_err = {
        let q = sim.curr_pose.find("spine_03").unwrap().rotation;
        let mut e = (rest_spine.inverse() * q).normalize();
        if e.w < 0.0 {
            e = -e;
        }
        2.0 * e.w.clamp(-1.0, 1.0).acos()
    };
    let upper_moved = (upper - rest_upper).length();
    assert!(
        upper_moved > 0.02 || spine_err > 0.03,
        "no chain response: upperarm moved {upper_moved:.3} m, spine err {spine_err:.3} rad"
    );

    // Joints must not separate: each child should stay near its rest length from the parent.
    for joint in &sim.def.joints {
        let p = sim.curr_pose.find(&joint.parent_body).unwrap();
        let c = sim.curr_pose.find(&joint.child_body).unwrap();
        let rest_p = sim.def.body(&joint.parent_body).unwrap().rest_world.translation;
        let rest_c = sim.def.body(&joint.child_body).unwrap().rest_world.translation;
        let rest_len = rest_p.distance(rest_c);
        let now = p.translation.distance(c.translation);
        let err = (now - rest_len).abs();
        assert!(
            err < 0.06,
            "joint {} separated: rest {rest_len:.3} now {now:.3}",
            joint.name
        );
    }

    // Release: the character should recover toward rest or settle into a new pose
    // (technical route §13.7). It must not explode or separate joints.
    sim.set_grab(None);
    sim.step_seconds(1.5);
    let recovered = sim.curr_pose.find("hand_l").unwrap().translation;
    let vmax = sim
        .curr_pose
        .bodies
        .iter()
        .map(|b| b.linvel.length())
        .fold(0.0f32, f32::max);
    let pelvis_y = sim.curr_pose.find("pelvis").unwrap().translation.y;
    let rest_pelvis_y = sim.def.body("pelvis").unwrap().rest_world.translation.y;
    for joint in &sim.def.joints {
        let p = sim.curr_pose.find(&joint.parent_body).unwrap();
        let c = sim.curr_pose.find(&joint.child_body).unwrap();
        let rest_len = sim
            .def
            .body(&joint.parent_body)
            .unwrap()
            .rest_world
            .translation
            .distance(sim.def.body(&joint.child_body).unwrap().rest_world.translation);
        let err = (p.translation.distance(c.translation) - rest_len).abs();
        assert!(
            err < 0.06,
            "joint {} separated after release: err {err:.3}",
            joint.name
        );
    }
    assert!(
        vmax < 2.0 && (rest_pelvis_y - pelvis_y).abs() < 0.2,
        "after release the body was not settled: vmax={vmax:.3} pelvis_y={pelvis_y:.3} rest_py={rest_pelvis_y:.3} hand rest={rest_hand} peak={hand} now={recovered}"
    );
}

#[test]
fn record_and_replay_match() {
    let mut live = load_sim(true, true);
    live.start_recording(recording_params(&live, "scripted grab"));
    live.step_seconds(0.4);
    let start = live.curr_pose.find("hand_l").unwrap().translation;
    let duration = 0.8;
    let steps = (duration / live.dt()).ceil() as u32;
    for i in 0..=steps {
        let t = i as f32 * live.dt();
        live.set_grab(Some(GrabCommand {
            body: "hand_l".into(),
            local_anchor: Vec3::ZERO,
            target_world: grab_target_at(start, t, duration),
            stiffness: 600.0,
            damping: 40.0,
        }));
        live.step_once();
    }
    live.set_grab(None);
    live.step_seconds(0.5);

    let rec = live.recording.clone().expect("recording");
    assert!(!rec.events.is_empty(), "expected grab events in the recording");
    let replay = replay_from_events(live.def.clone(), live.controller.clone(), &rec);
    assert_eq!(replay.curr_pose.bodies.len(), live.curr_pose.bodies.len());
    assert_eq!(replay.recording.as_ref().map(|r| r.frames.len()).unwrap_or(0), 0);
    // Compare final poses and a mid-frame if available.
    let errs = compare_poses(&live.curr_pose, &replay.curr_pose);
    let summary = summarize_comparison(&[errs]);
    assert!(
        summary.max_position_error < 1e-3,
        "replay diverged: max pos err {} m ({:?})",
        summary.max_position_error,
        summary.worst_bodies
    );
}




