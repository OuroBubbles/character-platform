//! Pointer-grab path: press/drag/release go through PointerGrab into the
//! same spring-joint GrabCommand used by the scripted slice.

use character_controller::ActiveRagdollController;
use character_core::math::Vec3;
use character_import_gltf::import_gltf;
use character_rapier_adapter::{
    replay_from_events, PointerEvent, PointerGrab, PointerPhase, Simulation, ViewCamera,
    P001_VIEWPORT,
};
use character_recording::{compare_poses, summarize_comparison, RecordingParams};
use glam::Vec2;

fn sample_glb() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/samples/MPFB2-Adult.glb")
}

fn load_sim() -> Simulation {
    let asset = import_gltf(sample_glb()).expect("import");
    let def = asset.physics.expect("physics definition");
    Simulation::new(
        def,
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    )
}

fn press_on_hand(ptr: &mut PointerGrab, cam: &ViewCamera, sim: &Simulation) -> Option<character_rapier_adapter::GrabCommand> {
    let hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let screen = cam.project(hand, P001_VIEWPORT).expect("hand on screen");
    ptr.handle(
        PointerEvent {
            phase: PointerPhase::Press,
            screen,
            viewport: P001_VIEWPORT,
        },
        cam,
        &sim.curr_pose,
    )
}

fn drag_to_world(
    ptr: &mut PointerGrab,
    cam: &ViewCamera,
    world: Vec3,
) -> Option<character_rapier_adapter::GrabCommand> {
    let screen = cam.project(world, P001_VIEWPORT).expect("target on screen");
    ptr.handle(
        PointerEvent {
            phase: PointerPhase::Move,
            screen,
            viewport: P001_VIEWPORT,
        },
        cam,
        &Default::default(),
    )
}

#[test]
fn pointer_picks_left_wrist_and_misses_background() {
    let mut sim = load_sim();
    sim.step_seconds(0.5);
    let cam = ViewCamera::p001();
    let mut ptr = PointerGrab::default();
    assert!(press_on_hand(&mut ptr, &cam, &sim).is_some());
    assert_eq!(ptr.grabbed_body(), Some("hand_l"));

    let mut miss = PointerGrab::default();
    let cmd = miss.handle(
        PointerEvent {
            phase: PointerPhase::Press,
            screen: Vec2::new(20.0, 20.0),
            viewport: P001_VIEWPORT,
        },
        &cam,
        &sim.curr_pose,
    );
    assert!(cmd.is_none());
}

