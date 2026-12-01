//! Multi-character stage placement. Bevy-free.
//!
//! This is placement and framing only: each character has a world translation
//! and a yaw applied on top of the asset's authored rest facing. It is not a
//! physics world, not a coupling solver, and not a CharacterSwitcher.

use serde::{Deserialize, Serialize};

use crate::math::{Quat, Transform3, Vec3};

pub const STAGE_SCHEMA_VERSION: u32 = 1;

/// Default side-by-side spacing (meters) from the origin to each root.
/// Wide enough that Vita and MPFB2 T-pose arms do not tangle.
pub const STAGE_HALF_SPACING_M: f32 = 1.05;

/// World placement of one character instance on the stage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StagePlacement {
    pub character_id: String,
    /// World translation of the instance root (meters, Y-up).
    pub translation: [f32; 3],
    /// Yaw in radians, applied after the asset's authored rest facing
    /// (Vita faces −Z, MPFB2 faces +Z). π turns MPFB2 to face the same
    /// camera as Vita.
    pub yaw: f32,
}

impl StagePlacement {
    pub fn translation_vec(&self) -> Vec3 {
        Vec3::from_array(self.translation)
    }

    /// Root transform used to place the instance in the shared world.
    pub fn root_transform(&self) -> Transform3 {
        Transform3::from_translation_rotation(
            self.translation_vec(),
            Quat::from_rotation_y(self.yaw),
        )
    }
}

/// A small Bevy-free stage: which characters are placed, and which one
/// an adjust / play command currently acts on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterStage {
    pub schema_version: u32,
    pub placements: Vec<StagePlacement>,
    #[serde(default)]
    pub selected: usize,
}

impl CharacterStage {
    /// Official default: Vita on the visual left, MPFB2 on the visual right.
    /// A front camera on −Z looking toward +Z has camera-right = −X, so Vita
    /// is placed at +X. MPFB2 is turned 180° so both face that camera.
    pub fn vita_mpfb2_side_by_side() -> Self {
        Self {
            schema_version: STAGE_SCHEMA_VERSION,
            placements: vec![
                StagePlacement {
                    character_id: "vita".into(),
                    translation: [STAGE_HALF_SPACING_M, 0.0, 0.0],
                    yaw: 0.0,
                },
                StagePlacement {
                    character_id: "mpfb2".into(),
                    translation: [-STAGE_HALF_SPACING_M, 0.0, 0.0],
                    yaw: std::f32::consts::PI,
                },
            ],
            selected: 0,
        }
    }

    pub fn current(&self) -> Option<&StagePlacement> {
        self.placements.get(self.selected)
    }

    pub fn current_id(&self) -> &str {
        self.current()
            .map(|p| p.character_id.as_str())
            .unwrap_or("")
    }

    pub fn select(&mut self, id: &str) -> bool {
        if let Some(i) = self
            .placements
            .iter()
            .position(|p| p.character_id.eq_ignore_ascii_case(id))
        {
            self.selected = i;
            true
        } else {
            false
        }
    }

    pub fn cycle(&mut self, dir: i32) -> Option<&StagePlacement> {
        let n = self.placements.len() as i32;
        if n == 0 {
            return None;
        }
        self.selected = (self.selected as i32 + dir).rem_euclid(n) as usize;
        self.current()
    }

    pub fn placement(&self, id: &str) -> Option<&StagePlacement> {
        self.placements
            .iter()
            .find(|p| p.character_id.eq_ignore_ascii_case(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_stage_places_two_characters_apart_and_turns_mpfb2() {
        let mut stage = CharacterStage::vita_mpfb2_side_by_side();
        assert_eq!(stage.schema_version, STAGE_SCHEMA_VERSION);
        assert_eq!(stage.placements.len(), 2);
        let vita = stage.placement("vita").expect("vita").clone();
        let mpfb2 = stage.placement("mpfb2").expect("mpfb2").clone();
        assert_ne!(vita.translation, mpfb2.translation);
        let gap = (vita.translation_vec() - mpfb2.translation_vec()).length();
        assert!(
            gap >= 1.5,
            "characters must not share a spot; gap={gap} m"
        );
        assert!((vita.yaw).abs() < 1e-6, "Vita already faces -Z");
        assert!(
            (mpfb2.yaw - std::f32::consts::PI).abs() < 1e-5,
            "MPFB2 must be turned 180° to face the same camera, got {}",
            mpfb2.yaw
        );
        assert_eq!(stage.current_id(), "vita");
        assert!(stage.select("mpfb2"));
        assert_eq!(stage.current_id(), "mpfb2");
        stage.cycle(1);
        assert_eq!(stage.current_id(), "vita");
        let root = mpfb2.root_transform();
        let forward = root.transform_vector(Vec3::NEG_Z);
        // After +π yaw, asset +Z (MPFB2 rest facing) should point toward -Z.
        let world_face = root.transform_vector(Vec3::Z);
        assert!(
            world_face.z < -0.9,
            "turned MPFB2 should face -Z, got {world_face:?}"
        );
        let _ = forward;
    }
}
