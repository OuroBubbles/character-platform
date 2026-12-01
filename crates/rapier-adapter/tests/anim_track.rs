//! Active ragdoll tracks an authored animation clip via PD motors.
//! Grab during the clip uses the existing spring-joint PointerGrab path.

use character_controller::{targets_from_clip, ActiveRagdollController};
use character_core::math::Vec3;
use character_import_gltf::import_gltf;
use character_rapier_adapter::{
    replay_session, PointerEvent, PointerGrab, PointerPhase, Simulation, ViewCamera,
    P001_VIEWPORT,
};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};
use glam::Vec2;

fn sample_glb() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/samples/MPFB2-Adult.glb")
}

fn load() -> (character_core::CharacterAsset, Simulation) {
    let asset = import_gltf(sample_glb()).expect("import");
    let def = asset.physics.clone().expect("physics");
    let sim = Simulation::new(
        def,
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    (asset, sim)
}

fn feed_clip(sim: &mut Simulation, asset: &character_core::CharacterAsset, clip_name: &str, t: f32) {
    let clip = asset.animation(clip_name).expect("clip");
    let def = asset.physics.as_ref().unwrap();
    let dt = sim.dt();
    sim.set_targets(targets_from_clip(def, &asset.skeleton, clip, t, dt));
}

fn bone_world(asset: &character_core::CharacterAsset, clip: &str, t: f32, bone: &str) -> (Vec3, character_core::math::Quat) {
    let pose = asset.animation(clip).unwrap().sample(&asset.skeleton, t);
    let id = asset.skeleton.find_by_name(bone).unwrap().id;
    let tf = pose.worlds[id.index()];
    (tf.translation, tf.rotation)
}

#[test]
fn motors_track_arm_wave_and_character_stays_standing() {
    let (asset, mut sim) = load();
    let rest_hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let rest_pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    let rest_head = sim.curr_pose.find("head").unwrap().translation;

    let peak_t = 0.9;
    let steps = (peak_t / sim.dt()).ceil() as u32;
    let mut last = rest_hand;
    let mut max_jump = 0.0f32;
    for i in 0..=steps {
        let t = i as f32 * sim.dt();
        feed_clip(&mut sim, &asset, "arm_wave", t);
        sim.step_once();
        let hand = sim.curr_pose.find("hand_l").unwrap().translation;
        max_jump = max_jump.max((hand - last).length());
        last = hand;
    }

    let phys_hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let (anim_hand, _) = bone_world(&asset, "arm_wave", peak_t, "hand_l");
    let lag = (phys_hand - anim_hand).length();
    let raised = phys_hand.y - rest_hand.y;
    let pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    let head = sim.curr_pose.find("head").unwrap().translation;

    assert!(
        max_jump < 0.08,
        "arm body teleported (max jump {max_jump:.3} m); tracking must be PD, not a kinematic write"
    );
    assert!(
        raised > 0.32,
        "physics wave did not raise the left arm enough (dy {raised:.3} m), hand={phys_hand}"
    );
    assert!(
        lag < 0.05,
        "physics wave lagged the authored clip too far ({lag:.3} m); anim hand={anim_hand} phys={phys_hand}"
    );
    assert!(
        (rest_pelvis.y - pelvis.y).abs() < 0.12 && (rest_head.y - head.y).abs() < 0.18,
        "character did not stay standing: pelvis drop {:.3} head drop {:.3}",
        rest_pelvis.y - pelvis.y,
        rest_head.y - head.y
    );
}

#[test]
fn motors_off_during_wave_still_collapses() {
    let (asset, mut held) = load();
    for i in 0..=((0.9 / held.dt()).ceil() as u32) {
        let dt = held.dt();
        feed_clip(&mut held, &asset, "arm_wave", i as f32 * dt);
        held.step_once();
    }
    let held_head = held.curr_pose.find("head").unwrap().translation.y;

    let def = asset.physics.clone().unwrap();
    let mut limp = Simulation::new(
        def,
        ActiveRagdollController {
            motors_enabled: false,
            stance_enabled: false,
        },
    );
    for i in 0..=((1.0 / limp.dt()).ceil() as u32) {
        let dt = limp.dt();
        feed_clip(&mut limp, &asset, "arm_wave", i as f32 * dt);
        limp.step_once();
    }
    let limp_head = limp.curr_pose.find("head").unwrap().translation.y;
    assert!(
        limp_head < held_head - 0.15,
        "motors-off during the wave did not collapse: limp head y={limp_head:.3} held y={held_head:.3}"
    );
}

#[test]
fn grab_during_wave_is_constraint_and_session_replays() {
    let (asset, mut live) = load();
    live.start_recording(RecordingParams {
        timestep_hz: live.def.timestep_hz,
        gravity: live.def.gravity.to_array(),
        motors_enabled: true,
        stance_enabled: true,
        character_source: "MPFB2-Adult.glb".into(),
        notes: "arm_wave + pointer grab".into(),
    });

    // Short rest, then play the clip.
    for i in 0..=((0.3 / live.dt()).ceil() as u32) {
        let dt = live.dt();
        feed_clip(&mut live, &asset, "rest", i as f32 * dt);
        live.step_once();
    }
    let wave_start = live.time;
    let to_grab = 0.7;
    let steps = (to_grab / live.dt()).ceil() as u32;
    for i in 0..=steps {
        let dt = live.dt();
        feed_clip(&mut live, &asset, "arm_wave", i as f32 * dt);
        live.step_once();
    }

    let cam = ViewCamera::p001();
    let mut ptr = PointerGrab::default();
    let hand = live.curr_pose.find("hand_l").unwrap().translation;
    let screen0 = cam.project(hand, P001_VIEWPORT).expect("hand on screen");
    let cmd = ptr
        .handle(
            PointerEvent {
                phase: PointerPhase::Press,
                screen: screen0,
                viewport: P001_VIEWPORT,
            },
            &cam,
            &live.curr_pose,
        )
        .expect("pick left wrist");
    assert_eq!(ptr.grabbed_body(), Some("hand_l"));
    live.set_grab(Some(cmd));

    let rest_upper = live.curr_pose.find("upperarm_l").unwrap().translation;
    let start = hand;
    let desired = start + Vec3::new(0.10, 0.30, 0.14);
    let plane_n = cam.forward();
    let on_plane = desired - plane_n * plane_n.dot(desired - start);
    let screen_peak = cam.project(on_plane, P001_VIEWPORT).expect("peak on screen");

    let grab_dur = 0.8;
    let gsteps = (grab_dur / live.dt()).ceil() as u32;
    let mut last = start;
    let mut max_jump = 0.0f32;
    let mut mid_gap = 0.0f32;
    for i in 0..=gsteps {
        let u = i as f32 / gsteps as f32;
        let s = u * u * (3.0 - 2.0 * u);
        let screen = screen0.lerp(screen_peak, s);
        if let Some(cmd) = ptr.handle(
            PointerEvent {
                phase: PointerPhase::Move,
                screen,
                viewport: P001_VIEWPORT,
            },
            &cam,
            &live.curr_pose,
        ) {
            live.set_grab(Some(cmd));
        }
        let clip_t = (live.time - wave_start).max(0.0);
        feed_clip(&mut live, &asset, "arm_wave", clip_t);
        live.step_once();
        let h = live.curr_pose.find("hand_l").unwrap().translation;
        max_jump = max_jump.max((h - last).length());
        last = h;
        if (u - 0.5).abs() < 1.5 / gsteps as f32 {
            if let Some(target) = ptr.target() {
                mid_gap = (h - target).length();
            }
        }
    }

    let hand = live.curr_pose.find("hand_l").unwrap().translation;
    let toward = (hand - start).dot((on_plane - start).normalize());
    let upper_moved = (live.curr_pose.find("upperarm_l").unwrap().translation - rest_upper).length();
    assert!(
        max_jump < 0.08,
        "wrist teleported during wave grab (max jump {max_jump:.3} m)"
    );
    assert!(
        toward > 0.06,
        "wrist did not follow the pointer during the wave (progress {toward:.3} m)"
    );
    assert!(
        upper_moved > 0.01,
        "no chain response during wave grab: upperarm moved {upper_moved:.3} m"
    );
    assert!(
        mid_gap > 0.005,
        "wrist was at the kinematic target mid-drag ({mid_gap:.4} m)"
    );

    ptr.handle(
        PointerEvent {
            phase: PointerPhase::Release,
            screen: screen_peak,
            viewport: P001_VIEWPORT,
        },
        &cam,
        &live.curr_pose,
    );
    live.set_grab(None);

    // Continue tracking the clip after release.
    for _ in 0..=((0.8 / live.dt()).ceil() as u32) {
        let clip_t = (live.time - wave_start).max(0.0);
        feed_clip(&mut live, &asset, "arm_wave", clip_t);
        live.step_once();
    }
    let pelvis = live.curr_pose.find("pelvis").unwrap().translation.y;
    let rest_py = live.def.body("pelvis").unwrap().rest_world.translation.y;
    let vmax = live
        .curr_pose
        .bodies
        .iter()
        .map(|b| b.linvel.length())
        .fold(0.0f32, f32::max);
    assert!(
        vmax < 2.5 && (rest_py - pelvis).abs() < 0.2,
        "after release during the wave the body was not settled: vmax={vmax:.3} pelvis_y={pelvis:.3}"
    );
    for joint in &live.def.joints {
        let p = live.curr_pose.find(&joint.parent_body).unwrap();
        let c = live.curr_pose.find(&joint.child_body).unwrap();
        let rest_p = live.def.body(&joint.parent_body).unwrap().rest_world.translation;
        let rest_c = live.def.body(&joint.child_body).unwrap().rest_world.translation;
        let err = (p.translation.distance(c.translation) - rest_p.distance(rest_c)).abs();
        assert!(
            err < 0.06,
            "joint {} separated after wave-grab release: {err:.3}",
            joint.name
        );
    }

    let recording = live.recording.clone().expect("recording");
    let (replay, replay_frames) = replay_session(
        live.def.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
        &recording,
    );
    let mut per_frame = Vec::new();
    for (live_f, replay_f) in recording.frames.iter().zip(replay_frames.iter()) {
        let live_buf = character_core::PoseBuffer {
            bodies: live_f.bodies.clone(),
        };
        per_frame.push(compare_poses(&live_buf, replay_f));
    }
    let sum = summarize_comparison(&per_frame);
    assert!(
        sum.max_position_error < 1e-3,
        "wave+grab replay diverged: max pos err {}",
        sum.max_position_error
    );
    let _ = replay;
    let _ = wave_start;
    let _ = Vec2::ZERO;
}
