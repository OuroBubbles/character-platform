//! Bevy-free rigid props for a first-cut studio scene.
//!
//! These describe placement, shape, and motion only. Rapier (or another
//! adapter) instantiates the rigid body; this module has no engine types.

use serde::{Deserialize, Serialize};

use crate::math::{Transform3, Vec3};

/// How the adapter should instantiate the prop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropMotion {
    Dynamic,
    Kinematic,
}

/// First-cut geometric primitives. Authored in code, not a marketplace pack.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum PropShape {
    Box { half_extents: Vec3 },
    Cylinder { half_height: f32, radius: f32 },
    Sphere { radius: f32 },
}

/// One named rigid prop in a scene.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RigidProp {
    pub name: String,
    pub shape: PropShape,
    pub pose: Transform3,
    pub mass: f32,
    pub motion: PropMotion,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub friction: f32,
}

impl RigidProp {
    /// A ~36 cm studio crate, heavy enough to stay put at rest but light
    /// enough for an arm shove to displace it visibly.
    pub fn studio_crate(name: &str, pose: Transform3) -> Self {
        Self {
            name: name.into(),
            shape: PropShape::Box {
                half_extents: Vec3::new(0.16, 0.18, 0.16),
            },
            pose,
            mass: 3.0,
            motion: PropMotion::Dynamic,
            linear_damping: 0.25,
            angular_damping: 0.45,
            friction: 0.55,
        }
    }

    /// Place a waist-to-hand-height crate on the ground just in front of the
    /// left hand, with a small air gap so a before-contact still does not
    /// already intersect. `hand` is the current (or rest) left-hand world
    /// translation; `ground_y` is the top of the ground plane.
    pub fn in_front_of_left_hand(name: &str, hand: Vec3, ground_y: f32) -> Self {
        let top = hand.y - 0.02;
        let half_y = ((top - ground_y) * 0.5).clamp(0.28, 0.62);
        let half_xz = 0.15;
        let gap = 0.18;
        let pose = Transform3::from_translation(Vec3::new(
            hand.x,
            ground_y + half_y,
            hand.z + half_xz + gap,
        ));
        let mut prop = Self::studio_crate(name, pose);
        prop.shape = PropShape::Box {
            half_extents: Vec3::new(half_xz, half_y, half_xz),
        };
        prop.mass = 5.0;
        prop
    }
}

/// A first-cut scene: one character plus zero or more rigid props.
/// Character placement stays at the origin; this is not multi-character coupling.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SceneProps {
    pub props: Vec<RigidProp>,
}

impl SceneProps {
    pub fn new(props: Vec<RigidProp>) -> Self {
        Self { props }
    }

    pub fn prop(&self, name: &str) -> Option<&RigidProp> {
        self.props.iter().find(|p| p.name == name)
    }
}

/// Live pose of one instantiated prop. Not part of the character PoseBuffer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PropState {
    pub name: String,
    pub translation: Vec3,
    pub rotation: crate::math::Quat,
    pub linvel: Vec3,
    pub angvel: Vec3,
}


/// World-space delta of the Stage 4 left-hand shove (metres). +Z is MPFB2 front.
pub const SHOVE_DELTA: Vec3 = Vec3::new(-0.04, 0.04, 0.38);
/// Duration of the injected shove, seconds of simulation time.
pub const SHOVE_DURATION: f32 = 1.0;

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Kinematic *target* for a grab spring, not a teleport. At `t = 0` this is
/// `start`; at `t = duration` it is `start + SHOVE_DELTA`.
pub fn shove_target(start: Vec3, t: f32, duration: f32) -> Vec3 {
    start + SHOVE_DELTA * smoothstep(t / duration.max(1e-4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_crate_is_a_dynamic_box() {
        let p = RigidProp::studio_crate("crate", Transform3::from_translation(Vec3::new(0.4, 0.2, 0.3)));
        assert_eq!(p.name, "crate");
        assert_eq!(p.motion, PropMotion::Dynamic);
        assert!(p.mass > 0.5 && p.mass < 10.0);
        match p.shape {
            PropShape::Box { half_extents } => {
                assert!(half_extents.x > 0.05 && half_extents.y > 0.05 && half_extents.z > 0.05);
            }
            _ => panic!("studio crate must be a box primitive"),
        }
        let scene = SceneProps::new(vec![p]);
        assert!(scene.prop("crate").is_some());
    }
}