#[test]
fn pointer_drag_is_constraint_not_teleport_and_chain_responds() {
    let mut sim = load_sim();
    sim.step_seconds(0.5);
    let cam = ViewCamera::p001();
    let mut ptr = PointerGrab::default();
    press_on_hand(&mut ptr, &cam, &sim).expect("pick");
    sim.set_grab(ptr.command());

    let start = sim.curr_pose.find("hand_l").unwrap().translation;
    let rest_upper = sim.curr_pose.find("upperarm_l").unwrap().translation;
    // Drag upward in screen space: a world point above the hand, projected,
    // then intersected with the camera-facing plane.
    let desired = start + Vec3::new(0.08, 0.32, 0.12);
    let plane_n = cam.forward();
    let on_plane = desired - plane_n * plane_n.dot(desired - start);

    let duration = 1.0;
    let steps = (duration / sim.dt()).ceil() as u32;
    let mut last = start;
    let mut max_jump = 0.0f32;
    let mut mid_gap = 0.0f32;
    for i in 0..=steps {
        let u = i as f32 / steps as f32;
        let s = u * u * (3.0 - 2.0 * u);
        let world = start.lerp(on_plane, s);
        drag_to_world(&mut ptr, &cam, world);
        sim.set_grab(ptr.command());
        sim.step_once();
        let hand = sim.curr_pose.find("hand_l").unwrap().translation;
        max_jump = max_jump.max((hand - last).length());
        last = hand;
        // Mid-drag, while the target is still moving, a spring lags; a teleport does not.
        if (u - 0.5).abs() < 1.5 / steps as f32 {
            if let Some(target) = ptr.target() {
                mid_gap = (hand - target).length();
            }
        }
    }

    let hand = sim.curr_pose.find("hand_l").unwrap().translation;
    assert!(
        max_jump < 0.08,
        "wrist teleported (max per-step jump {max_jump:.3} m); pointer grab must use the spring joint"
    );
    let toward = (hand - start).dot((on_plane - start).normalize());
    assert!(
        toward > 0.08,
        "wrist did not follow the pointer target (progress {toward:.3} m), hand={hand}"
    );
    let upper_moved = (sim.curr_pose.find("upperarm_l").unwrap().translation - rest_upper).length();
    assert!(
        upper_moved > 0.015,
        "no chain response: upperarm moved {upper_moved:.3} m"
    );

    // Check lag while the target is moving, not after smoothstep has stopped:
    // a caught-up spring at the end can sit a few millimetres from the target.
    assert!(
        mid_gap > 0.005,
        "wrist was at the kinematic target mid-drag ({mid_gap:.4} m); expected a spring follow, not a teleport"
    );

    ptr.handle(
        PointerEvent {
            phase: PointerPhase::Release,
            screen: Vec2::ZERO,
            viewport: P001_VIEWPORT,
        },
        &cam,
        &sim.curr_pose,
    );
    sim.set_grab(None);
    sim.step_seconds(1.2);
    let vmax = sim
        .curr_pose
        .bodies
        .iter()
        .map(|b| b.linvel.length())
        .fold(0.0f32, f32::max);
    let pelvis = sim.curr_pose.find("pelvis").unwrap().translation.y;
    let rest_py = sim.def.body("pelvis").unwrap().rest_world.translation.y;
    assert!(
        vmax < 2.0 && (rest_py - pelvis).abs() < 0.2,
        "after pointer release the body was not settled: vmax={vmax:.3} pelvis_y={pelvis:.3}"
    );
}

#[test]
fn pointer_session_replays_from_recorded_targets() {
    let mut live = load_sim();
    live.start_recording(RecordingParams {
        timestep_hz: live.def.timestep_hz,
        gravity: live.def.gravity.to_array(),
        motors_enabled: true,
        stance_enabled: true,
        character_source: "MPFB2-Adult.glb".into(),
        notes: "pointer grab".into(),
    });
    live.step_seconds(0.3);
    let cam = ViewCamera::p001();
    let mut ptr = PointerGrab::default();
    press_on_hand(&mut ptr, &cam, &live).expect("pick");
    live.set_grab(ptr.command());
    let start = live.curr_pose.find("hand_l").unwrap().translation;
    let desired = start + Vec3::new(0.08, 0.28, 0.10);
    let plane_n = cam.forward();
    let on_plane = desired - plane_n * plane_n.dot(desired - start);
    let steps = (0.8 / live.dt()).ceil() as u32;
    for i in 0..=steps {
        let u = i as f32 / steps as f32;
        let s = u * u * (3.0 - 2.0 * u);
        drag_to_world(&mut ptr, &cam, start.lerp(on_plane, s));
        live.set_grab(ptr.command());
        live.step_once();
    }
    ptr.handle(
        PointerEvent {
            phase: PointerPhase::Release,
            screen: Vec2::ZERO,
            viewport: P001_VIEWPORT,
        },
        &cam,
        &live.curr_pose,
    );
    live.set_grab(None);
    live.step_seconds(0.5);

    let recording = live.recording.clone().expect("recording");
    let replay = replay_from_events(
        live.def.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
        &recording,
    );
    let live_frames = &recording.frames;
    // Compare final pose at least; collect via replay sim current vs last live frame.
    let last_live = character_core::PoseBuffer {
        bodies: live_frames.last().unwrap().bodies.clone(),
    };
    let cmp = compare_poses(&last_live, &replay.curr_pose);
    let sum = summarize_comparison(&[cmp]);
    assert!(
        sum.max_position_error < 1e-3,
        "pointer replay diverged: max pos err {}",
        sum.max_position_error
    );
}
