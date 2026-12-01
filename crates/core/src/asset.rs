use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::animation::AnimationClip;
use crate::physics::PhysicsDefinition;
use crate::skeleton::Skeleton;
use crate::DATA_FORMAT_VERSION;

/// Capability grade from the technical route (§5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetCapability {
    /// A0 — static mesh only.
    Static,
    /// A1 — skeleton + skinning.
    Skinned,
    /// A2 — playable animation (embedded or authored).
    Animated,
    /// A3 — collision proxies, joints, interaction.
    Interactive,
    /// A4 — soft body / clothing (out of scope for Prototype 001).
    AdvancedPhysics,
}

impl AssetCapability {
    pub fn code(self) -> &'static str {
        match self {
            Self::Static => "A0",
            Self::Skinned => "A1",
            Self::Animated => "A2",
            Self::Interactive => "A3",
            Self::AdvancedPhysics => "A4",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterIdentity {
    pub name: String,
    pub source_path: PathBuf,
    pub license: String,
    pub format_version: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterAsset {
    pub identity: CharacterIdentity,
    pub capability: AssetCapability,
    pub skeleton: Skeleton,
    pub animations: Vec<AnimationClip>,
    pub physics: Option<PhysicsDefinition>,
    /// Mesh names from the source file (render data stays in the glTF; Bevy loads it).
    pub mesh_names: Vec<String>,
    /// Per-primitive mesh / material / node names, used to build a Bevy-free
    /// part-visibility list. Empty when the source has no meshes.
    #[serde(default)]
    pub mesh_primitives: Vec<crate::visibility::MeshPrimitiveRef>,
    /// Named morph targets and VRM expressions from the source file.
    /// Empty when the asset has no morphs. Vertex deltas stay in the glTF.
    #[serde(default)]
    pub morphs: crate::morph::MorphCatalog,
    /// Names of animation clips that were present in the source glTF / VRM.
    /// Empty for accepted samples that have no embedded animations (those
    /// still receive authored `rest` / `arm_wave` clips).
    #[serde(default)]
    pub embedded_animation_names: Vec<String>,
}



impl CharacterAsset {
    pub fn new(name: impl Into<String>, source_path: PathBuf, skeleton: Skeleton) -> Self {
        let capability = if skeleton.bones.is_empty() {
            AssetCapability::Static
        } else {
            AssetCapability::Skinned
        };
        Self {
            identity: CharacterIdentity {
                name: name.into(),
                source_path,
                license: String::new(),
                format_version: DATA_FORMAT_VERSION,
            },
            capability,
            skeleton,
            animations: vec![],
            physics: None,
            mesh_names: vec![],
            mesh_primitives: vec![],
            morphs: crate::morph::MorphCatalog::default(),
            embedded_animation_names: vec![],
        }
    }

    pub fn animation(&self, name: &str) -> Option<&AnimationClip> {
        self.animations.iter().find(|c| c.name == name)
    }

    pub fn refresh_capability(&mut self) {
        self.capability = if self.physics.is_some() {
            AssetCapability::Interactive
        } else if !self.animations.is_empty() {
            AssetCapability::Animated
        } else if !self.skeleton.bones.is_empty() {
            AssetCapability::Skinned
        } else {
            AssetCapability::Static
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::Skeleton;

    #[test]
    fn capability_starts_static_without_bones() {
        let a = CharacterAsset::new("x", PathBuf::from("x.glb"), Skeleton::default());
        assert_eq!(a.capability, AssetCapability::Static);
        assert_eq!(a.identity.format_version, DATA_FORMAT_VERSION);
    }
}
