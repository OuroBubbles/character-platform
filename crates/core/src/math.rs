//! Transform type used by the core model. Built on `glam` only (not Bevy).

use serde::{Deserialize, Serialize};

pub type Vec3 = glam::Vec3;
pub type Quat = glam::Quat;
pub type Mat4 = glam::Mat4;

/// Translation + rotation + scale. Serde-friendly and engine-agnostic.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform3 {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform3 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform3 {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    pub fn from_translation_rotation(translation: Vec3, rotation: Quat) -> Self {
        Self {
            translation,
            rotation,
            scale: Vec3::ONE,
        }
    }

    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    pub fn from_mat4(m: Mat4) -> Self {
        let (scale, rotation, translation) = m.to_scale_rotation_translation();
        Self {
            translation,
            rotation,
            scale,
        }
    }

    pub fn inverse(self) -> Self {
        Self::from_mat4(self.to_mat4().inverse())
    }

    pub fn mul_transform(self, rhs: Self) -> Self {
        Self::from_mat4(self.to_mat4() * rhs.to_mat4())
    }

    pub fn transform_point(self, p: Vec3) -> Vec3 {
        self.to_mat4().transform_point3(p)
    }

    pub fn transform_vector(self, v: Vec3) -> Vec3 {
        self.to_mat4().transform_vector3(v)
    }
}
