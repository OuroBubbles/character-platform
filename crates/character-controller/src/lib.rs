//! In-house PD / active-ragdoll controller.
//!
//! Produces wrenches (forces and torques) from pose error. It does not talk to
//! Rapier or Bevy; the rapier adapter applies the wrenches to rigid bodies.

use std::collections::HashMap;

use character_core::animation::AnimationClip;
use character_core::math::{Quat, Vec3};
use character_core::physics::{JointKind, PdGains, PhysicsDefinition};
use character_core::pose::{PoseBuffer, SkeletonPose};
use character_core::skeleton::Skeleton;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JointTorque {
    pub parent_body: String,
    pub child_body: String,
    /// World-space torque applied to the child; the opposite is applied to the parent.
    pub torque_world: Vec3,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodyWrench {
    pub body: String,
    pub force_world: Vec3,
    pub torque_world: Vec3,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ControlOutput {
    pub joint_torques: Vec<JointTorque>,
    pub body_wrenches: Vec<BodyWrench>,
}

#[derive(Clone, Debug)]
pub struct PoseTarget {
    pub body: String,
    pub rotation: Quat,
    /// Optional world-space position target (used for the stance / root body).
    pub translation: Option<Vec3>,
    /// World-space angular velocity of the animation target (feedforward).
    pub angvel: Option<Vec3>,
    /// World-space angular acceleration of the animation target (feedforward).
    pub angacc: Option<Vec3>,
}

#[derive(Clone, Debug, Default)]
pub struct ControlTargets {
    pub bodies: Vec<PoseTarget>,
}

impl ControlTargets {
    pub fn find(&self, name: &str) -> Option<&PoseTarget> {
        self.bodies.iter().find(|t| t.body == name)
    }

    /// Build targets from a set of body world rotations (and optional translations).
    pub fn from_body_rotations(items: impl IntoIterator<Item = (String, Quat)>) -> Self {
        Self {
            bodies: items
                .into_iter()
                .map(|(body, rotation)| PoseTarget {
                    body,
                    rotation,
                    translation: None,
                    angvel: None,
                    angacc: None,
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ActiveRagdollController {
    pub motors_enabled: bool,
    pub stance_enabled: bool,
}

impl Default for ActiveRagdollController {
    fn default() -> Self {
        Self {
            motors_enabled: true,
            stance_enabled: true,
        }
    }
}

impl ActiveRagdollController {
    /// `inertias` is the mean principal inertia of each body, used to scale PD
    /// gains so small bones stay stable at 120 Hz.
    pub fn step(
        &self,
        def: &PhysicsDefinition,
        state: &PoseBuffer,
        targets: &ControlTargets,
        inertias: &HashMap<String, f32>,
    ) -> ControlOutput {
        let mut out = ControlOutput::default();
        if self.motors_enabled {
            for joint in &def.joints {
                let Some(parent) = state.find(&joint.parent_body) else {
                    continue;
                };
                let Some(child) = state.find(&joint.child_body) else {
                    continue;
                };
                let Some(parent_def) = def.body(&joint.parent_body) else {
                    continue;
                };
                let Some(child_def) = def.body(&joint.child_body) else {
                    continue;
                };
                // Joint-space target: keep the (animated or rest) *relative* rotation.
                // Driving each body to a fixed world rotation fights the joints
                // as soon as the parent moves.
                let rest_rel =
                    parent_def.rest_world.rotation.inverse() * child_def.rest_world.rotation;
                let target_rel = match (
                    targets.find(&joint.parent_body),
                    targets.find(&joint.child_body),
                ) {
                    (Some(pt), Some(ct)) => pt.rotation.inverse() * ct.rotation,
                    _ => rest_rel,
                };
                let target_world = parent.rotation * target_rel;
                let rel_angvel = child.angvel - parent.angvel;
                let des_rel_angvel = {
                    let pc = targets.find(&joint.parent_body).and_then(|t| t.angvel);
                    let cc = targets.find(&joint.child_body).and_then(|t| t.angvel);
                    cc.unwrap_or(Vec3::ZERO) - pc.unwrap_or(Vec3::ZERO)
                };
                let des_rel_angacc = {
                    let pc = targets.find(&joint.parent_body).and_then(|t| t.angacc);
                    let cc = targets.find(&joint.child_body).and_then(|t| t.angacc);
                    cc.unwrap_or(Vec3::ZERO) - pc.unwrap_or(Vec3::ZERO)
                };
                let inertia = inertias
                    .get(&joint.child_body)
                    .copied()
                    .unwrap_or(0.02)
                    .max(1e-4);
                let mut omega = omega_for(&joint.child_body);
                let scale = if def.support_omega_scale > 0.0 {
                    def.support_omega_scale
                } else {
                    1.0
                };
                if scale != 1.0
                    && matches!(
                        joint.child_body.as_str(),
                        "thigh_l" | "thigh_r" | "calf_l" | "calf_r" | "foot_l" | "foot_r"
                    )
                {
                    omega *= scale;
                }
                let torso = if def.torso_omega_scale > 0.0 {
                    def.torso_omega_scale
                } else {
                    1.0
                };
                if torso != 1.0
                    && matches!(
                        joint.child_body.as_str(),
                        "spine_01" | "spine_02" | "spine_03" | "neck_01" | "head"
                    )
                {
                    omega *= torso;
                }
                let zeta = 1.2;
                let gains = PdGains {
                    stiffness: omega * omega * inertia,
                    damping: 2.0 * zeta * omega * inertia,
                    max_force: (omega * omega * inertia) * 1.2,
                };
                let _ = &joint.motor;
                // Velocity feedforward: damping acts on (ω - ω_des), not just −ω,
                // so a moving clip is tracked without a large position lag.
                // Acceleration feedforward I α_des is applied after the feedback
                // clamp so a moving target is not starved by max_force.
                // Revolute joints only accept torque about the hinge; projecting
                // the error (and feedforward) onto that axis stops unreachable
                // off-axis error from saturating max_force and starving the bend.
                let torque = match &joint.kind {
                    JointKind::Revolute { axis_parent, .. } => {
                        let axis = (parent.rotation * *axis_parent).normalize_or(Vec3::X);
                        pd_hinge(
                            child.rotation,
                            target_world,
                            rel_angvel,
                            des_rel_angvel,
                            des_rel_angacc,
                            axis,
                            inertia,
                            child_def.angular_damping,
                            &gains,
                        )
                    }
                    _ => {
                        let feedback = pd_orientation(
                            child.rotation,
                            target_world,
                            rel_angvel - des_rel_angvel,
                            &gains,
                        );
                        // Compensate the body's linear angular damping so a
                        // moving clip is not constantly fighting −c ω.
                        feedback
                            + des_rel_angacc * inertia
                            + des_rel_angvel * (inertia * child_def.angular_damping)
                    }
                };
                if torque.length_squared() > 0.0 {
                    out.joint_torques.push(JointTorque {
                        parent_body: joint.parent_body.clone(),
                        child_body: joint.child_body.clone(),
                        torque_world: torque,
                    });
                }
            }

            // Gravity compensation so pose PD does not have to fight mg as a static load.
            for body_def in &def.bodies {
                out.body_wrenches.push(BodyWrench {
                    body: body_def.name.clone(),
                    force_world: -def.gravity * body_def.mass,
                    torque_world: Vec3::ZERO,
                });
            }
        }

        if self.stance_enabled {
            if let Some(stance) = &def.stance {
                if let Some(body) = state.find(&stance.body) {
                    let target_rot = targets
                        .find(&stance.body)
                        .map(|t| t.rotation)
                        .unwrap_or(stance.target.rotation);
                    let target_pos = targets
                        .find(&stance.body)
                        .and_then(|t| t.translation)
                        .unwrap_or(stance.target.translation);
                    let force = pd_position(
                        body.translation,
                        target_pos,
                        body.linvel,
                        &stance.linear,
                    );
                    let torque = pd_orientation(
                        body.rotation,
                        target_rot,
                        body.angvel,
                        &stance.angular,
                    );
                    out.body_wrenches.push(BodyWrench {
                        body: stance.body.clone(),
                        force_world: force,
                        torque_world: torque,
                    });
                }
            }
        }
        out
    }
}

fn omega_for(body: &str) -> f32 {
    match body {
        // Torso bandwidth is limited by the 120 Hz explicit step. The rapier
        // adapter adds principal inertia to these bodies so this omega maps
        // to a stiffness that can hold the rest pose without going unstable.
        "spine_01" | "spine_02" | "spine_03" | "neck_01" | "head" => 16.0,
        "hand_l" | "hand_r" => 12.0,
        "clavicle_l" | "clavicle_r" => 12.0,
        "lowerarm_l" | "lowerarm_r" => 16.0,
        "foot_l" | "foot_r" => 9.0,
        "upperarm_l" | "upperarm_r" => 16.0,
        _ => 12.0,
    }
}

/// PD on orientation. Torque drives `current` toward `target`.

pub fn pd_orientation(current: Quat, target: Quat, rel_angvel: Vec3, gains: &PdGains) -> Vec3 {
    let current = current.normalize();
    let target = target.normalize();
    // Shortest-path error quaternion in world space: q_err = target * current^{-1}.
    let mut err = (target * current.inverse()).normalize();
    if err.w < 0.0 {
        err = -err;
    }
    let (axis, angle) = quat_axis_angle(err);
    let mut torque = axis * (gains.stiffness * angle) - rel_angvel * gains.damping;
    let mag = torque.length();
    if mag > gains.max_force && mag > 1e-8 {
        torque *= gains.max_force / mag;
    }
    torque
}

/// Hinge PD + feedforward: error, velocity, and acceleration are projected
/// onto `axis` (world). Torque is only about that axis.
pub fn pd_hinge(
    current: Quat,
    target: Quat,
    rel_angvel: Vec3,
    des_rel_angvel: Vec3,
    des_rel_angacc: Vec3,
    axis: Vec3,
    inertia: f32,
    angular_damping: f32,
    gains: &PdGains,
) -> Vec3 {
    let axis = axis.normalize_or(Vec3::X);
    let current = current.normalize();
    let target = target.normalize();
    let mut err = (target * current.inverse()).normalize();
    if err.w < 0.0 {
        err = -err;
    }
    let (err_axis, err_angle) = quat_axis_angle(err);
    let signed = err_angle * err_axis.dot(axis);
    let vel_err = (rel_angvel - des_rel_angvel).dot(axis);
    let mut tau = gains.stiffness * signed - gains.damping * vel_err;
    if tau.abs() > gains.max_force {
        tau = tau.signum() * gains.max_force;
    }
    // I α_des plus compensation for the rigid-body angular damping term.
    tau += inertia * des_rel_angacc.dot(axis);
    tau += inertia * angular_damping * des_rel_angvel.dot(axis);
    axis * tau
}

pub fn pd_position(current: Vec3, target: Vec3, vel: Vec3, gains: &PdGains) -> Vec3 {
    let mut force = (target - current) * gains.stiffness - vel * gains.damping;
    let mag = force.length();
    if mag > gains.max_force && mag > 1e-8 {
        force *= gains.max_force / mag;
    }
    force
}

fn quat_axis_angle(q: Quat) -> (Vec3, f32) {
    let q = q.normalize();
    let w = q.w.clamp(-1.0, 1.0);
    let angle = 2.0 * w.acos();
    let s = (1.0 - w * w).sqrt();
    if s < 1e-6 {
        (Vec3::X, 0.0)
    } else {
        (Vec3::new(q.x, q.y, q.z) / s, angle)
    }
}

/// Build control targets from a physics definition's rest pose (hold the bind pose).
pub fn rest_targets(def: &PhysicsDefinition) -> ControlTargets {
    ControlTargets {
        bodies: def
            .bodies
            .iter()
            .map(|b| PoseTarget {
                body: b.name.clone(),
                rotation: b.rest_world.rotation,
                translation: Some(b.rest_world.translation),
                angvel: None,
                angacc: None,
            })
            .collect(),
    }
}

/// Overlay world-space rotations from a skeleton pose onto matching physics bodies.
pub fn targets_from_skeleton_world(
    def: &PhysicsDefinition,
    body_world_rotations: &[(String, Quat)],
    body_world_translations: &[(String, Vec3)],
) -> ControlTargets {
    let mut t = rest_targets(def);
    for (name, rot) in body_world_rotations {
        if let Some(slot) = t.bodies.iter_mut().find(|b| b.body == *name) {
            slot.rotation = *rot;
        }
    }
    for (name, pos) in body_world_translations {
        if let Some(slot) = t.bodies.iter_mut().find(|b| b.body == *name) {
            slot.translation = Some(*pos);
        }
    }
    t
}


/// Map a sampled skeleton pose onto physics-body control targets.
///
/// This is the Animation Target → Controller step of the L2 data flow:
/// motors track the clip through joint-space PD. Body poses are not written
/// kinematically. Skinning later uses the physics pose; there is no
/// animation-vs-physics blend in this helper.
pub fn targets_from_skeleton_pose(
    def: &PhysicsDefinition,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
) -> ControlTargets {
    let mut rots = Vec::new();
    let mut trans = Vec::new();
    for b in &def.bodies {
        let i = b.bone.index();
        if i < pose.worlds.len() && i < skeleton.bones.len() {
            rots.push((b.name.clone(), pose.worlds[i].rotation));
            trans.push((b.name.clone(), pose.worlds[i].translation));
        }
    }
    targets_from_skeleton_world(def, &rots, &trans)
}

/// Look-ahead used when sampling a clip as a PD target, in seconds.
///
/// Velocity feedforward alone still left a visible half-raise at the t=0.9
/// wave peak: the scalar `2 ζ / ω` lag is 0.15 s, but the coupled arm
/// (spherical shoulder and elbow, Rapier damping, gravity) takes longer to
/// close a step to the peak. 0.40 s, clamped at a hand-height extremum so
/// the look-ahead does not command the descent, brings same-phase hand lag
/// within a few centimetres without raising omega into the 20-range that
/// oscillated. This does not teleport rigid bodies.
pub const CLIP_TARGET_LEAD: f32 = 0.40;

/// Advance `time` by `lead`, but stop at a local extremum of the mapped
/// left-hand (`hand_l` role, via [`character_core::Skeleton::find_by_name`])
/// height so a look-ahead does not run past a wave peak (or trough) and
/// command the next segment. Mid-segment slope-change keys are not stops;
/// only a local max/min of hand height is. When `time` is already at that
/// extremum, the preview stays there and ω_des is zero.
pub fn clip_preview_time(
    skeleton: &Skeleton,
    clip: &AnimationClip,
    time: f32,
    lead: f32,
    sample_dt: f32,
) -> f32 {
    let dt = sample_dt.max(1e-4);
    let lead = lead.max(0.0);
    let Some(hand) = skeleton.find_by_name("hand_l") else {
        return time + lead;
    };
    let idx = hand.id.index();
    let y_at = |s: f32| {
        let pose = clip.sample(skeleton, s);
        pose.worlds.get(idx).map(|xf| xf.translation.y).unwrap_or(0.0)
    };
    let y0 = y_at(time);
    let y_prev = y_at(time - dt);
    let y_next = y_at(time + dt);
    let at_max = y0 >= y_prev && y0 >= y_next;
    let at_min = y0 <= y_prev && y0 <= y_next;
    if at_max || at_min {
        return time;
    }
    let rising = y_next >= y0;
    let steps = ((lead / dt).ceil() as i32).max(0);
    let mut best_t = time;
    let mut best_y = y0;
    for i in 1..=steps {
        let s = time + i as f32 * dt;
        if s - time > lead + 0.5 * dt {
            break;
        }
        let ys = y_at(s);
        if rising && ys >= best_y {
            best_y = ys;
            best_t = s;
        } else if !rising && ys <= best_y {
            best_y = ys;
            best_t = s;
        }
    }
    best_t
}

/// Sample a clip as the animation target for joint-space PD.
///
/// The pose is sampled at a peak-clamped look-ahead ([`CLIP_TARGET_LEAD`]) so
/// the PD is not a whole rise-segment late at a C0 peak. World-space angular
/// velocity / acceleration are the derivative of *that* target: if the
/// look-ahead is clamped at an extremum, ω_des and α_des are zero (hold the
/// peak) instead of commanding the next segment. `sample_dt` should be the
/// physics step. This does not write body poses.
pub fn targets_from_clip(
    def: &PhysicsDefinition,
    skeleton: &Skeleton,
    clip: &AnimationClip,
    time: f32,
    sample_dt: f32,
) -> ControlTargets {
    let dt = sample_dt.max(1e-4);
    let t_pose = clip_preview_time(skeleton, clip, time, CLIP_TARGET_LEAD, dt);
    let pose = clip.sample(skeleton, t_pose);
    let mut targets = targets_from_skeleton_pose(def, skeleton, &pose);
    let clamped = t_pose + 0.5 * dt < time + CLIP_TARGET_LEAD;
    if clamped {
        for slot in &mut targets.bodies {
            slot.angvel = Some(Vec3::ZERO);
            slot.angacc = Some(Vec3::ZERO);
        }
        return targets;
    }
    let pose_n = clip.sample(skeleton, t_pose + dt);
    let pose_n2 = clip.sample(skeleton, t_pose + 2.0 * dt);
    for slot in &mut targets.bodies {
        let Some(bdef) = def.body(&slot.body) else {
            continue;
        };
        let i = bdef.bone.index();
        if i >= pose.worlds.len() || i >= pose_n.worlds.len() || i >= pose_n2.worlds.len() {
            continue;
        }
        let w0 = quat_finite_omega(pose.worlds[i].rotation, pose_n.worlds[i].rotation, dt);
        let w1 = quat_finite_omega(pose_n.worlds[i].rotation, pose_n2.worlds[i].rotation, dt);
        slot.angvel = Some(w0);
        slot.angacc = Some((w1 - w0) / dt);
    }
    targets
}

fn quat_finite_omega(q0: Quat, q1: Quat, dt: f32) -> Vec3 {
    if dt.abs() < 1e-8 {
        return Vec3::ZERO;
    }
    let mut err = (q1.normalize() * q0.normalize().inverse()).normalize();
    if err.w < 0.0 {
        err = -err;
    }
    let (axis, angle) = quat_axis_angle(err);
    axis * (angle / dt)
}

pub fn targets_from_pose_buffer(def: &PhysicsDefinition, pose: &PoseBuffer) -> ControlTargets {
    let mut t = rest_targets(def);
    for body in &pose.bodies {
        if let Some(slot) = t.bodies.iter_mut().find(|b| b.body == body.name) {
            slot.rotation = body.rotation;
            slot.translation = Some(body.translation);
        }
    }
    let _ = def;
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn torque_points_toward_target() {
        let current = Quat::IDENTITY;
        let target = Quat::from_axis_angle(Vec3::Y, 0.4);
        let gains = PdGains {
            stiffness: 10.0,
            damping: 0.0,
            max_force: 100.0,
        };
        let t = pd_orientation(current, target, Vec3::ZERO, &gains);
        // Positive rotation about +Y should produce a +Y torque.
        assert!(t.y > 0.0, "torque was {t}");
        assert!(t.x.abs() < 1e-5 && t.z.abs() < 1e-5, "torque was {t}");
    }

    #[test]
    fn hinge_pd_is_only_about_the_axis() {
        let current = Quat::IDENTITY;
        let target = Quat::from_axis_angle(Vec3::Y, 0.4) * Quat::from_axis_angle(Vec3::X, 0.3);
        let gains = PdGains {
            stiffness: 10.0,
            damping: 0.0,
            max_force: 100.0,
        };
        let t = pd_hinge(
            current,
            target,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::Y,
            0.05,
            0.0,
            &gains,
        );
        assert!(t.y > 0.0, "expected +Y hinge torque, got {t}");
        assert!(t.x.abs() < 1e-5 && t.z.abs() < 1e-5, "off-axis torque {t}");
    }

    #[test]
    fn velocity_feedforward_adds_damping_times_desired() {
        let current = Quat::IDENTITY;
        let target = Quat::IDENTITY;
        let gains = PdGains {
            stiffness: 10.0,
            damping: 4.0,
            max_force: 100.0,
        };
        // No pose error, body still, desired rel vel +Y: torque should be +d ω_des.
        let torque = pd_orientation(current, target, Vec3::ZERO - Vec3::Y * 1.5, &gains);
        assert!(
            (torque - Vec3::Y * 6.0).length() < 1e-4,
            "expected d * ω_des = 6 Y, got {torque}"
        );
    }

    #[test]
    fn position_pd_pulls_toward_target() {
        let f = pd_position(
            Vec3::ZERO,
            Vec3::X,
            Vec3::ZERO,
            &PdGains {
                stiffness: 5.0,
                damping: 0.0,
                max_force: 100.0,
            },
        );
        assert!((f - Vec3::X * 5.0).length() < 1e-5);
    }
}
