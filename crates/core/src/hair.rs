//! Vita hair spring bones (route L3, first hair slice).
//!
//! Engine-agnostic rest geometry and visual binds only. A Rapier (or other)
//! backend instantiates the particles and springs. No Bevy or Rapier types
//! live here, and this is not a second solver (no XPBD / FEM).
//!
//! The asset already has authored `HairJoint-*` spring-bone chains under the
//! head (15 chains, 50 joints, a short bob with side locks, top tufts, nape
//! and fringe). This module places one particle on each joint, spring-attaches
//! the chain roots to the head, and lets the hanging bones swing under gravity.

use crate::math::Vec3;
use crate::physics::PhysicsDefinition;
use crate::skeleton::Skeleton;
use crate::soft::{
    SkinnedMeshData, SoftParticleDef, SoftRegionDef, SoftSpringDef, SoftVertexBind,
};

/// True for the authored VRoid/UniVRM hair spring-bone joints on Vita.
pub fn is_vita_hair_joint(name: &str) -> bool {
    name.contains("HairJoint")
}

/// One particle per authored `HairJoint`, chained as in the skeleton, attached
/// to the `head` body. Visual `Hair001.baked` verts that are weighted to those
/// joints follow the particles in bind space; the rest of the character is
/// left to the existing ragdoll / GPU skinning path.
pub fn build_vita_hair_region(
    mesh: &SkinnedMeshData,
    physics: &PhysicsDefinition,
    skeleton: &Skeleton,
) -> Option<SoftRegionDef> {
    const MASS_ROOT: f32 = 0.012;
    const MASS_HANG: f32 = 0.008;
    const RAD_ROOT: f32 = 0.010;
    const RAD_HANG: f32 = 0.011;
    const K_STRETCH: f32 = 16.0;
    const D_STRETCH: f32 = 5.0;
    const K_BEND: f32 = 5.0;
    const D_BEND: f32 = 3.5;
    const K_NEIGHBOR: f32 = 5.0;
    const D_NEIGHBOR: f32 = 4.0;
    const NEIGHBOR_MAX: f32 = 0.065;

    let head = physics.body("head")?;
    let worlds = skeleton.rest_world();

    // Chains: a hair joint whose parent is not a hair joint is a root.
    let mut hair_ids: Vec<usize> = skeleton
        .bones
        .iter()
        .enumerate()
        .filter(|(_, b)| is_vita_hair_joint(&b.name))
        .map(|(i, _)| i)
        .collect();
    if hair_ids.is_empty() {
        // Fall back to mesh joint names if the skeleton was not imported
        // with the HairJoint helpers (should not happen for Vita.vrm).
        return None;
    }
    hair_ids.sort_unstable();

    let is_hair_id = |id: usize| skeleton.bones.get(id).is_some_and(|b| is_vita_hair_joint(&b.name));

    let mut roots: Vec<usize> = hair_ids
        .iter()
        .copied()
        .filter(|&i| {
            match skeleton.bones[i].parent {
                None => true,
                Some(p) => !is_hair_id(p.index()),
            }
        })
        .collect();
    // Keep a stable, source-order layout so tests and stills are repeatable.
    roots.sort_unstable();
    if roots.is_empty() {
        return None;
    }

    let mut chains: Vec<Vec<usize>> = Vec::new();
    for root in roots {
        let mut chain = vec![root];
        let mut cur = root;
        loop {
            let kids: Vec<usize> = skeleton
                .children_of(skeleton.bones[cur].id)
                .filter(|c| is_vita_hair_joint(&c.name))
                .map(|c| c.id.index())
                .collect();
            if kids.len() != 1 {
                // Vita hair is linear chains; stop if the asset ever forks.
                break;
            }
            chain.push(kids[0]);
            cur = kids[0];
        }
        chains.push(chain);
    }

    let mut particles = Vec::new();
    let mut rest_surface = Vec::new();
    let mut joint_to_particle: Vec<(String, usize)> = Vec::new();
    let mut chain_ranges: Vec<(usize, usize)> = Vec::new();

    for chain in &chains {
        let start = particles.len();
        let last = chain.len() - 1;
        for (depth, &id) in chain.iter().enumerate() {
            let rest = worlds[id].translation;
            let is_root = depth == 0;
            let is_tip = depth == last;
            // Styled short hair is not a hanging sheet: a decreasing head-anchor
            // spring keeps short tufts from flopping into pendulums, while the
            // tip is still soft enough to lag. Roots stay firmly attached.
            let (attach_stiffness, attach_damping) = match depth {
                0 => (280.0, 36.0),
                1 => (28.0, 10.0),
                2 => (6.0, 4.0),
                _ => (2.0, 2.5),
            };
            let body_anchor_local = head.rest_world.inverse().transform_point(rest);
            let layer = if is_root {
                0
            } else if is_tip {
                2
            } else {
                1
            };
            particles.push(SoftParticleDef {
                rest_world: rest,
                mass: if is_root { MASS_ROOT } else { MASS_HANG },
                radius: if is_root { RAD_ROOT } else { RAD_HANG },
                attach_stiffness,
                attach_damping,
                body_anchor_local,
                layer,
            });
            rest_surface.push(rest);
            joint_to_particle.push((skeleton.bones[id].name.clone(), particles.len() - 1));
        }
        chain_ranges.push((start, particles.len()));
    }
    if particles.len() < 4 {
        return None;
    }

    let mut springs = Vec::new();
    let mut add = |a: usize, b: usize, k: f32, d: f32| {
        if a == b {
            return;
        }
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        if springs.iter().any(|s: &SoftSpringDef| s.a == a && s.b == b) {
            return;
        }
        let rest_length = (rest_surface[a] - rest_surface[b]).length().max(0.002);
        springs.push(SoftSpringDef {
            a,
            b,
            rest_length,
            stiffness: k,
            damping: d,
        });
    };
    for &(start, end) in &chain_ranges {
        let n = end - start;
        for i in 0..n.saturating_sub(1) {
            add(start + i, start + i + 1, K_STRETCH, D_STRETCH);
        }
        for i in 0..n.saturating_sub(2) {
            add(start + i, start + i + 2, K_BEND, D_BEND);
        }
    }
    // Weak neighbour springs so the short bob keeps a shell instead of
    // becoming 15 independent strands. Still Rapier SpringJoints.
    for i in 0..particles.len() {
        for j in (i + 1)..particles.len() {
            let same_chain = chain_ranges
                .iter()
                .any(|&(s, e)| i >= s && i < e && j >= s && j < e);
            if same_chain {
                continue;
            }
            let dist = (rest_surface[i] - rest_surface[j]).length();
            if dist > 0.004 && dist <= NEIGHBOR_MAX {
                add(i, j, K_NEIGHBOR, D_NEIGHBOR);
            }
        }
    }

    let name_to_particle = |name: &str| -> Option<usize> {
        joint_to_particle
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, i)| *i)
    };

    let mut vertices = Vec::new();
    for i in 0..mesh.positions.len() {
        let mut hair_w = 0.0f32;
        let mut pairs: Vec<(usize, f32)> = Vec::new();
        for k in 0..4 {
            let w = mesh.weights[i][k];
            if w <= 1e-5 {
                continue;
            }
            let Some(jname) = mesh.joint_names.get(mesh.joints[i][k] as usize) else {
                continue;
            };
            if let Some(pi) = name_to_particle(jname) {
                hair_w += w;
                if let Some(existing) = pairs.iter_mut().find(|(p, _)| *p == pi) {
                    existing.1 += w;
                } else {
                    pairs.push((pi, w));
                }
            }
        }
        if hair_w < 0.15 {
            continue;
        }
        // Fill remaining lattice slots with nearby particles of the dominant chain.
        if let Some(&(dom, _)) = pairs
            .iter()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        {
            let p = mesh.positions[i];
            let mut extras: Vec<(usize, f32)> = (0..rest_surface.len())
                .filter(|j| !pairs.iter().any(|(p, _)| p == j))
                .map(|j| (j, (rest_surface[j] - p).length_squared()))
                .collect();
            extras.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
            for (j, _) in extras.into_iter().take(9 - pairs.len()) {
                // Prefer the same chain as the dominant influence.
                let _ = dom;
                pairs.push((j, 0.0));
            }
        }
        // Rebuild weights as a compact Gaussian around the already-chosen
        // particles, then renormalize. Dominant skin weights stay in front.
        let p = mesh.positions[i];
        let mut lattice = [(0u16, 0.0f32); 9];
        let mut sum = 0.0f32;
        for (slot, &(pi, skin_w)) in pairs.iter().take(9).enumerate() {
            let d2 = (rest_surface[pi] - p).length_squared();
            let wt = skin_w.max(0.02) * (-d2 / (2.0 * 0.03 * 0.03)).exp();
            lattice[slot] = (pi as u16, wt);
            sum += wt;
        }
        if sum > 1e-8 {
            for pair in &mut lattice {
                pair.1 /= sum;
            }
        } else {
            lattice[0] = (pairs[0].0 as u16, 1.0);
        }
        let mut rest_l = Vec3::ZERO;
        for &(li, lw) in &lattice {
            if lw == 0.0 {
                continue;
            }
            if let Some(q) = rest_surface.get(li as usize) {
                rest_l += *q * lw;
            }
        }
        let blend = smoothstep(0.15, 0.70, hair_w);
        vertices.push(SoftVertexBind {
            vertex: i as u32,
            bind_position: p,
            joints: mesh.joints[i],
            weights: mesh.weights[i],
            lattice,
            residual: p - rest_l,
            blend,
        });
    }
    if vertices.is_empty() {
        return None;
    }

    // A slightly smaller skull than the ragdoll head capsule, so hanging
    // particles (which rest on the scalp, often inside that capsule) are not
    // born in penetration. Local to the head body.
    let cranial_world = head.rest_world.translation + Vec3::Y * 0.08;
    let mut min_hang = f32::MAX;
    for p in particles.iter().filter(|p| p.layer != 0) {
        min_hang = min_hang.min((p.rest_world - cranial_world).length() - p.radius);
    }
    let skull_radius = (min_hang - 0.006).clamp(0.045, 0.085);
    let skull_proxy_local = head.rest_world.inverse().transform_point(cranial_world);

    // Light probe aimed at the character-left side-lock tip (world +X, Vita
    // faces −Z). Inward horizontal stroke; parked far enough not to graze
    // a yawing lock.
    // Lowest character-left (+X) tip — the hanging side lock, not the top tuft.
    let tip_idx = particles
        .iter()
        .enumerate()
        .filter(|(_, p)| p.layer == 2 && p.rest_world.x > 0.02)
        .min_by(|a, b| a.1.rest_world.y.partial_cmp(&b.1.rest_world.y).unwrap())
        .map(|(i, _)| i)
        .unwrap_or(0);
    let tip = rest_surface[tip_idx];
    let press_dir = Vec3::new(-tip.x, 0.0, -tip.z).normalize_or(Vec3::X);
    let probe_radius = 0.030;
    let probe_rest = tip - press_dir * (RAD_HANG + probe_radius + 0.18);

    Some(SoftRegionDef {
        name: "vita_hair".into(),
        attach_body: "head".into(),
        mesh_name: mesh.mesh_name.clone(),
        rows: 1,
        cols: particles.len() as u32,
        layers: 1,
        particles,
        springs,
        vertices,
        bind_positions: mesh.positions.clone(),
        inverse_binds: mesh.inverse_binds.clone(),
        joint_names: mesh.joint_names.clone(),
        probe_radius,
        probe_rest,
        press_dir,
        volume_cells: vec![],
        volume_rest: vec![],
        volume_stiffness: 0.0,
        bulge_stiffness: 0.0,
        collide_with_body: true,
        self_collision: false,
        skull_proxy_radius: skull_radius,
        skull_proxy_local,
    })
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Indices of hanging tip particles (layer == 2).
pub fn hair_tip_indices(region: &SoftRegionDef) -> Vec<usize> {
    region
        .particles
        .iter()
        .enumerate()
        .filter(|(_, p)| p.layer == 2)
        .map(|(i, _)| i)
        .collect()
}

