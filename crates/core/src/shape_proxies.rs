//! Refit rigid collision proxies to a shaped skinned mesh. Bevy/Rapier-free.
//!
//! Capsule *axes* stay the ones produced by [`crate::physics::generate_humanoid`].
//! Only radius (and a slight mid-axis length) is rebuilt from rest-space
//! vertices after official body-shape morphs are applied. This is not a
//! uniform whole-body scale and does not invent morph data.

use std::collections::HashSet;

use crate::body_shape::canonical_body_shape_id;
use crate::math::Vec3;
use crate::physics::{ColliderShape, PhysicsDefinition, RigidBodyDef};
use crate::pose::SkeletonPose;
use crate::skeleton::Skeleton;
use crate::soft::{build_front_thigh_region, SkinnedMeshData, SkinnedMorphTarget, SoftRegionDef};

/// One body's capsule before/after a mesh-fit refit.
#[derive(Clone, Debug)]
pub struct ProxyRefitDelta {
    pub name: String,
    pub old_radius: f32,
    pub new_radius: f32,
    pub old_half_height: f32,
    pub new_half_height: f32,
    pub vertex_count: usize,
}

impl ProxyRefitDelta {
    pub fn radius_delta(&self) -> f32 {
        self.new_radius - self.old_radius
    }
}

/// Summary of a [`refit_proxies_from_shaped_mesh`] call.
#[derive(Clone, Debug, Default)]
pub struct ProxyRefitReport {
    pub bodies: Vec<ProxyRefitDelta>,
}

impl ProxyRefitReport {
    pub fn by_name(&self, name: &str) -> Option<&ProxyRefitDelta> {
        self.bodies.iter().find(|b| b.name == name)
    }
}

