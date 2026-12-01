use character_controller::ActiveRagdollController;
use character_core::math::Quat;
use character_import_gltf::import_gltf;
use character_rapier_adapter::Simulation;

fn angle(a: Quat, b: Quat) -> f32 {
    let mut e = (a.inverse() * b).normalize();
    if e.w < 0.0 {
        e = -e;
    }
    2.0 * e.w.clamp(-1.0, 1.0).acos()
}

fn main() {
    let asset = import_gltf("data/samples/MPFB2-Adult.glb").expect("import");
    let def = asset.physics.expect("physics");
    let mut sim = Simulation::new(
        def.clone(),
        ActiveRagdollController { motors_enabled: true, stance_enabled: true },
    );

    println!("=== mass properties after additional inertia ===");
    for name in ["pelvis","spine_01","spine_02","spine_03","neck_01","head","upperarm_l"] {
        let h = *sim.world.body_handles.get(name).unwrap();
        let rb = sim.world.bodies.get(h).unwrap();
        let mp = rb.mass_properties();
        let i = mp.local_mprops.principal_inertia();
        let mean = (i.x + i.y + i.z) / 3.0;
        let com = mp.local_mprops.local_com;
        println!(
            "{name:12} mass={:.4} inv_mass={:.6} meanI={:.5} I=({:.5},{:.5},{:.5}) com=({:.4},{:.4},{:.4}) locked={:?}",
            rb.mass(),
            mp.local_mprops.inv_mass,
            mean, i.x, i.y, i.z,
            com.x, com.y, com.z,
            rb.is_fixed()
        );
    }

    let names = ["pelvis","spine_01","spine_02","spine_03","neck_01","head"];
    let rest: Vec<_> = names.iter().map(|n| {
        let b = sim.curr_pose.find(n).unwrap();
        (b.translation, b.rotation)
    }).collect();

    sim.step_seconds(1.0);
    println!("\n=== hold 1.0s ===");
    for (i, name) in names.iter().enumerate() {
        let b = sim.curr_pose.find(name).unwrap();
        let dpos = (b.translation - rest[i].0).length();
        let drot = angle(rest[i].1, b.rotation).to_degrees();
        println!("  {name:12} dpos={dpos:.5} drot={drot:.3} y={:.4}", b.translation.y);
    }

    let mut limp = Simulation::new(
        def,
        ActiveRagdollController { motors_enabled: false, stance_enabled: false },
    );
    limp.step_seconds(1.2);
    println!("\n=== collapse 1.2s ===");
    for name in names {
        let b = limp.curr_pose.find(name).unwrap();
        println!("  {name:12} y={:.4} pos=({:.3},{:.3},{:.3})", b.translation.y, b.translation.x, b.translation.y, b.translation.z);
    }
}
