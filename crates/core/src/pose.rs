use serde::{Deserialize, Serialize};

use crate::math::{Transform3, Vec3, Quat};
use crate::physics::PhysicsDefinition;
use crate::skeleton::Skeleton;

/// Local + world pose for every bone.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkeletonPose {
    pub locals: Vec<Transform3>,
    pub worlds: Vec<Transform3>,
}

impl SkeletonPose {
    pub fn from_locals(skeleton: &Skeleton, locals: Vec<Transform3>) -> Self {
        let worlds = skeleton.local_to_world(&locals);
        Self { locals, worlds }
    }

    pub fn rest(skeleton: &Skeleton) -> Self {
        Self::from_locals(skeleton, skeleton.rest_locals())
    }

    pub fn from_worlds(skeleton: &Skeleton, worlds: Vec<Transform3>) -> Self {
        let locals = skeleton.world_to_local(&worlds);
        Self { locals, worlds }
    }
}

/// A named snapshot of every rigid-body pose (used by recording and rendering).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodyState {
    pub name: String,
    pub translation: Vec3,
    pub rotation: Quat,
    pub linvel: Vec3,
    pub angvel: Vec3,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PoseBuffer {
    pub bodies: Vec<BodyState>,
}

impl PoseBuffer {
    pub fn find(&self, name: &str) -> Option<&BodyState> {
        self.bodies.iter().find(|b| b.name == name)
    }

    pub fn interpolate(&self, next: &Self, alpha: f32) -> Self {
        let a = alpha.clamp(0.0, 1.0);
        let mut bodies = Vec::with_capacity(self.bodies.len());
        for (b0, b1) in self.bodies.iter().zip(next.bodies.iter()) {
            bodies.push(BodyState {
                name: b0.name.clone(),
                translation: b0.translation.lerp(b1.translation, a),
                rotation: b0.rotation.slerp(b1.rotation, a),
                linvel: b0.linvel.lerp(b1.linvel, a),
                angvel: b0.angvel.lerp(b1.angvel, a),
            });
        }
        Self { bodies }
    }
}


