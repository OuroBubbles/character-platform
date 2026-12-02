//! Rain (official CloudRig DEF-*) on the existing PD / stance / grab path.
//! Thresholds are sized for Rain's published T-pose bind, not copied from
//! the MPFB2 A-pose wave tests, and those MPFB2 tests are not relaxed.

use character_controller::{targets_from_clip, ActiveRagdollController};
use character_core::math::Vec3;
use character_import_gltf::import_gltf;
use character_rapier_adapter::{
    PointerEvent, PointerGrab, PointerPhase, Simulation, ViewCamera, P001_VIEWPORT, GRAB_METHOD,
};

fn rain_glb() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/generated/Rain.glb")
}

fn load() -> (character_core::CharacterAsset, Simulation) {
    let asset = import_gltf(rain_glb()).expect("import Rain");
    let def = asset.physics.clone().expect("Rain physics");
    assert!(
        (def.gravity.y + 9.81).abs() < 1e-4,
        "gravity must stay on, got {:?}",
        def.gravity
    );
    assert!(def.stance.is_some());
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

#[test]
fn rain_holds_a_quiet_stand_under_gravity() {
    let (asset, mut sim) = load();
    let rest_pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    let rest_head = sim.curr_pose.find("head").unwrap().translation;
    let rest_hand = sim.curr_pose.find("hand_l").unwrap().translation;
    // Official rest is a T-pose.
    assert!(rest_hand.x > 0.25, "expected T-pose left hand, got {rest_hand:?}");

    let secs = 1.0;
    let steps = (secs / sim.dt()).ceil() as u32;
    for i in 0..=steps {
        let dt = sim.dt();
        feed_clip(&mut sim, &asset, "rest", i as f32 * dt);
        sim.step_once();
    }
    let pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    let head = sim.curr_pose.find("head").unwrap().translation;
    let hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let pelvis_drop = rest_pelvis.y - pelvis.y;
    let head_drop = rest_head.y - head.y;
    eprintln!(
        "rain hold 1s: pelvis drop {pelvis_drop:.4} m, head drop {head_drop:.4} m, hand {hand:?}, gravity={:?}",
        sim.def.gravity
    );
    assert!(
        pelvis_drop.abs() < 0.12 && head_drop.abs() < 0.18,
        "Rain did not stay quietly standing under gravity: pelvis drop {pelvis_drop:.3} head drop {head_drop:.3}"
    );
    // The body is not kinematic-locked: a small residual motion is allowed,
    // but the T-pose arms must not have fallen to the sides.
    assert!(
        hand.x > 0.20 && (hand.y - rest_hand.y).abs() < 0.20,
        "T-pose left arm collapsed during the hold: hand={hand:?} rest={rest_hand:?}"
    );
    // Confirm source bones, not invented names, drove the proxies.
    assert_eq!(
        asset.skeleton.find_by_name("pelvis").unwrap().name,
        "DEF-Pelvis"
    );
    assert_eq!(
        asset.skeleton.find_by_name("hand_l").unwrap().name,
        "DEF-Hand.L"
    );
}

#[test]
fn rain_motors_off_collapses_while_gravity_stays_on() {
    let (asset, mut held) = load();
    for i in 0..=((1.0 / held.dt()).ceil() as u32) {
        let dt = held.dt();
        feed_clip(&mut held, &asset, "rest", i as f32 * dt);
        held.step_once();
    }
    let held_head = held.curr_pose.find("head").unwrap().translation.y;

    let def = asset.physics.clone().unwrap();
    assert!((def.gravity.y + 9.81).abs() < 1e-4);
    let mut limp = Simulation::new(
        def,
        ActiveRagdollController {
            motors_enabled: false,
            stance_enabled: false,
        },
    );
    for _ in 0..=((1.2 / limp.dt()).ceil() as u32) {
        limp.step_once();
    }
    let limp_head = limp.curr_pose.find("head").unwrap().translation.y;
    eprintln!("rain motors-off: limp head y={limp_head:.3} held y={held_head:.3}");
    assert!(
        limp_head < held_head - 0.15,
        "motors-off did not collapse (would imply a kinematic lock or gravity off): limp head y={limp_head:.3} held y={held_head:.3}"
    );
}

#[test]
fn rain_pd_tracks_arm_wave_and_grab_is_a_spring_joint() {
    let (asset, mut sim) = load();
    let rest_hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let rest_pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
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
    let anim_hand = {
        let pose = asset.animation("arm_wave").unwrap().sample(&asset.skeleton, peak_t);
        pose.worlds[asset.skeleton.find_by_name("hand_l").unwrap().id.index()].translation
    };
    let lag = (phys_hand - anim_hand).length();
    let raised = phys_hand.y - rest_hand.y;
    let pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    eprintln!(
        "rain wave: raised {raised:.4} m, lag {lag:.4} m, max jump {max_jump:.4} m, hand {phys_hand:?}"
    );
    assert!(
        max_jump < 0.08,
        "arm body teleported (max jump {max_jump:.3} m); tracking must be PD, not a kinematic write"
    );
    // Authored Rain T-pose raise is ~20 cm, not the larger MPFB2 A-pose raise.
    assert!(
        raised > 0.10,
        "physics wave did not raise the left arm enough (dy {raised:.3} m), hand={phys_hand}"
    );
    assert!(
        lag < 0.10,
        "physics wave lagged the authored clip too far ({lag:.3} m); anim={anim_hand} phys={phys_hand}"
    );
    assert!(
        (rest_pelvis.y - pelvis.y).abs() < 0.12,
        "Rain did not stay standing during the wave: pelvis drop {:.3}",
        rest_pelvis.y - pelvis.y
    );

    // Official grab: spring-joint to a kinematic target, never a teleport.
    let cam = ViewCamera::p001();
    let mut ptr = PointerGrab::default();
    let screen0 = cam.project(phys_hand, P001_VIEWPORT).expect("hand on screen");
    let cmd = ptr
        .handle(
            PointerEvent {
                phase: PointerPhase::Press,
                screen: screen0,
                viewport: P001_VIEWPORT,
            },
            &cam,
            &sim.curr_pose,
        )
        .expect("pick left wrist");
    assert_eq!(ptr.grabbed_body(), Some("hand_l"));
    assert!(
        GRAB_METHOD.contains("spring") || GRAB_METHOD.contains("joint"),
        "unexpected grab method {GRAB_METHOD}"
    );
    sim.set_grab(Some(cmd));

    let start = phys_hand;
    let desired = start + Vec3::new(0.08, 0.22, 0.12);
    let plane_n = cam.forward();
    let on_plane = desired - plane_n * plane_n.dot(desired - start);
    let screen_peak = cam.project(on_plane, P001_VIEWPORT).expect("peak on screen");
    let grab_dur = 0.8;
    let gsteps = (grab_dur / sim.dt()).ceil() as u32;
    let mut last = start;
    let mut grab_jump = 0.0f32;
    for i in 0..=gsteps {
        let t = i as f32 * sim.dt();
        let u = {
            let x = (t / grab_dur).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let screen = screen0.lerp(screen_peak, u);
        if let Some(cmd) = ptr.handle(
            PointerEvent {
                phase: PointerPhase::Move,
                screen,
                viewport: P001_VIEWPORT,
            },
            &cam,
            &sim.curr_pose,
        ) {
            sim.set_grab(Some(cmd));
        }
        feed_clip(&mut sim, &asset, "arm_wave", peak_t);
        sim.step_once();
        let h = sim.curr_pose.find("hand_l").unwrap().translation;
        grab_jump = grab_jump.max((h - last).length());
        last = h;
    }
    let end = sim.curr_pose.find("hand_l").unwrap().translation;
    let pulled = (end - start).length();
    eprintln!("rain grab: jump {grab_jump:.4} m, pulled {pulled:.4} m, method={GRAB_METHOD}");
    assert!(
        grab_jump < 0.08,
        "wrist jumped {grab_jump:.3} m in one step; grab must be a spring follow, not a teleport"
    );
    assert!(
        pulled > 0.05,
        "grab did not move the wrist enough ({pulled:.3} m)"
    );
}
