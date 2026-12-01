use character_controller::{rest_targets, ActiveRagdollController};
use character_core::{build_front_thigh_region, Vec3};
use character_import_gltf::{extract_first_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_soft, Simulation};
use character_recording::RecordingParams;
use std::path::PathBuf;

fn sample() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/MPFB2-Adult.glb")
}

fn params(src: &str) -> RecordingParams {
    RecordingParams {
        timestep_hz: 120,
        gravity: [0.0, -9.81, 0.0],
        motors_enabled: true,
        stance_enabled: true,
        character_source: src.into(),
        notes: "soft thigh press".into(),
    }
}

#[test]
fn front_thigh_press_dents_locally_and_recovers() {
    let asset = import_gltf(sample()).expect("import");
    let mesh = extract_first_skinned_mesh(sample()).expect("mesh");
    let mut physics = asset.physics.clone().expect("physics");
    physics.prepare_for_soft_press();
    let region =
        build_front_thigh_region(&asset.skeleton, &physics, &mesh).expect("region");
    assert!(region.layers >= 3, "expected a volumetric lattice");
    let cols = region.cols;
    let _rows = region.rows;
    let center = region.surface_center_index();
    let rest_z = region.particles[center].rest_world.z;
    let attach = region.attach_body.clone();
    let thigh_rest = physics.body(&attach).unwrap().rest_world;

    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    sim.attach_soft_region(region.clone());
    sim.set_targets(rest_targets(&physics));
    sim.start_recording(params(&asset.identity.source_path.to_string_lossy()));

    // Settle under gravity with motors holding rest.
    sim.step_seconds(0.8);
    let after_hold = sim.soft_positions();
    let hold_thigh = sim.curr_pose.find(&attach).unwrap().clone();
    let hold_pelvis = sim.curr_pose.find("pelvis").unwrap().clone();
    let hold_foot_l = sim.curr_pose.find("foot_l").unwrap().clone();
    let hold_foot_r = sim.curr_pose.find("foot_r").unwrap().clone();
    let hold_z = after_hold[center].z;
    let hold_sag = (rest_z - hold_z).abs();
    assert!(
        hold_sag < 0.025,
        "rest sag too large: {hold_sag} m (the patch drifted off the bone)"
    );

    let mid_depth = 0.042;
    let deep_depth = 0.075;
    let rest_probe = region.probe_rest;
    let dir = region.press_dir;
    let _ = (rest_probe, dir);
    let body_now = |sim: &Simulation, name: &str, rest: character_core::math::Transform3| {
        sim.curr_pose
            .find(name)
            .map(|b| character_core::math::Transform3::from_translation_rotation(b.translation, b.rotation))
            .unwrap_or(rest)
    };
    // Mid press, following the current thigh frame.
    for i in 0..48 {
        let a = (i + 1) as f32 / 48.0;
        let now = body_now(&sim, &attach, thigh_rest);
        sim.set_probe(Some(region.probe_world_at(thigh_rest, now, mid_depth * a)));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let mid = sim.soft_positions();
    let mid_thigh = sim.curr_pose.find(&attach).unwrap().clone();
    let mid_pelvis = sim.curr_pose.find("pelvis").unwrap().clone();
    let mid_dent = local_inward(&after_hold[center], &hold_thigh, &mid[center], &mid_thigh);
    // Deep press.
    for i in 0..48 {
        let a = (i + 1) as f32 / 48.0;
        let now = body_now(&sim, &attach, thigh_rest);
        sim.set_probe(Some(region.probe_world_at(thigh_rest, now, mid_depth + (deep_depth - mid_depth) * a)));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let deep = sim.soft_positions();
    let deep_thigh = sim.curr_pose.find(&attach).unwrap().clone();
    let deep_pelvis = sim.curr_pose.find("pelvis").unwrap().clone();
    let deep_foot_l = sim.curr_pose.find("foot_l").unwrap().clone();
    let deep_foot_r = sim.curr_pose.find("foot_r").unwrap().clone();
    let deep_dent = local_inward(&after_hold[center], &hold_thigh, &deep[center], &deep_thigh);
    // A far lateral surface border vs the centre, in the host frame.
    let border = region.index(2, cols - 1, 0);
    let border_dent = local_inward(&after_hold[border], &hold_thigh, &deep[border], &deep_thigh);
    let mut bulge = 0.0f32;
    for &i in &region.surface_ring_indices() {
        let outward = -local_inward(&after_hold[i], &hold_thigh, &deep[i], &deep_thigh);
        if outward > bulge {
            bulge = outward;
        }
    }
    assert!(
        deep_dent > 0.016,
        "deep press must dent the centre in the thigh frame, dent={deep_dent} m"
    );
    assert!(
        mid_dent > 0.006 && mid_dent < deep_dent + 0.005,
        "mid dent {mid_dent} should be a shallower local press than deep {deep_dent}"
    );
    assert!(
        border_dent < deep_dent * 0.85 + 0.008,
        "border local dent {border_dent} vs centre {deep_dent}: looks like a rigid chunk"
    );
    assert!(
        bulge > 0.004,
        "deep press must raise a surrounding bulge, max outward={bulge} m"
    );

    let mid_drop = hold_pelvis.translation.y - mid_pelvis.translation.y;
    let deep_drop = hold_pelvis.translation.y - deep_pelvis.translation.y;
    let mid_yaw = hold_thigh.rotation.angle_between(mid_thigh.rotation).to_degrees();
    let deep_yaw = hold_thigh.rotation.angle_between(deep_thigh.rotation).to_degrees();
    let foot_l_shift = (deep_foot_l.translation - hold_foot_l.translation).length();
    let foot_r_shift = (deep_foot_r.translation - hold_foot_r.translation).length();
    eprintln!(
        "stance mid_drop={mid_drop:.4} deep_drop={deep_drop:.4} mid_yaw={mid_yaw:.1} deep_yaw={deep_yaw:.1} foot_l={foot_l_shift:.4} foot_r={foot_r_shift:.4}"
    );
    assert!(
        mid_drop < 0.025 && deep_drop < 0.025,
        "pelvis drop mid={mid_drop} deep={deep_drop} m reads as a squat"
    );
    assert!(
        mid_yaw < 8.0 && deep_yaw < 16.0,
        "thigh yaw mid={mid_yaw} deep={deep_yaw} deg is too large for a standing press"
    );
    assert!(
        foot_l_shift < 0.24 && foot_r_shift < 0.24,
        "feet slipped: left {foot_l_shift} m, right {foot_r_shift} m"
    );

    // Release: retract the probe and let the springs recover.
    for i in 0..72 {
        let a = 1.0 - (i + 1) as f32 / 72.0;
        let now = body_now(&sim, &attach, thigh_rest);
        sim.set_probe(Some(region.probe_world_at(thigh_rest, now, deep_depth * a)));
        sim.step_once();
    }
    sim.set_probe(None);
    sim.step_seconds(0.8);
    let recovered = sim.soft_positions();
    let rec_thigh = sim.curr_pose.find(&attach).unwrap().clone();
    let rec_err = local_inward(&after_hold[center], &hold_thigh, &recovered[center], &rec_thigh).abs();
    assert!(
        rec_err < 0.015,
        "release must recover toward rest in the thigh frame, err={rec_err} m"
    );

    // Motors off: the lattice must stay on the falling thigh, not fly off.
    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.step_seconds(1.2);
    let limp = sim.soft_positions();
    let thigh = sim
        .curr_pose
        .find(&attach)
        .expect("thigh body")
        .translation;
    let rest_offset = (region.particles[center].rest_world
        - physics.body(&attach).unwrap().rest_world.translation)
        .length();
    let limp_offset = (limp[center] - thigh).length();
    assert!(
        (limp_offset - rest_offset).abs() < 0.08,
        "soft centre must follow the thigh after motors-off (rest offset {rest_offset}, limp {limp_offset})"
    );

    let rec = sim.recording.clone().expect("recording");
    let (replay, _poses, replay_soft) =
        replay_session_with_soft(physics, ActiveRagdollController::default(), &rec, region);
    assert_eq!(replay_soft.len(), rec.frames.len());
    let mut max = 0.0f32;
    for (live, replay_p) in rec.frames.iter().zip(replay_soft.iter()) {
        if live.soft_particles.is_empty() {
            continue;
        }
        for (a, b) in live.soft_particles.iter().zip(replay_p.iter()) {
            let d = (Vec3::from_array(*a) - *b).length();
            if d > max {
                max = d;
            }
        }
    }
    assert!(
        max < 1e-4,
        "live vs replay soft particles drifted by {max} m"
    );
    let _ = replay;
    let _ = mid_dent;
}


fn local_inward(
    hold_p: &Vec3,
    hold_thigh: &character_core::pose::BodyState,
    now_p: &Vec3,
    now_thigh: &character_core::pose::BodyState,
) -> f32 {
    let hold_l = hold_thigh.rotation.inverse() * (*hold_p - hold_thigh.translation);
    let now_l = now_thigh.rotation.inverse() * (*now_p - now_thigh.translation);
    let outward = hold_l.normalize_or(Vec3::Z);
    (hold_l - now_l).dot(outward)
}
