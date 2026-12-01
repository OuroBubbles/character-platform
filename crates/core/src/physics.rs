//! Engine-agnostic rigid-body / joint / collision-proxy definition.
//!
//! Collision proxies are independent of the render mesh.

use serde::{Deserialize, Serialize};

use crate::math::{Quat, Transform3, Vec3};
use crate::humanoid::{role_for_bone_name, HumanoidMap, HUMANOID_CHAIN, HUMANOID_ROLES};
use crate::skeleton::{BoneId, Skeleton};

pub const DEFAULT_PHYSICS_HZ: u32 = 120;
pub const COMPARE_PHYSICS_HZ: u32 = 240;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdGains {
    pub stiffness: f32,
    pub damping: f32,
    pub max_force: f32,
}

impl Default for PdGains {
    fn default() -> Self {
        Self {
            stiffness: 120.0,
            damping: 12.0,
            max_force: 80.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ColliderShape {
    Capsule { half_height: f32, radius: f32 },
    Box { half_extents: Vec3 },
    Sphere { radius: f32 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollisionProxy {
    pub name: String,
    pub shape: ColliderShape,
    /// Shape pose in the rigid body's frame.
    pub local: Transform3,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RigidBodyDef {
    pub name: String,
    pub bone: BoneId,
    /// Extra bones welded visually to this body (fingers on a hand, ball of foot).
    pub welded_bones: Vec<BoneId>,
    pub mass: f32,
    pub collider: CollisionProxy,
    /// Initial body pose (typically the bone rest world transform).
    pub rest_world: Transform3,
    pub linear_damping: f32,
    pub angular_damping: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum JointKind {
    Fixed,
    Spherical,
    Revolute { axis_parent: Vec3, axis_child: Vec3 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointLimits {
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointDef {
    pub name: String,
    pub parent_body: String,
    pub child_body: String,
    pub kind: JointKind,
    /// Joint frame in the parent body.
    pub parent_anchor: Transform3,
    /// Joint frame in the child body.
    pub child_anchor: Transform3,
    pub limits: Option<JointLimits>,
    pub motor: PdGains,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StanceHold {
    /// Body kept near a rest pose so the character can stand under gravity.
    pub body: String,
    pub target: Transform3,
    pub linear: PdGains,
    pub angular: PdGains,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhysicsDefinition {
    pub format_version: u32,
    pub timestep_hz: u32,
    pub gravity: Vec3,
    pub bodies: Vec<RigidBodyDef>,
    pub joints: Vec<JointDef>,
    pub stance: Option<StanceHold>,
    /// Y height of the static ground plane (top surface).
    pub ground_y: f32,
    /// Scales joint-space PD bandwidth of the support legs (thigh/calf/foot).
    /// 1.0 is Prototype 001; a soft-tissue press may raise this on a clone
    /// so the character stays standing under the probe load.
    #[serde(default = "default_support_omega_scale")]
    pub support_omega_scale: f32,
    /// Scales joint-space PD bandwidth of the spine / neck / head.
    /// 1.0 is Prototype 001; a chest soft-tissue press may raise this on a
    /// clone so a press does not fold the torso over after release.
    #[serde(default = "default_support_omega_scale")]
    pub torso_omega_scale: f32,
}

fn default_support_omega_scale() -> f32 {
    1.0
}

impl PhysicsDefinition {
    pub fn body(&self, name: &str) -> Option<&RigidBodyDef> {
        self.bodies.iter().find(|b| b.name == name)
    }

    /// Stronger stance and support-leg PD for a soft-tissue press session.
    /// Call on a clone so Prototype 001 hold/wave/grab stay unchanged.
    /// This is not a kinematic lock: motors-off still disables motors and stance.
    pub fn prepare_for_soft_press(&mut self) {
        self.support_omega_scale = 1.7;
        if let Some(s) = self.stance.as_mut() {
            s.linear.stiffness *= 3.0;
            s.linear.damping *= 1.8;
            s.linear.max_force *= 6.0;
            s.angular.stiffness *= 3.0;
            s.angular.damping *= 2.0;
            s.angular.max_force *= 4.0;
        }
    }

    /// Stance / support-leg boost plus a modest torso PD boost, for a chest
    /// press that would otherwise fold the upper body after the probe leaves.
    /// Call on a clone. Not a kinematic lock; gravity stays on; motors-off
    /// still drops the body.
    pub fn prepare_for_bust_press(&mut self) {
        self.prepare_for_soft_press();
        self.torso_omega_scale = 1.35;
    }
}

#[derive(Clone, Debug)]
pub struct PhysicsGenConfig {
    pub timestep_hz: u32,
    pub gravity: Vec3,
}

impl Default for PhysicsGenConfig {
    fn default() -> Self {
        Self {
            timestep_hz: DEFAULT_PHYSICS_HZ,
            gravity: Vec3::new(0.0, -9.81, 0.0),
        }
    }
}


// Elbows are spherical so joint-space PD can track authored arm clips whose
// forearm locals are not a pure hinge (arm_wave has a large off-axis component).
// Knees stay revolute.
const REVOLUTE_JOINTS: &[(&str, &str)] = &[
    ("thigh_l", "calf_l"),
    ("thigh_r", "calf_r"),
];

fn mass_for(name: &str) -> f32 {
    match name {
        "pelvis" => 10.0,
        "spine_01" => 5.0,
        "spine_02" => 6.0,
        "spine_03" => 8.0,
        "neck_01" => 1.5,
        "head" => 4.5,
        "clavicle_l" | "clavicle_r" => 1.0,
        "upperarm_l" | "upperarm_r" => 2.2,
        "lowerarm_l" | "lowerarm_r" => 1.4,
        "hand_l" | "hand_r" => 0.5,
        "thigh_l" | "thigh_r" => 7.0,
        "calf_l" | "calf_r" => 3.0,
        "foot_l" | "foot_r" => 0.9,
        _ => 2.0,
    }
}

fn radius_for(name: &str, length: f32) -> f32 {
    let r: f32 = match name {
        "pelvis" => 0.12,
        "spine_01" | "spine_02" => 0.10,
        "spine_03" => 0.12,
        "neck_01" => 0.05,
        "head" => 0.10,
        "clavicle_l" | "clavicle_r" => 0.035,
        "upperarm_l" | "upperarm_r" => 0.05,
        "lowerarm_l" | "lowerarm_r" => 0.04,
        "hand_l" | "hand_r" => 0.035,
        "thigh_l" | "thigh_r" => 0.08,
        "calf_l" | "calf_r" => 0.055,
        "foot_l" | "foot_r" => 0.035,
        _ => 0.05,
    };
    // Keep a usable capsule even on short bones.
    r.min((length * 0.45).max(0.02))
}

fn gains_for(child: &str) -> PdGains {
    match child {
        "spine_01" | "spine_02" | "spine_03" | "neck_01" => PdGains {
            stiffness: 400.0,
            damping: 40.0,
            max_force: 250.0,
        },
        "head" => PdGains {
            stiffness: 150.0,
            damping: 16.0,
            max_force: 50.0,
        },
        "thigh_l" | "thigh_r" | "calf_l" | "calf_r" => PdGains {
            stiffness: 400.0,
            damping: 40.0,
            max_force: 300.0,
        },
        "foot_l" | "foot_r" => PdGains {
            stiffness: 150.0,
            damping: 16.0,
            max_force: 60.0,
        },
        "upperarm_l" | "upperarm_r" | "clavicle_l" | "clavicle_r" => PdGains {
            stiffness: 140.0,
            damping: 16.0,
            max_force: 60.0,
        },
        "lowerarm_l" | "lowerarm_r" | "hand_l" | "hand_r" => PdGains {
            stiffness: 70.0,
            damping: 8.0,
            max_force: 30.0,
        },
        _ => PdGains::default(),
    }
}

fn default_end_length(name: &str) -> f32 {
    match name {
        "head" => 0.16,
        "hand_l" | "hand_r" => 0.09,
        "foot_l" | "foot_r" => 0.13,
        _ => 0.08,
    }
}

fn weld_targets(skeleton: &Skeleton, body_bone: BoneId, body_bones: &std::collections::HashSet<BoneId>) -> Vec<BoneId> {
    // Weld descendants that are not themselves physics bodies (fingers, hair, skirt, …).
    let mut out = vec![];
    let mut stack: Vec<BoneId> = skeleton.children_of(body_bone).map(|b| b.id).collect();
    while let Some(id) = stack.pop() {
        if body_bones.contains(&id) {
            continue;
        }
        out.push(id);
        stack.extend(skeleton.children_of(id).map(|b| b.id));
    }
    out
}

fn capsule_for(name: &str, start: Vec3, end: Vec3) -> (CollisionProxy, f32) {
    let mut dir = end - start;
    let mut length = dir.length();
    if length < 1e-4 {
        length = default_end_length(name);
        dir = Vec3::Y * length;
    }
    let radius = radius_for(name, length);
    let half = ((length * 0.5) - radius * 0.25).max(0.01);
    let mid = start + dir.normalize() * (length * 0.5);
    let rotation = Quat::from_rotation_arc(Vec3::Y, dir.normalize());
    // Collider is expressed in the body frame by the caller; here we still
    // return a world-space mid/rotation and let the caller convert.
    (
        CollisionProxy {
            name: format!("{name}_proxy"),
            shape: ColliderShape::Capsule {
                half_height: half,
                radius,
            },
            local: Transform3::from_translation_rotation(mid, rotation),
        },
        radius,
    )
}

fn role_bone(skeleton: &Skeleton, map: &HumanoidMap, role: &str) -> Option<BoneId> {
    map.get(role).or_else(|| skeleton.find_by_name(role).map(|b| b.id))
}

/// Auto-generate a physics skeleton from a humanoid rig.
///
/// Body *names* are canonical roles (`pelvis`, `hand_l`, …). The source
/// skeleton may use other names; pass a [`HumanoidMap`] (or rely on
/// [`Skeleton::find_by_name`] aliases). Capsule axes follow
/// [`HUMANOID_CHAIN`] so a helper child (skirt, bust) is not used as the bone length.
pub fn generate_humanoid(skeleton: &Skeleton, cfg: PhysicsGenConfig) -> PhysicsDefinition {
    generate_humanoid_mapped(skeleton, &HumanoidMap::from_skeleton_names(skeleton), cfg)
}

pub fn generate_humanoid_mapped(
    skeleton: &Skeleton,
    map: &HumanoidMap,
    cfg: PhysicsGenConfig,
) -> PhysicsDefinition {
    let worlds = skeleton.rest_world();
    let mut bodies = Vec::new();
    let mut min_y = f32::MAX;

    let mut role_ids: Vec<(&str, BoneId)> = Vec::new();
    for name in HUMANOID_ROLES {
        if let Some(id) = role_bone(skeleton, map, name) {
            role_ids.push((*name, id));
        }
    }
    let body_bones: std::collections::HashSet<BoneId> = role_ids.iter().map(|(_, id)| *id).collect();

    for (name, bone_id) in &role_ids {
        let bone = skeleton.bone(*bone_id).unwrap();
        let rest = worlds[bone.id.index()];
        let start = rest.translation;
        // Prefer the anatomical child from the humanoid chain, not the first
        // glTF child (Vita hips have skirt helpers before the spine).
        let chain_child = HUMANOID_CHAIN
            .iter()
            .find(|(p, _)| *p == *name)
            .and_then(|(_, c)| role_bone(skeleton, map, c));
        // Keep the historical primary-child length when that child is a
        // humanoid (or a named continuation like MPFB2 ball_l). Only fall
        // back to the anatomical chain when the first child is a helper
        // (Vita skirt/bust), so MPFB2 capsules stay bit-identical.
        let primary = skeleton.primary_child(bone.id);
        let primary_is_helper = primary
            .map(|c| {
                !body_bones.contains(&c.id)
                    && role_for_bone_name(&c.name).is_none()
                    && !name.ends_with("_l")
                    && !name.ends_with("_r")
                    && c.name != "head"
            })
            .unwrap_or(false);
        let end = if primary_is_helper {
            if let Some(cid) = chain_child {
                worlds[cid.index()].translation
            } else if *name == "head" || *name == "hand_l" || *name == "hand_r" {
                start + skeleton.rest_direction(bone.id) * default_end_length(name)
            } else if let Some(child) = primary {
                worlds[child.id.index()].translation
            } else {
                start + skeleton.rest_direction(bone.id) * default_end_length(name)
            }
        } else if let Some(child) = primary {
            if body_bones.contains(&child.id)
                || name.ends_with("_l")
                || name.ends_with("_r")
                || child.name == "head"
            {
                worlds[child.id.index()].translation
            } else if *name == "head" || *name == "hand_l" || *name == "hand_r" {
                start + skeleton.rest_direction(bone.id) * default_end_length(name)
            } else {
                worlds[child.id.index()].translation
            }
        } else if let Some(cid) = chain_child {
            worlds[cid.index()].translation
        } else {
            start + skeleton.rest_direction(bone.id) * default_end_length(name)
        };

        // For the head, prefer a slightly longer capsule along neck→head.
        let end = if *name == "head" {
            start + (end - start).normalize_or(Vec3::Y) * default_end_length(name)
        } else {
            end
        };

        let (proxy_world, radius) = capsule_for(name, start, end);
        // Convert collider pose into the body frame (body frame = bone rest world).
        let local = rest.inverse().mul_transform(proxy_world.local);
        let proxy = CollisionProxy {
            name: proxy_world.name,
            shape: proxy_world.shape,
            local,
        };

        // Track lowest point of any proxy for the ground plane.
        // Approximate lowest world y as mid.y - half_height - radius, using world capsule.
        if let ColliderShape::Capsule { half_height, radius: r } = proxy.shape {
            let world_mid = rest.transform_point(proxy.local.translation);
            min_y = min_y.min(world_mid.y - half_height - r);
            let _ = radius;
        }

        bodies.push(RigidBodyDef {
            name: (*name).to_string(),
            bone: bone.id,
            welded_bones: weld_targets(skeleton, bone.id, &body_bones),
            mass: mass_for(name),
            collider: proxy,
            rest_world: rest,
            linear_damping: 0.5,
            angular_damping: 1.6,
        });
    }

    let mut joints = Vec::new();
    for body in &bodies {
        let bone = skeleton.bone(body.bone).unwrap();
        let Some(parent_id) = bone.parent else {
            continue;
        };
        // Walk up until we find a parent bone that is a physics body (by id,
        // not by source bone name — Vita bones are J_Bip_* while bodies are roles).
        let mut cursor = Some(parent_id);
        let mut parent_body_name: Option<String> = None;
        while let Some(id) = cursor {
            if let Some(parent) = bodies.iter().find(|b| b.bone == id) {
                parent_body_name = Some(parent.name.clone());
                break;
            }
            cursor = skeleton.bones[id.index()].parent;
        }
        let Some(parent_body_name) = parent_body_name else {
            continue;
        };
        let parent_def = bodies.iter().find(|b| b.name == parent_body_name).unwrap();
        let child_origin = body.rest_world.translation;
        let parent_anchor = Transform3::from_translation(
            parent_def.rest_world.inverse().transform_point(child_origin),
        );
        let child_anchor = Transform3::IDENTITY;

        let is_revolute = REVOLUTE_JOINTS
            .iter()
            .any(|(p, c)| *p == parent_body_name && *c == body.name);

        let kind = if is_revolute {
            let axis_world = revolute_axis_world(skeleton, &worlds, &parent_body_name, &body.name);
            let axis_parent = (parent_def.rest_world.rotation.inverse() * axis_world).normalize_or(Vec3::X);
            let axis_child = (body.rest_world.rotation.inverse() * axis_world).normalize_or(Vec3::X);
            JointKind::Revolute {
                axis_parent,
                axis_child,
            }
        } else {
            JointKind::Spherical
        };

        // Rest pose is defined as angle 0, so generous limits keep the rest pose valid.
        let limits = if is_revolute {
            Some(JointLimits {
                min: -0.15,
                max: 2.6,
            })
        } else {
            None
        };

        joints.push(JointDef {
            name: format!("{parent_body_name}__{}", body.name),
            parent_body: parent_body_name,
            child_body: body.name.clone(),
            kind,
            parent_anchor,
            child_anchor,
            limits,
            motor: gains_for(&body.name),
        });
    }

    let ground_y = if min_y.is_finite() {
        // Leave a gap so gravity-compensated feet do not rest on the plane.
        // Contact + compensation would launch the body. Collapse still falls onto it.
        min_y - 0.12
    } else {
        0.0
    };

    let stance = bodies.iter().find(|b| b.name == "pelvis").map(|pelvis| StanceHold {
        body: "pelvis".into(),
        target: pelvis.rest_world,
        linear: PdGains {
            stiffness: 800.0,
            damping: 160.0,
            max_force: 1500.0,
        },
        angular: PdGains {
            stiffness: 250.0,
            damping: 40.0,
            max_force: 200.0,
        },
    });

    PhysicsDefinition {
        format_version: crate::DATA_FORMAT_VERSION,
        timestep_hz: cfg.timestep_hz,
        gravity: cfg.gravity,
        bodies,
        joints,
        stance,
        ground_y,
        support_omega_scale: 1.0,
        torso_omega_scale: 1.0,
    }
}

fn revolute_axis_world(
    skeleton: &Skeleton,
    worlds: &[Transform3],
    parent: &str,
    child: &str,
) -> Vec3 {
    let p = skeleton.find_by_name(parent).unwrap();
    let c = skeleton.find_by_name(child).unwrap();
    let grandchild = skeleton.primary_child(c.id);
    let a = worlds[p.id.index()].translation;
    let b = worlds[c.id.index()].translation;
    let cc = grandchild
        .map(|g| worlds[g.id.index()].translation)
        .unwrap_or(b + (b - a));
    let axis = (b - a).cross(cc - b);
    axis.normalize_or(Vec3::X)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{Bone, BoneId};

    #[test]
    fn generate_skips_missing_bones() {
        let skel = Skeleton {
            bones: vec![Bone {
                id: BoneId(0),
                name: "only_root".into(),
                parent: None,
                rest_local: Transform3::IDENTITY,
            }],
            ..Default::default()
        };
        let def = generate_humanoid(&skel, PhysicsGenConfig::default());
        assert!(def.bodies.is_empty());
    }
}
