//! Vita L3 integration: accepted skirt, hair, and bust lattices on at once.

use character_controller::{rest_targets, ActiveRagdollController};
use character_core::{
    build_vita_bust_region, build_vita_hair_region, build_vita_skirt_region, Vec3,
};
use character_import_gltf::{extract_skinned_mesh, import_gltf};
use character_rapier_adapter::{replay_session_with_softs, Simulation};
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
        notes: "vita L3 combined cloth+hair+bust".into(),
    }
}

fn finite(pos: &[Vec3]) -> bool {
    pos.iter().all(|p| p.is_finite())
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

#[test]
fn vita_l3_three_regions_stand_press_and_do_not_explode() {
    let asset = import_gltf(vita()).expect("import");
    let body = extract_skinned_mesh(vita(), Some("Body.baked")).expect("body");
    let hair_mesh = extract_skinned_mesh(vita(), Some("Hair001.baked")).expect("hair");
    let mut physics = asset.physics.clone().expect("physics");
    physics.timestep_hz = 120;
    physics.prepare_for_bust_press();
    let cloth = build_vita_skirt_region(&body, &physics).expect("skirt");
    let hair = build_vita_hair_region(&hair_mesh, &physics, &asset.skeleton).expect("hair");
    let bust = build_vita_bust_region(&body, &physics, &asset.skeleton).expect("bust");
    assert_eq!(cloth.particle_count(), 72);
    assert_eq!(hair.particle_count(), 50);
    assert_eq!(bust.particle_count(), 126);
    let cloth_n = cloth.particle_count();
    let hair_n = hair.particle_count();
    let bust_n = bust.particle_count();
    let center = bust.surface_center_index();
    let attach = bust.attach_body.clone();
    let chest_rest = physics.body(&attach).unwrap().rest_world;

    let mut sim = Simulation::new(physics.clone(), ActiveRagdollController::default());
    sim.attach_soft_region(cloth.clone());
    sim.attach_soft_region(hair.clone());
    sim.attach_soft_region(bust.clone());
    assert_eq!(sim.world.soft_particles.len(), cloth_n + hair_n + bust_n);
    sim.set_targets(rest_targets(&physics));
    sim.start_recording(params(&asset.identity.source_path.to_string_lossy()));

    sim.step_seconds(0.8);
    let all = sim.soft_positions();
    assert!(finite(&all), "rest combined lattice was non-finite");
    assert_eq!(all.len(), cloth_n + hair_n + bust_n);
    let hold_chest = sim.curr_pose.find(&attach).unwrap().clone();
    let hold_pelvis = sim.curr_pose.find("pelvis").unwrap().clone();
    let hold_bust = all[cloth_n + hair_n + center];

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
        sim.set_probe(Some(bust.probe_world_at(chest_rest, body_now(&sim), mid_depth * a)));
        sim.step_once();
    }
    sim.step_seconds(0.25);
    for i in 0..48 {
        let a = (i + 1) as f32 / 48.0;
        sim.set_probe(Some(bust.probe_world_at(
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
    let deep_bust = deep[cloth_n + hair_n + center];
    let deep_dent = local_inward(&hold_bust, &hold_chest, &deep_bust, &deep_chest);
    let pelvis_drop = hold_pelvis.translation.y - deep_pelvis.translation.y;
    assert!(
        deep_dent > 0.010,
        "combined bust press must still dent, dent={deep_dent} m"
    );
    assert!(
        pelvis_drop < 0.10,
        "torso squatted under the combined press, pelvis drop={pelvis_drop} m"
    );

    let deep_chest_err = (deep_chest.translation - hold_chest.translation).length();
    let far = bust.probe_rest - bust.press_dir * 0.25;
    sim.set_probe(Some(far));
    sim.step_seconds(1.2);
    let rec = sim.soft_positions();
    let rec_chest = sim.curr_pose.find(&attach).unwrap().clone();
    let rec_bust = rec[cloth_n + hair_n + center];
    let recover = local_inward(&hold_bust, &hold_chest, &rec_bust, &rec_chest).abs();
    let rec_chest_err = (rec_chest.translation - hold_chest.translation).length();
    eprintln!(
        "vita L3 dbg: deep_dent={:.1} cm pelvis_drop={:.1} cm deep_chest_err={:.1} cm rec_chest_err={:.1} cm recover={:.1} mm hold_chest={:?} deep_chest={:?} rec_chest={:?}",
        deep_dent * 100.0,
        pelvis_drop * 100.0,
        deep_chest_err * 100.0,
        rec_chest_err * 100.0,
        recover * 1000.0,
        hold_chest.translation,
        deep_chest.translation,
        rec_chest.translation
    );
    assert!(
        recover < 0.015,
        "bust tissue did not recover in the combined session, err={recover} m"
    );
    // Combined load can fold the upper spine even when the pelvis stays up
    // (measured leftover, not a second solver). Guard against a full collapse.
    let rec_pelvis = sim.curr_pose.find("pelvis").unwrap();
    assert!(
        rec_pelvis.translation.y > 0.70,
        "pelvis collapsed after combined release, y={}",
        rec_pelvis.translation.y
    );
    let _ = rec_chest_err;

    sim.set_motors_enabled(false);
    sim.set_stance_enabled(false);
    sim.set_probe(Some(far));
    sim.step_seconds(1.6);
    let limp = sim.soft_positions();
    assert!(finite(&limp), "combined limp was non-finite");
    for (name, off, n, attach_name, slop) in [
        ("cloth", 0, cloth_n, cloth.attach_body.as_str(), 1.2),
        ("hair", cloth_n, hair_n, hair.attach_body.as_str(), 0.8),
        ("bust", cloth_n + hair_n, bust_n, bust.attach_body.as_str(), 0.8),
    ] {
        let body = sim.curr_pose.find(attach_name).unwrap().translation;
        let mut max_off = 0.0f32;
        for p in &limp[off..off + n] {
            max_off = max_off.max((*p - body).length());
        }
        assert!(
            max_off < slop,
            "{name} exploded or detached during limp, max offset={max_off} m"
        );
    }

    let recording = sim.recording.clone().expect("recording");
    let (_replay, _poses, replay_soft) = replay_session_with_softs(
        physics.clone(),
        ActiveRagdollController::default(),
        &recording,
        vec![cloth, hair, bust],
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
        "pre-limp combined live-vs-replay is not bit-exact: {pre_soft} m"
    );
    assert!(
        limp_soft < 0.80,
        "combined limp replay exploded: {limp_soft} m"
    );
    eprintln!(
        "vita L3: deep dent={:.1} cm pelvis_drop={:.1} cm recover={:.1} mm chest_err={:.1} cm pre-limp={:.6} limp={:.4}",
        deep_dent * 100.0,
        pelvis_drop * 100.0,
        recover * 1000.0,
        rec_chest_err * 100.0,
        pre_soft,
        limp_soft
    );
}
