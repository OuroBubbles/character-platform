//! Vita bust Rapier soft tissue: local dent, recover, standing, motors-off follow, replay.

use character_controller::{rest_targets, ActiveRagdollController};
use character_core::{build_vita_bust_region, Vec3};
use character_import_gltf::{extract_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_soft, Simulation};
use character_recording::RecordingParams;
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
        notes: "vita bust soft press".into(),
    }
}

fn local_inward(
    hold_p: &Vec3,
    hold_th: &character_core::pose::BodyState,
    now_p: &Vec3,
    now_th: &character_core::pose::BodyState,
) -> f32 {
    let hold_l = hold_th.rotation.inverse() * (*hold_p - hold_th.translation);
    let now_l = now_th.rotation.inverse() * (*now_p - now_th.translation);
    let outward = hold_l.normalize_or(Vec3::Z);
    (hold_l - now_l).dot(outward)
}

fn finite(pos: &[Vec3]) -> bool {
    pos.iter().all(|p| p.is_finite())
}

#[test]
fn vita_bust_press_dents_locally_and_recovers() {
    let asset = import_gltf(vita()).expect("import");
    let mesh = extract_skinned_mesh(vita(), Some("Body.baked")).expect("body");
    let mut physics = asset.physics.clone().expect("physics");
    physics.timestep_hz = 120;
    physics.prepare_for_bust_press();
    let region =
        build_vita_bust_region(&mesh, &physics, &asset.skeleton).expect("bust region");
    assert_eq!(region.layers, 3);
    assert_eq!(region.particle_count(), 126);
    let center = region.surface_center_index();
    let attach = region.attach_body.clone();
    let chest_rest = physics.body(&attach).unwrap().rest_world;

    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    sim.attach_soft_region(region.clone());
    sim.set_targets(rest_targets(&physics));
    sim.start_recording(params(&asset.identity.source_path.to_string_lossy()));

    sim.step_seconds(0.8);
    let after_hold = sim.soft_positions();
    assert!(finite(&after_hold));
    let hold_chest = sim.curr_pose.find(&attach).unwrap().clone();
    let hold_pelvis = sim.curr_pose.find("pelvis").unwrap().clone();
    let hold_sag = (region.particles[center].rest_world - after_hold[center]).length();
    assert!(
        hold_sag < 0.025,
        "rest sag too large: {hold_sag} m"
    );

    let mid_depth = 0.022;
    let deep_depth = 0.036;
    let body_now = |sim: &Simulation| {
        sim.curr_pose
            .find(&attach)
            .map(|b| {
                character_core::math::Transform3::from_translation_rotation(b.translation, b.rotation)
            })
            .unwrap_or(chest_rest)
    };
    for i in 0..48 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(region.probe_world_at(chest_rest, body_now(&sim), mid_depth * a)));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let mid = sim.soft_positions();
    let mid_chest = sim.curr_pose.find(&attach).unwrap().clone();
    let mid_dent = local_inward(&after_hold[center], &hold_chest, &mid[center], &mid_chest);
    let mid_pelvis = sim.curr_pose.find("pelvis").unwrap().clone();

    for i in 0..48 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(region.probe_world_at(
            chest_rest,
            body_now(&sim),
            mid_depth + (deep_depth - mid_depth) * a,
        )));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    let deep = sim.soft_positions();
    assert!(finite(&deep));
    let deep_chest = sim.curr_pose.find(&attach).unwrap().clone();
    let deep_pelvis = sim.curr_pose.find("pelvis").unwrap().clone();
    let deep_dent = local_inward(&after_hold[center], &hold_chest, &deep[center], &deep_chest);
    let border = region.index(2, region.cols - 1, 0);
    let border_dent = local_inward(&after_hold[border], &hold_chest, &deep[border], &deep_chest);
    let mut bulge = 0.0f32;
    for &i in &region.surface_ring_indices() {
        bulge = bulge.max(-local_inward(
            &after_hold[i],
            &hold_chest,
            &deep[i],
            &deep_chest,
        ));
    }
    let pelvis_drop = hold_pelvis.translation.y - deep_pelvis.translation.y;
    assert!(
        deep_dent > 0.012,
        "deep press must dent the centre, dent={deep_dent} m"
    );
    assert!(
        mid_dent > 0.005 && mid_dent < deep_dent + 0.008,
        "mid dent {mid_dent} should be a shallower local press than deep {deep_dent}"
    );
    assert!(
        border_dent < deep_dent * 0.85 + 0.010,
        "border local dent {border_dent} vs centre {deep_dent}: looks like a rigid chunk"
    );
    // A visible bulge is desirable but not required if the breast is small;
    // still report and guard against a huge inverted bulge / explosion.
    assert!(bulge.is_finite() && bulge < 0.08, "bulge exploded: {bulge}");
    assert!(
        pelvis_drop < 0.10,
        "torso squatted under the press, pelvis drop={pelvis_drop} m"
    );
    let _ = mid_pelvis;

    // Jump the probe far in one step so a gradual retract cannot drag
    // the breast (and the upper chest) along with the kinematic ball.
    let far = region.probe_rest - region.press_dir * 0.25;
    sim.set_probe(Some(far));
    sim.step_seconds(1.2);
    let rec = sim.soft_positions();
    let rec_chest = sim.curr_pose.find(&attach).unwrap().clone();
    let recover = local_inward(&after_hold[center], &hold_chest, &rec[center], &rec_chest).abs();
    assert!(
        recover < 0.015,
        "bust did not recover after release, err={recover} m"
    );
    let rec_chest_err = (rec_chest.translation - hold_chest.translation).length();
    assert!(
        rec_chest_err < 0.08,
        "torso did not return after release, chest err={rec_chest_err} m"
    );

    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp = sim.soft_positions();
    assert!(finite(&limp), "limp bust was non-finite");
    let limp_chest = sim.curr_pose.find(&attach).unwrap().clone();
    let rest_off = (region.particles[center].rest_world - chest_rest.translation).length();
    let limp_off = (limp[center] - limp_chest.translation).length();
    let limp_follow = (limp_off - rest_off).abs();
    assert!(
        limp_follow < 0.20,
        "bust detached or exploded during limp, follow={limp_follow} m"
    );

    let recording = sim.recording.clone().expect("recording");
    let (_replay, _poses, replay_soft) = replay_session_with_soft(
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
        "rest/press live-vs-replay must stay bit-exact, pre_soft={pre_soft}"
    );
    assert!(
        limp_soft.is_finite() && limp_soft < 0.80,
        "limp replay exploded, limp_soft={limp_soft}"
    );
    eprintln!(
        "vita bust: mid={:.1} cm deep={:.1} cm bulge={:.1} cm recover={:.1} mm pelvis_drop={:.1} cm pre-limp={:.6} limp={:.4}",
        mid_dent * 100.0,
        deep_dent * 100.0,
        bulge * 100.0,
        recover * 1000.0,
        pelvis_drop * 100.0,
        pre_soft,
        limp_soft
    );
}
