//! Stage 4 first cut: a dynamic rigid crate contacts the standing MPFB2 figure.

use character_controller::ActiveRagdollController;
use character_core::math::Vec3;
use character_core::{author_left_arm_push, shove_target, RigidProp, LEFT_ARM_PUSH_PEAK, SHOVE_DURATION};
use character_import_gltf::import_gltf;
use character_rapier_adapter::{GrabCommand, Simulation};

fn sample_glb() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/MPFB2-Adult.glb")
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

fn grab_cmd(target: Vec3) -> GrabCommand {
    GrabCommand {
        body: "hand_l".into(),
        local_anchor: Vec3::ZERO,
        target_world: target,
        stiffness: 600.0,
        damping: 40.0,
    }
}

#[test]
fn left_arm_push_clip_carries_mpfb2_hand_forward() {
    let asset = import_gltf(sample_glb()).expect("import");
    let clip = author_left_arm_push(&asset.skeleton);
    let rest = clip.sample(&asset.skeleton, 0.0);
    let peak = clip.sample(&asset.skeleton, LEFT_ARM_PUSH_PEAK);
    let hand = asset.skeleton.find_by_name("hand_l").unwrap().id.index();
    let z0 = rest.worlds[hand].translation.z;
    let z1 = peak.worlds[hand].translation.z;
    eprintln!(
        "clip hand rest=({:.3},{:.3},{:.3}) peak=({:.3},{:.3},{:.3}) dz={:.3}",
        rest.worlds[hand].translation.x,
        rest.worlds[hand].translation.y,
        z0,
        peak.worlds[hand].translation.x,
        peak.worlds[hand].translation.y,
        z1,
        z1 - z0
    );
    assert!(
        z1 - z0 > 0.12,
        "left_arm_push should carry the MPFB2 hand forward, dz={}",
        z1 - z0
    );
}

#[test]
fn grab_shove_moves_a_dynamic_crate_and_the_figure_stays_standing() {
    let mut sim = load_sim();
    sim.step_seconds(0.8);
    let pelvis0 = sim.curr_pose.find("pelvis").unwrap().translation;
    let hand0 = sim.curr_pose.find("hand_l").unwrap().translation;
    let prop = RigidProp::in_front_of_left_hand("crate", hand0, sim.def.ground_y);
    let crate0 = prop.pose.translation;
    eprintln!(
        "place crate at ({:.3},{:.3},{:.3}) hand=({:.3},{:.3},{:.3}) ground_y={:.3}",
        crate0.x, crate0.y, crate0.z, hand0.x, hand0.y, hand0.z, sim.def.ground_y
    );
    sim.spawn_prop(prop);
    sim.step_seconds(0.4);
    let crate_pre = sim.prop_pose("crate").expect("crate").0;
    let pre_shift = (crate_pre - crate0).length();
    eprintln!("crate settle shift={pre_shift:.4}");
    assert!(pre_shift < 0.06, "crate wandered before contact: {pre_shift}");

    let duration = SHOVE_DURATION;
    let steps = (duration / sim.dt()).ceil() as u32;
    let mut max_jump = 0.0f32;
    let mut last_hand = hand0;
    for i in 0..=steps {
        let t = i as f32 * sim.dt();
        let target = shove_target(hand0, t, duration);
        sim.set_grab(Some(grab_cmd(target)));
        sim.step_once();
        let hand = sim.curr_pose.find("hand_l").unwrap().translation;
        max_jump = max_jump.max((hand - last_hand).length());
        last_hand = hand;
        if i % 30 == 0 {
            let c = sim.prop_pose("crate").map(|p| p.0).unwrap_or(Vec3::ZERO);
            eprintln!(
                "  t={t:.2} hand=({:.3},{:.3},{:.3}) crate=({:.3},{:.3},{:.3}) target=({:.3},{:.3},{:.3})",
                hand.x, hand.y, hand.z, c.x, c.y, c.z, target.x, target.y, target.z
            );
        }
    }
    // Hold the reach briefly so the crate can keep sliding under contact.
    for _ in 0..36 {
        let target = shove_target(hand0, duration, duration);
        sim.set_grab(Some(grab_cmd(target)));
        sim.step_once();
    }
    let crate_mid = sim.prop_pose("crate").expect("crate").0;
    let hand_mid = sim.curr_pose.find("hand_l").unwrap().translation;
    sim.set_grab(None);
    sim.step_seconds(0.6);
    let crate1 = sim.prop_pose("crate").expect("crate").0;
    let pelvis1 = sim.curr_pose.find("pelvis").unwrap().translation;
    let disp = crate1 - crate_pre;
    let drop = pelvis0.y - pelvis1.y;
    eprintln!(
        "hand at hold=({:.3},{:.3},{:.3}) crate hold=({:.3},{:.3},{:.3}) after=({:.3},{:.3},{:.3}) |d|={:.3} pelvis_drop={:.3} max_jump={:.3}",
        hand_mid.x, hand_mid.y, hand_mid.z,
        crate_mid.x, crate_mid.y, crate_mid.z,
        crate1.x, crate1.y, crate1.z,
        disp.length(),
        drop,
        max_jump
    );
    assert!(
        max_jump < 0.08,
        "wrist teleported (max per-step jump {max_jump:.3} m)"
    );
    assert!(
        disp.length() > 0.08,
        "crate barely moved ({}); contact is not visually credible",
        disp.length()
    );
    assert!(
        drop < 0.10,
        "pelvis drop {drop} m looks like a collapse, not a standing shove"
    );
}