/// Rigid (welded-to-head) world positions of the hair particles at `head_now`.
pub fn welded_hair_positions(region: &SoftRegionDef, head_now: crate::math::Transform3) -> Vec<Vec3> {
    let head_rest_inv = region
        .particles
        .first()
        .map(|p| {
            // body_anchor_local is already in the head rest frame.
            let _ = p;
        });
    let _ = head_rest_inv;
    region
        .particles
        .iter()
        .map(|p| head_now.transform_point(p.body_anchor_local))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Mat4, Quat, Transform3};
    use crate::physics::{
        ColliderShape, CollisionProxy, PhysicsDefinition, RigidBodyDef, DEFAULT_PHYSICS_HZ,
    };
    use crate::skeleton::{Bone, BoneId, Skeleton};
    use crate::soft::deform_bind_positions;

    fn hair_skeleton() -> Skeleton {
        // Head + two 3-joint side locks.
        let mut bones = vec![Bone {
            id: BoneId(0),
            name: "head".into(),
            parent: None,
            rest_local: Transform3::from_translation(Vec3::new(0.0, 1.46, 0.0)),
        }];
        let mut add = |name: &str, parent: u32, local: Vec3| {
            let id = bones.len() as u32;
            bones.push(Bone {
                id: BoneId(id),
                name: name.into(),
                parent: Some(BoneId(parent)),
                rest_local: Transform3::from_translation(local),
            });
            id
        };
        let l0 = add("HairJoint-L0", 0, Vec3::new(0.12, 0.10, 0.00));
        let l1 = add("HairJoint-L1", l0, Vec3::new(0.00, -0.04, -0.01));
        let _l2 = add("HairJoint-L2", l1, Vec3::new(0.00, -0.04, -0.01));
        let r0 = add("HairJoint-R0", 0, Vec3::new(-0.12, 0.10, 0.00));
        let r1 = add("HairJoint-R1", r0, Vec3::new(0.00, -0.04, -0.01));
        let _r2 = add("HairJoint-R2", r1, Vec3::new(0.00, -0.04, -0.01));
        let mut aliases = std::collections::HashMap::new();
        aliases.insert("head".into(), BoneId(0));
        Skeleton {
            bones,
            inverse_bind: vec![],
            aliases,
        }
    }

    fn hair_mesh(skeleton: &Skeleton) -> SkinnedMeshData {
        let worlds = skeleton.rest_world();
        let mut positions = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        // joint 0 = head, 1.. = hair in skeleton order skipping the head.
        for (i, bone) in skeleton.bones.iter().enumerate().skip(1) {
            positions.push(worlds[i].translation);
            joints.push([i as u16, 0, 0, 0]);
            weights.push([1.0, 0.0, 0.0, 0.0]);
            let _ = bone;
        }
        // A few extra verts blended between the left-chain joints.
        positions.push((worlds[1].translation + worlds[2].translation) * 0.5);
        joints.push([1, 2, 0, 0]);
        weights.push([0.6, 0.4, 0.0, 0.0]);
        let n = positions.len();
        let names: Vec<String> = skeleton.bones.iter().map(|b| b.name.clone()).collect();
        let inverse_binds: Vec<Mat4> = worlds.iter().map(|w| w.to_mat4().inverse()).collect();
        SkinnedMeshData {
            mesh_name: "Hair001.baked".into(),
            positions,
            normals: vec![Vec3::Z; n],
            joints,
            weights,
            inverse_binds,
            joint_names: names,
            morph_targets: Vec::new(),
        }
    }

    fn head_physics() -> PhysicsDefinition {
        PhysicsDefinition {
            format_version: 1,
            timestep_hz: DEFAULT_PHYSICS_HZ,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ground_y: -0.12,
            bodies: vec![RigidBodyDef {
                name: "head".into(),
                bone: crate::skeleton::BoneId(0),
                welded_bones: vec![],
                mass: 4.5,
                collider: CollisionProxy {
                    name: "head".into(),
                    shape: ColliderShape::Capsule {
                        half_height: 0.06,
                        radius: 0.10,
                    },
                    local: Transform3::IDENTITY,
                },
                rest_world: Transform3::from_translation_rotation(
                    Vec3::new(0.0, 1.46, 0.0),
                    Quat::IDENTITY,
                ),
                linear_damping: 0.2,
                angular_damping: 0.2,
            }],
            joints: vec![],
            stance: None,
            support_omega_scale: 1.0,
            torso_omega_scale: 1.0,
        }
    }

    #[test]
    fn synthetic_hair_builds_spring_bone_chains() {
        let skeleton = hair_skeleton();
        let mesh = hair_mesh(&skeleton);
        let physics = head_physics();
        let region = build_vita_hair_region(&mesh, &physics, &skeleton).expect("region");
        assert_eq!(region.attach_body, "head");
        assert_eq!(region.particle_count(), 6, "two 3-joint chains");
        assert!(region.collide_with_body);
        assert!(region.skull_proxy_radius > 0.04);
        let roots = region
            .particles
            .iter()
            .filter(|p| p.layer == 0)
            .count();
        let tips = hair_tip_indices(&region);
        assert_eq!(roots, 2);
        assert_eq!(tips.len(), 2);
        assert!(region
            .particles
            .iter()
            .filter(|p| p.layer == 0)
            .all(|p| p.attach_stiffness > 100.0));
        assert!(region
            .particles
            .iter()
            .filter(|p| p.layer != 0)
            .all(|p| p.attach_stiffness > 0.0 && p.attach_stiffness < 100.0));
        // Stretch springs along each 3-bone chain (2 per chain) plus bends.
        assert!(
            region.springs.len() >= 4,
            "need along-chain springs, got {}",
            region.springs.len()
        );
        assert!(region.vertices.len() >= 6);
        let rest: Vec<Vec3> = region.particles.iter().map(|p| p.rest_world).collect();
        let pose = crate::SkeletonPose::rest(&skeleton);
        let out = deform_bind_positions(&region, &skeleton, &pose, &rest);
        let mut max = 0.0f32;
        for v in &region.vertices {
            let i = v.vertex as usize;
            max = max.max((out[i] - region.bind_positions[i]).length());
        }
        assert!(max < 0.002, "rest deform moved hair skin by {max} m");
        // Welded helper must reproduce rest positions when the head is at rest.
        let welded = welded_hair_positions(&region, physics.body("head").unwrap().rest_world);
        for (a, b) in rest.iter().zip(welded.iter()) {
            assert!((*a - *b).length() < 1e-5);
        }
        let _ = Quat::IDENTITY;
    }
}
