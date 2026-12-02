//! Rocketbox Male_Adult_04 (official Bip01) on the existing PD / stance /
//! grab path. Thresholds are sized for the published A-pose bind, not copied
//! from the Rain T-pose or MPFB2 A-pose wave tests, and those tests are not
//! relaxed.

use character_controller::{targets_from_clip, ActiveRagdollController};
use character_core::math::Vec3;
use character_import_gltf::import_gltf;
use character_rapier_adapter::{
    PointerEvent, PointerGrab, PointerPhase, Simulation, ViewCamera, GRAB_METHOD, P001_VIEWPORT,
};

fn rocketbox_glb() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/generated/Rocketbox-Male_Adult_04.glb")
}

fn load() -> (character_core::CharacterAsset, Simulation) {
    let asset = import_gltf(rocketbox_glb()).expect("import Rocketbox");
    let def = asset.physics.clone().expect("Rocketbox physics");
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
fn rocketbox_holds_a_quiet_stand_under_gravity() {
    let (asset, mut sim) = load();
    let rest_pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    let rest_head = sim.curr_pose.find("head").unwrap().translation;
    let rest_hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let rest_shoulder = sim.curr_pose.find("upperarm_l").unwrap().translation;
    // Official rest is an A-pose: left hand out and below the shoulder.
    assert!(
        rest_hand.x > 0.10 && rest_hand.y < rest_shoulder.y - 0.05,
        "expected A-pose left hand, got hand={rest_hand:?} shoulder={rest_shoulder:?}"
    );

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
        "rocketbox hold 1s: pelvis drop {pelvis_drop:.4} m, head drop {head_drop:.4} m, hand {hand:?}, gravity={:?}",
        sim.def.gravity
    );
    assert!(
        pelvis_drop.abs() < 0.12 && head_drop.abs() < 0.18,
        "Rocketbox did not stay quietly standing under gravity: pelvis drop {pelvis_drop:.3} head drop {head_drop:.3}"
    );
    // The body is not kinematic-locked: a small residual motion is allowed,
    // but the A-pose arms must not have fallen to the sides of the hips.
    assert!(
        hand.x > 0.15 && (hand.y - rest_hand.y).abs() < 0.20,
        "A-pose left arm collapsed during the hold: hand={hand:?} rest={rest_hand:?}"
    );
    // Confirm source bones, not invented names, drove the proxies.
    assert_eq!(
        asset.skeleton.find_by_name("pelvis").unwrap().name,
        "Bip01 Pelvis"
    );
    assert_eq!(
        asset.skeleton.find_by_name("hand_l").unwrap().name,
        "Bip01 L Hand"
    );
}

#[test]
fn rocketbox_motors_off_collapses_while_gravity_stays_on() {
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
    eprintln!("rocketbox motors-off: limp head y={limp_head:.3} held y={held_head:.3}");
    assert!(
        limp_head < held_head - 0.15,
        "motors-off did not collapse (would imply a kinematic lock or gravity off): limp head y={limp_head:.3} held y={held_head:.3}"
    );
}

#[test]
fn rocketbox_pd_tracks_arm_wave_and_grab_is_a_spring_joint() {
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
        let pose = asset
            .animation("arm_wave")
            .unwrap()
            .sample(&asset.skeleton, peak_t);
        pose.worlds[asset.skeleton.find_by_name("hand_l").unwrap().id.index()].translation
    };
    let lag = (phys_hand - anim_hand).length();
    let raised = phys_hand.y - rest_hand.y;
    let pelvis = sim.curr_pose.find("pelvis").unwrap().translation;
    eprintln!(
        "rocketbox wave: raised {raised:.4} m, lag {lag:.4} m, max jump {max_jump:.4} m, hand {phys_hand:?}"
    );
    assert!(
        max_jump < 0.08,
        "arm body teleported (max jump {max_jump:.3} m); tracking must be PD, not a kinematic write"
    );
    // Authored Rocketbox A-pose raise is ~40 cm. The phase-0.9 snapshot may
    // still be catching up (A-pose travel is larger than Rain's T-pose raise);
    // do not hide that lag with a blend. Require a clear raise here, then
    // measure how far the held peak settles.
    assert!(
        raised > 0.20,
        "physics wave did not raise the left arm enough (dy {raised:.3} m), hand={phys_hand}"
    );
    let mut settle_s = None;
    let hold_peak_steps = (2.0 / sim.dt()).ceil() as u32;
    for j in 1..=hold_peak_steps {
        feed_clip(&mut sim, &asset, "arm_wave", peak_t);
        sim.step_once();
        let lag_now = (sim.curr_pose.find("hand_l").unwrap().translation - anim_hand).length();
        if settle_s.is_none() && lag_now < 0.04 {
            settle_s = Some(j as f32 * sim.dt());
        }
    }
    let held_hand = sim.curr_pose.find("hand_l").unwrap().translation;
    let lag_2s = (held_hand - anim_hand).length();
    let held_raise = held_hand.y - rest_hand.y;
    eprintln!(
        "rocketbox held-peak: time to lag < 4 cm = {}, lag after 2 s = {lag_2s:.4} m, raised {held_raise:.4} m, hand {held_hand:?}",
        settle_s.map(|s| format!("{s:.3} s")).unwrap_or_else(|| "not reached".into())
    );
    assert!(
        lag_2s < 0.10,
        "held-peak still lagged the authored clip too far after 2 s ({lag_2s:.3} m); anim={anim_hand} phys={held_hand}"
    );
    assert!(
        held_raise > 0.25,
        "held-peak raise was not a clear A-pose lift (dy {held_raise:.3} m)"
    );
    let phys_hand = held_hand;
    assert!(
        (rest_pelvis.y - pelvis.y).abs() < 0.12,
        "Rocketbox did not stay standing during the wave: pelvis drop {:.3}",
        rest_pelvis.y - pelvis.y
    );

    let cam = ViewCamera::p001();
    let mut ptr = PointerGrab::default();
    let screen0 = cam
        .project(phys_hand, P001_VIEWPORT)
        .expect("hand on screen");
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
    let screen_peak = cam
        .project(on_plane, P001_VIEWPORT)
        .expect("peak on screen");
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
    eprintln!("rocketbox grab: jump {grab_jump:.4} m, pulled {pulled:.4} m, method={GRAB_METHOD}");
    assert!(
        grab_jump < 0.08,
        "wrist jumped {grab_jump:.3} m in one step; grab must be a spring follow, not a teleport"
    );
    assert!(
        pulled > 0.05,
        "grab did not move the wrist enough ({pulled:.3} m)"
    );
}