fn morph_name_matches(target: &str, query: &str) -> bool {
    if target.eq_ignore_ascii_case(query) {
        return true;
    }
    match (
        canonical_body_shape_id(target),
        canonical_body_shape_id(query),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Bind-space positions after applying named morph weights.
pub fn apply_morph_bind_positions(mesh: &SkinnedMeshData, weights: &[(String, f32)]) -> Vec<Vec3> {
    let mut pos = mesh.positions.clone();
    for (query, w) in weights {
        if w.abs() < 1e-6 {
            continue;
        }
        let Some(target) = mesh
            .morph_targets
            .iter()
            .find(|t| morph_name_matches(&t.name, query))
        else {
            continue;
        };
        let n = pos.len().min(target.deltas.len());
        for i in 0..n {
            pos[i] += *w * target.deltas[i];
        }
    }
    pos
}

/// Linear-blend skin of bind positions into world space at `pose`.
pub fn skin_mesh_positions(
    mesh: &SkinnedMeshData,
    bind: &[Vec3],
    skeleton: &Skeleton,
    pose: &SkeletonPose,
) -> Vec<Vec3> {
    use crate::math::Mat4;
    let mut joint_mats = vec![Mat4::IDENTITY; mesh.joint_names.len()];
    for (j, name) in mesh.joint_names.iter().enumerate() {
        let world = skeleton
            .find_by_name(name)
            .and_then(|b| pose.worlds.get(b.id.index()))
            .map(|t| t.to_mat4())
            .unwrap_or(Mat4::IDENTITY);
        let ibm = mesh
            .inverse_binds
            .get(j)
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        joint_mats[j] = world * ibm;
    }
    let n = bind.len().min(mesh.positions.len());
    let mut out = vec![Vec3::ZERO; n];
    for i in 0..n {
        let p = bind[i];
        let mut acc = Vec3::ZERO;
        let mut wsum = 0.0;
        if i < mesh.joints.len() && i < mesh.weights.len() {
            for k in 0..4 {
                let w = mesh.weights[i][k];
                if w == 0.0 {
                    continue;
                }
                let j = mesh.joints[i][k] as usize;
                if j >= joint_mats.len() {
                    continue;
                }
                acc += w * joint_mats[j].transform_point3(p);
                wsum += w;
            }
        }
        out[i] = if wsum > 1e-5 { acc } else { p };
    }
    out
}

fn primary_joint(joints: [u16; 4], weights: [f32; 4]) -> Option<u16> {
    let mut best_i = 0usize;
    let mut best_w = 0.0f32;
    for k in 0..4 {
        if weights[k] > best_w {
            best_w = weights[k];
            best_i = k;
        }
    }
    if best_w > 0.25 {
        Some(joints[best_i])
    } else {
        None
    }
}

fn body_joint_indices(body: &RigidBodyDef, skeleton: &Skeleton, mesh: &SkinnedMeshData) -> HashSet<u16> {
    let mut bone_ids = HashSet::new();
    bone_ids.insert(body.bone);
    bone_ids.extend(body.welded_bones.iter().copied());
    let mut out = HashSet::new();
    for (i, name) in mesh.joint_names.iter().enumerate() {
        if let Some(b) = skeleton.find_by_name(name) {
            if bone_ids.contains(&b.id) {
                out.insert(i as u16);
            }
        }
    }
    out
}

fn quantile(mut xs: Vec<f32>, q: f32) -> Option<f32> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(|a, b| a.total_cmp(b));
    let i = ((xs.len() - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize;
    Some(xs[i.min(xs.len() - 1)])
}

/// Rebuild each humanoid capsule's radius from the shaped rest-pose mesh.
///
/// The capsule axis (local rotation and mid-point along the bone) is kept
/// from `def` so this is a silhouette refit, not a new ragdoll layout and
/// not a uniform scale of every collider. Bodies with too few assigned
/// vertices are left unchanged.
pub fn refit_proxies_from_shaped_mesh(
    def: &mut PhysicsDefinition,
    skeleton: &Skeleton,
    mesh: &SkinnedMeshData,
    shape_weights: &[(String, f32)],
) -> ProxyRefitReport {
    let rest = SkeletonPose::rest(skeleton);
    let bind = apply_morph_bind_positions(mesh, shape_weights);
    let world = skin_mesh_positions(mesh, &bind, skeleton, &rest);
    let mut report = ProxyRefitReport::default();

    for body in &mut def.bodies {
        let (old_half, old_radius) = match body.collider.shape {
            ColliderShape::Capsule {
                half_height,
                radius,
            } => (half_height, radius),
            _ => continue,
        };
        let joints = body_joint_indices(body, skeleton, mesh);
        if joints.is_empty() {
            continue;
        }
        let rest_world = body.rest_world;
        let mid = body.collider.local.translation;
        let axis = body
            .collider
            .local
            .rotation
            .mul_vec3(Vec3::Y)
            .normalize_or(Vec3::Y);

        let mut radials = Vec::new();
        let mut axials = Vec::new();
        for i in 0..world.len() {
            let Some(j) = primary_joint(mesh.joints[i], mesh.weights[i]) else {
                continue;
            };
            if !joints.contains(&j) {
                continue;
            }
            let p_body = rest_world.inverse().transform_point(world[i]);
            let v = p_body - mid;
            let axial = v.dot(axis);
            let radial = (v - axis * axial).length();
            radials.push(radial);
            axials.push(axial);
        }
        let vertex_count = radials.len();
        if vertex_count < 6 {
            continue;
        }
        let Some(q_r) = quantile(radials, 0.90) else {
            continue;
        };
        // Sit slightly inside the surface so the proxy is a collision
        // stand-in, not a decorative shell pushed outside the mesh.
        let mut new_radius = (q_r * 0.92).max(0.02);
        // Do not explode or collapse a body from a bad vertex cluster.
        new_radius = new_radius.clamp(old_radius * 0.45, old_radius * 3.5);

        // Keep the authored half-height unless the shaped mesh clearly
        // lengthens or shortens this segment (Weight can do that).
        let mut new_half = old_half;
        if let Some(q_ax) = quantile(axials, 0.90) {
            let proposed = (q_ax.abs() - new_radius * 0.35).max(0.01);
            if (proposed - old_half).abs() > old_half * 0.12 {
                new_half = proposed.clamp(old_half * 0.6, old_half * 1.8);
            }
        }

                body.collider.shape = ColliderShape::Capsule {
            half_height: new_half,
            radius: new_radius,
        };
        report.bodies.push(ProxyRefitDelta {
            name: body.name.clone(),
            old_radius,
            new_radius,
            old_half_height: old_half,
            new_half_height: new_half,
            vertex_count,
        });
    }
    report
}


/// Clone of `mesh` with official body-shape morphs applied to bind positions.
/// Normals are left unchanged (offset direction stays the rest normal).
pub fn mesh_with_body_shape(mesh: &SkinnedMeshData, weights: &[(String, f32)]) -> SkinnedMeshData {
    let mut shaped = mesh.clone();
    shaped.positions = apply_morph_bind_positions(mesh, weights);
    shaped
}

/// Rebuild the accepted r3 left-thigh lattice (8×7×3 hex, 168 particles)
/// from a mesh after official body-shape weights are applied. The default
/// [`build_front_thigh_region`] path is unchanged: call that on an unshaped
/// mesh for p002-soft-r3. This is not clothing and not a second solver.
pub fn build_front_thigh_region_shaped(
    skeleton: &Skeleton,
    physics: &PhysicsDefinition,
    mesh: &SkinnedMeshData,
    shape_weights: &[(String, f32)],
) -> Option<SoftRegionDef> {
    let shaped = mesh_with_body_shape(mesh, shape_weights);
    build_front_thigh_region(skeleton, physics, &shaped)
}

/// Public re-export so callers can name the morph-target type without
/// reaching into `soft`.
pub type MorphPositionTarget = SkinnedMorphTarget;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Quat, Transform3};
    use crate::physics::{CollisionProxy, PhysicsGenConfig, generate_humanoid};
    use crate::skeleton::{Bone, BoneId, Skeleton};

    fn capsule_r(def: &PhysicsDefinition, name: &str) -> f32 {
        match def.body(name).unwrap().collider.shape {
            ColliderShape::Capsule { radius, .. } => radius,
            _ => panic!("expected capsule"),
        }
    }

    fn column_mesh(radius: f32, morph_scale_xy: f32) -> SkinnedMeshData {
        // A ring of verts around +Y, skinned 100% to bone 0 ("spine_03").
        let mut positions = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        let mut deltas = Vec::new();
        let rings = 8u32;
        let around = 16u32;
        for r in 0..rings {
            let y = 0.02 + r as f32 * 0.03;
            for c in 0..around {
                let ang = std::f32::consts::TAU * c as f32 / around as f32;
                let p = Vec3::new(radius * ang.cos(), y, radius * ang.sin());
                positions.push(p);
                joints.push([0, 0, 0, 0]);
                weights.push([1.0, 0.0, 0.0, 0.0]);
                // TorsoWidth-like: push out in XZ.
                deltas.push(p * Vec3::new(morph_scale_xy - 1.0, 0.0, morph_scale_xy - 1.0));
            }
        }
        let n = positions.len();
        SkinnedMeshData {
            mesh_name: "base".into(),
            positions,
            normals: vec![Vec3::X; n],
            joints,
            weights,
            inverse_binds: vec![Transform3::IDENTITY.to_mat4()],
            joint_names: vec!["spine_03".into()],
            morph_targets: vec![SkinnedMorphTarget {
                name: "TorsoWidth".into(),
                deltas,
            }],
        }
    }

    fn stub_skeleton_and_def() -> (Skeleton, PhysicsDefinition) {
        // A minimal two-bone chain so generate_humanoid can make a spine_03
        // body (it needs a humanoid map). Easier to hand-build one body.
        let skel = Skeleton {
            bones: vec![
                Bone {
                    id: BoneId(0),
                    name: "spine_03".into(),
                    parent: None,
                    rest_local: Transform3::from_translation_rotation(
                        Vec3::new(0.0, 1.2, 0.0),
                        Quat::IDENTITY,
                    ),
                },
                Bone {
                    id: BoneId(1),
                    name: "neck_01".into(),
                    parent: Some(BoneId(0)),
                    rest_local: Transform3::from_translation_rotation(
                        Vec3::new(0.0, 0.25, 0.0),
                        Quat::IDENTITY,
                    ),
                },
            ],
            ..Default::default()
        };
        let def = generate_humanoid(&skel, PhysicsGenConfig::default());
        (skel, def)
    }

    #[test]
    fn torso_width_morph_widens_spine_capsule() {
        let (skel, mut def) = stub_skeleton_and_def();
        assert!(
            def.body("spine_03").is_some(),
            "expected spine_03 body, got {:?}",
            def.bodies.iter().map(|b| b.name.as_str()).collect::<Vec<_>>()
        );
        let mesh = column_mesh(0.14, 1.55);
        let rest_report = refit_proxies_from_shaped_mesh(&mut def, &skel, &mesh, &[]);
        let r0 = capsule_r(&def, "spine_03");
        assert!(
            rest_report.by_name("spine_03").unwrap().vertex_count >= 16,
            "should assign the ring verts"
        );
        // Mesh-fit at rest should be near the authored ring radius, not the
        // hardcoded generate_humanoid radius left unchanged.
        assert!(
            (r0 - 0.14 * 0.92).abs() < 0.04,
            "default mesh-fit radius {r0} should track the 0.14 ring"
        );

        let mut shaped = def.clone();
        let report = refit_proxies_from_shaped_mesh(
            &mut shaped,
            &skel,
            &mesh,
            &[("TorsoWidth".into(), 1.0)],
        );
        let r1 = capsule_r(&shaped, "spine_03");
        let d = report.by_name("spine_03").unwrap();
        assert!(
            r1 > r0 * 1.25,
            "TorsoWidth=1 should widen the spine proxy ({r0} -> {r1})"
        );
        assert!(
            (d.new_radius - r1).abs() < 1e-6,
            "report radius must match the written collider"
        );
        // generate_humanoid default on the original `def` after the first
        // rest refit is already mesh-fit; the un-refit clone is the baseline
        // we compared against. Also confirm we did not invent a second body.
        assert_eq!(def.bodies.len(), shaped.bodies.len());
    }

    #[test]
    fn generate_humanoid_capsule_unchanged_if_refit_is_not_called() {
        let (skel, def) = stub_skeleton_and_def();
        let again = generate_humanoid(&skel, PhysicsGenConfig::default());
        let a = match def.body("spine_03").unwrap().collider.shape {
            ColliderShape::Capsule {
                half_height,
                radius,
            } => (half_height, radius),
            _ => panic!(),
        };
        let b = match again.body("spine_03").unwrap().collider.shape {
            ColliderShape::Capsule {
                half_height,
                radius,
            } => (half_height, radius),
            _ => panic!(),
        };
        assert_eq!(a, b);
    }

    #[test]
    fn unused_import_keeps_collision_proxy_type_in_scope() {
        // Silence unused warnings if CollisionProxy is only used in docs.
        let _ = std::mem::size_of::<CollisionProxy>();
    }
}