/// Drive a skeleton pose from physics body poses. Physics bones take the body
/// world transform; non-physics bones (fingers, etc.) keep rest-local under their parent.
pub fn skeleton_pose_from_bodies(
    skeleton: &Skeleton,
    def: &PhysicsDefinition,
    bodies: &PoseBuffer,
) -> SkeletonPose {
    let mut worlds = skeleton.rest_world();
    for bdef in &def.bodies {
        if let Some(st) = bodies.find(&bdef.name) {
            if bdef.bone.index() < worlds.len() {
                worlds[bdef.bone.index()] = Transform3::from_translation_rotation(
                    st.translation,
                    st.rotation,
                );
            }
        }
    }
    let is_physics: Vec<bool> = {
        let mut flags = vec![false; skeleton.bones.len()];
        for bdef in &def.bodies {
            if bdef.bone.index() < flags.len() {
                flags[bdef.bone.index()] = true;
            }
        }
        flags
    };
    for _ in 0..skeleton.bones.len() {
        let mut changed = false;
        for bone in &skeleton.bones {
            if is_physics[bone.id.index()] {
                continue;
            }
            let next = match bone.parent {
                None => bone.rest_local,
                Some(p) => worlds[p.index()].mul_transform(bone.rest_local),
            };
            if worlds[bone.id.index()] != next {
                worlds[bone.id.index()] = next;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    SkeletonPose::from_worlds(skeleton, worlds)
}

impl SkeletonPose {
    /// Rebuild worlds from the stored locals. Use this after loading a pose.
    pub fn recompute(&self, skeleton: &Skeleton) -> Self {
        Self::from_locals(skeleton, self.locals.clone())
    }

    /// Rotate one bone in world space about its current origin. Child bones
    /// keep their locals and follow through FK. `bone_name` may be a source
    /// name or a humanoid role alias (`upperarm_l`, …).
    pub fn rotate_bone_world(
        &self,
        skeleton: &Skeleton,
        bone_name: &str,
        axis: Vec3,
        angle_rad: f32,
    ) -> Option<Self> {
        let bone = skeleton.find_by_name(bone_name)?;
        let i = bone.id.index();
        if i >= self.worlds.len() || i >= self.locals.len() {
            return None;
        }
        let axis = axis.normalize_or(Vec3::Z);
        let rot = Quat::from_axis_angle(axis, angle_rad);
        let old_world = self.worlds[i];
        let new_world = Transform3 {
            translation: old_world.translation,
            rotation: rot * old_world.rotation,
            scale: old_world.scale,
        };
        let parent_world = match bone.parent {
            None => Transform3::IDENTITY,
            Some(p) => self.worlds.get(p.index()).copied().unwrap_or(Transform3::IDENTITY),
        };
        let mut locals = self.locals.clone();
        locals[i] = parent_world.inverse().mul_transform(new_world);
        Some(Self::from_locals(skeleton, locals))
    }

    pub fn save_json(&self, path: impl AsRef<std::path::Path>) -> Result<(), crate::CoreError> {
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn load_json(path: impl AsRef<std::path::Path>) -> Result<Self, crate::CoreError> {
        let text = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&text)?)
    }
}

/// Largest world-space translation difference across matching bones.
pub fn max_world_translation_error(a: &SkeletonPose, b: &SkeletonPose) -> f32 {
    let n = a.worlds.len().min(b.worlds.len());
    let mut m = 0.0f32;
    for i in 0..n {
        m = m.max((a.worlds[i].translation - b.worlds[i].translation).length());
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{Bone, BoneId, Skeleton};

    fn chain() -> Skeleton {
        // Root at origin, mid at +Y 0.2, tip at +Y 0.5. All locals identity
        // except translations along +Y.
        let bones = vec![
            Bone {
                id: BoneId(0),
                name: "root".into(),
                parent: None,
                rest_local: Transform3::from_translation(Vec3::ZERO),
            },
            Bone {
                id: BoneId(1),
                name: "mid".into(),
                parent: Some(BoneId(0)),
                rest_local: Transform3::from_translation(Vec3::new(0.0, 0.2, 0.0)),
            },
            Bone {
                id: BoneId(2),
                name: "tip".into(),
                parent: Some(BoneId(1)),
                rest_local: Transform3::from_translation(Vec3::new(0.0, 0.3, 0.0)),
            },
        ];
        Skeleton {
            bones,
            inverse_bind: vec![],
            aliases: Default::default(),
        }
    }

    #[test]
    fn rotate_bone_local_follows_fk_and_roundtrips_json() {
        let skel = chain();
        let rest = SkeletonPose::rest(&skel);
        assert!((rest.worlds[2].translation - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-5);

        // +90° about Z: +Y swings to -X? Rz(+90) : (x,y) -> (-y, x). +Y -> +X? 
        // Standard right-hand: Rz(+90°) takes +X to +Y, +Y to -X.
        let posed = rest
            .rotate_bone_world(&skel, "mid", Vec3::Z, 90_f32.to_radians())
            .expect("mid");
        let tip = posed.worlds[2].translation;
        // mid stays at (0, 0.2, 0); tip offset (0, 0.3, 0) becomes (-0.3, 0, 0).
        assert!(
            (tip - Vec3::new(-0.3, 0.2, 0.0)).length() < 1e-4,
            "tip after mid +90 Z should be (-0.3, 0.2, 0), got {tip:?}"
        );
        // Only mid's local changed; tip local stays rest.
        assert!((posed.locals[2].translation - rest.locals[2].translation).length() < 1e-6);

        let dir = std::env::temp_dir().join("character-platform-pose-roundtrip.json");
        posed.save_json(&dir).expect("save");
        let loaded = SkeletonPose::load_json(&dir).expect("load").recompute(&skel);
        assert!(
            max_world_translation_error(&posed, &loaded) < 1e-6,
            "reload must match adjusted pose"
        );
        let _ = std::fs::remove_file(&dir);
    }
}
