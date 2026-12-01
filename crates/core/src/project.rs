//! Versioned character project: character, pose, camera, optional clip,
//! part visibility, and morph weights. Bevy-free. This is not a pose-only JSON.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::math::Vec3;
use crate::morph::MorphController;
use crate::pose::SkeletonPose;
use crate::visibility::PartVisibility;

/// Current write version. Schema 1 files (character/pose/camera/clip only)
/// still load; missing visibility and morph default to "show all" / all-zero.
pub const PROJECT_SCHEMA_VERSION: u32 = 2;
/// Oldest schema this crate will load (the accepted Stage 1 project file).
pub const PROJECT_SCHEMA_VERSION_MIN: u32 = 1;

/// Orbit camera as stored in a project. Source of truth is look-at + yaw +
/// pitch + distance (Y-up), the same parameters the live OrbitRig uses.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectCamera {
    pub look_at: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl ProjectCamera {
    pub fn look_at_vec(self) -> Vec3 {
        Vec3::from_array(self.look_at)
    }

    pub fn eye(self) -> Vec3 {
        let cp = self.pitch.cos();
        self.look_at_vec()
            + Vec3::new(
                self.yaw.sin() * cp * self.distance,
                self.pitch.sin() * self.distance,
                self.yaw.cos() * cp * self.distance,
            )
    }
}

/// Clip playhead stored with the project when a clip is loaded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectClip {
    pub name: String,
    pub time: f32,
    #[serde(default)]
    pub playing: bool,
}

/// Hidden parts, stored as accepted `PartVisibility` ids / aliases (`hair`, …).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectVisibility {
    #[serde(default)]
    pub hidden: Vec<String>,
}

impl ProjectVisibility {
    /// Snapshot hidden part ids from a live `PartVisibility`.
    pub fn store(&mut self, parts: &PartVisibility) {
        self.hidden = parts.hidden.clone();
    }

    /// Re-apply hidden parts. Starts from show-all, then hides each stored name.
    pub fn apply(&self, parts: &mut PartVisibility) -> Result<(), CoreError> {
        parts.show_all();
        for name in &self.hidden {
            parts
                .hide(name)
                .map_err(|e| CoreError::msg(format!("project visibility: {e}")))?;
        }
        Ok(())
    }
}

/// One named morph / expression weight from the accepted `MorphController` catalog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectMorphWeight {
    pub name: String,
    pub weight: f32,
}

/// Morph/expression weights stored with the project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectMorph {
    #[serde(default)]
    pub weights: Vec<ProjectMorphWeight>,
}

impl ProjectMorph {
    /// Snapshot named morph/expression weights that are currently non-zero.
    pub fn store(&mut self, morphs: &MorphController) {
        let mut weights = Vec::new();
        for entry in &morphs.entries {
            let w = named_weight(morphs, &entry.id);
            if w > 1e-4 {
                weights.push(ProjectMorphWeight {
                    name: entry.id.clone(),
                    weight: w,
                });
            }
        }
        self.weights = weights;
    }

    /// Re-apply named morph weights. Starts from reset, then `set_named` each.
    pub fn apply(&self, morphs: &mut MorphController) -> Result<(), CoreError> {
        morphs.reset();
        for w in &self.weights {
            morphs
                .set_named(&w.name, w.weight)
                .map_err(|e| CoreError::msg(format!("project morph: {e}")))?;
        }
        Ok(())
    }
}

/// A saved live-view project. Character, pose, and camera are all required.
/// Visibility and morph are optional so schema 1 files still deserialize.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CharacterProject {
    pub schema_version: u32,
    /// Catalog id (`vita`, `mpfb2`).
    pub character_id: String,
    /// Sample path or filename, for humans; load keys off `character_id`.
    #[serde(default)]
    pub character_source: String,
    /// Existing core pose schema (`locals` + `worlds`). Worlds are recomputed
    /// from locals on load against the restored skeleton.
    pub pose: SkeletonPose,
    pub camera: ProjectCamera,
    #[serde(default)]
    pub clip: Option<ProjectClip>,
    /// Hidden part ids. Absent or empty in schema 1 means show all.
    #[serde(default)]
    pub visibility: ProjectVisibility,
    /// Named morph weights. Absent or empty in schema 1 means all-zero / reset.
    #[serde(default)]
    pub morph: ProjectMorph,
}

impl CharacterProject {
    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), CoreError> {
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json_str(&text)
    }

    pub fn from_json_str(text: &str) -> Result<Self, CoreError> {
        let mut project: Self = serde_json::from_str(text)?;
        if project.schema_version == 0 {
            project.schema_version = PROJECT_SCHEMA_VERSION_MIN;
        }
        if project.schema_version < PROJECT_SCHEMA_VERSION_MIN
            || project.schema_version > PROJECT_SCHEMA_VERSION
        {
            return Err(CoreError::msg(format!(
                "unsupported project schema_version {} (supported {}..={})",
                project.schema_version, PROJECT_SCHEMA_VERSION_MIN, PROJECT_SCHEMA_VERSION
            )));
        }
        if project.character_id.is_empty() {
            return Err(CoreError::msg("project is missing character_id"));
        }
        Ok(project)
    }

    /// Snapshot hidden part ids from a live `PartVisibility`.
    pub fn store_visibility(&mut self, parts: &PartVisibility) {
        self.visibility.hidden = parts.hidden.clone();
    }

    /// Snapshot named morph/expression weights that are currently non-zero.
    pub fn store_morph(&mut self, morphs: &MorphController) {
        let mut weights = Vec::new();
        for entry in &morphs.entries {
            // Read without changing selection: temporarily use set/select-free path.
            let w = named_weight(morphs, &entry.id);
            if w > 1e-4 {
                weights.push(ProjectMorphWeight {
                    name: entry.id.clone(),
                    weight: w,
                });
            }
        }
        self.morph.weights = weights;
    }

    /// Re-apply hidden parts. Starts from show-all, then hides each stored name.
    pub fn apply_visibility(&self, parts: &mut PartVisibility) -> Result<(), CoreError> {
        parts.show_all();
        for name in &self.visibility.hidden {
            parts
                .hide(name)
                .map_err(|e| CoreError::msg(format!("project visibility: {e}")))?;
        }
        Ok(())
    }

    /// Re-apply named morph weights. Starts from reset, then `set_named` each.
    pub fn apply_morph(&self, morphs: &mut MorphController) -> Result<(), CoreError> {
        morphs.reset();
        for w in &self.morph.weights {
            morphs
                .set_named(&w.name, w.weight)
                .map_err(|e| CoreError::msg(format!("project morph: {e}")))?;
        }
        Ok(())
    }
}

fn named_weight(morphs: &MorphController, id: &str) -> f32 {
    let Some(entry) = morphs.entries.iter().find(|e| e.id == id) else {
        return 0.0;
    };
    // Mirror MorphController::current_weight for an arbitrary entry.
    match entry.kind {
        crate::morph::MorphKind::Expression => morphs
            .catalog
            .expressions
            .get(entry.index)
            .and_then(|ex| ex.binds.first())
            .map(|b| {
                let w = morphs.weights.get(b.target_index).copied().unwrap_or(0.0);
                if b.bind_weight.abs() > 1e-6 {
                    (w / b.bind_weight).clamp(0.0, 1.0)
                } else {
                    w
                }
            })
            .unwrap_or(0.0),
        crate::morph::MorphKind::Target => morphs
            .catalog
            .targets
            .get(entry.index)
            .and_then(|t| morphs.weights.get(t.index).copied())
            .unwrap_or(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Transform3;
    use crate::morph::{MorphBind, MorphCatalog, MorphExpression, MorphTargetDef};
    use crate::visibility::{MeshPart, MeshPrimitiveRef};

    fn sample_pose() -> SkeletonPose {
        SkeletonPose {
            locals: vec![Transform3::from_translation(Vec3::Y)],
            worlds: vec![Transform3::from_translation(Vec3::Y)],
        }
    }

    fn sample_camera() -> ProjectCamera {
        ProjectCamera {
            look_at: [0.0, 0.95, 0.05],
            yaw: 1.25,
            pitch: 0.12,
            distance: 2.4,
        }
    }

    #[test]
    fn project_json_roundtrip_includes_character_pose_and_camera() {
        let project = CharacterProject {
            schema_version: PROJECT_SCHEMA_VERSION,
            character_id: "mpfb2".into(),
            character_source: "MPFB2-Adult.glb".into(),
            pose: sample_pose(),
            camera: sample_camera(),
            clip: Some(ProjectClip {
                name: "arm_wave".into(),
                time: 0.9,
                playing: false,
            }),
            visibility: ProjectVisibility::default(),
            morph: ProjectMorph::default(),
        };
        let dir = std::env::temp_dir().join("character-platform-project-roundtrip.json");
        project.save_json(&dir).expect("save");
        let text = std::fs::read_to_string(&dir).unwrap();
        assert!(text.contains("schema_version"));
        assert!(text.contains("character_id"));
        assert!(text.contains("camera"));
        assert!(text.contains("pose"));
        assert!(text.contains("clip"));
        let loaded = CharacterProject::load_json(&dir).expect("load");
        assert_eq!(loaded.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(loaded.character_id, "mpfb2");
        assert_eq!(loaded.character_source, "MPFB2-Adult.glb");
        assert!((loaded.camera.yaw - 1.25).abs() < 1e-6);
        assert!((loaded.camera.distance - 2.4).abs() < 1e-6);
        let clip = loaded.clip.expect("clip");
        assert_eq!(clip.name, "arm_wave");
        assert!((clip.time - 0.9).abs() < 1e-6);
        assert!(loaded.visibility.hidden.is_empty());
        assert!(loaded.morph.weights.is_empty());
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn schema_v1_loads_without_visibility_or_morph_keys() {
        // Minimal schema 1, same required keys as the accepted project file.
        let v1 = r#"{
            "schema_version": 1,
            "character_id": "mpfb2",
            "character_source": "MPFB2-Adult.glb",
            "pose": {
                "locals": [{"translation":[0.0,1.0,0.0],"rotation":[0.0,0.0,0.0,1.0],"scale":[1.0,1.0,1.0]}],
                "worlds": [{"translation":[0.0,1.0,0.0],"rotation":[0.0,0.0,0.0,1.0],"scale":[1.0,1.0,1.0]}]
            },
            "camera": {"look_at":[0.0,0.95,0.05],"yaw":0.96,"pitch":0.13,"distance":2.37},
            "clip": {"name":"arm_wave","time":0.9,"playing":false}
        }"#;
        let loaded = CharacterProject::from_json_str(v1).expect("v1 load");
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.character_id, "mpfb2");
        assert!(loaded.clip.is_some());
        assert!(
            loaded.visibility.hidden.is_empty(),
            "v1 defaults to show-all"
        );
        assert!(
            loaded.morph.weights.is_empty(),
            "v1 defaults to morph reset"
        );
    }

    #[test]
    fn accepted_schema_v1_project_file_still_loads_if_present() {
        let path = Path::new("/workspace/character-platform-preview-p001-view-project/project.json");
        if !path.exists() {
            return;
        }
        let loaded = CharacterProject::load_json(path).expect("accepted v1 project.json");
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.character_id, "mpfb2");
        assert!(loaded.clip.is_some());
        assert!(loaded.visibility.hidden.is_empty());
        assert!(loaded.morph.weights.is_empty());
        // Must not have rewritten the accepted file.
        let on_disk = std::fs::read_to_string(path).unwrap();
        assert!(
            !on_disk.contains("\"schema_version\": 2"),
            "must not rewrite accepted project.json"
        );
    }

    fn hair_parts() -> PartVisibility {
        PartVisibility {
            parts: vec![MeshPart {
                id: "hair".into(),
                display_name: "Hair".into(),
                aliases: vec!["hair".into(), "Hair001".into()],
                match_names: vec!["Hair001.baked".into()],
            }],
            hidden: Vec::new(),
            selected: 0,
        }
    }

    fn blink_morphs() -> MorphController {
        MorphController::from_catalog(MorphCatalog {
            targets: vec![MorphTargetDef {
                name: "Fcl_EYE_Close".into(),
                index: 0,
                mesh_name: "Face.baked".into(),
            }],
            expressions: vec![MorphExpression {
                name: "Blink".into(),
                preset: "blink".into(),
                binds: vec![MorphBind {
                    mesh_name: "Face.baked".into(),
                    target_index: 0,
                    bind_weight: 1.0,
                }],
            }],
        })
    }

    #[test]
    fn visibility_and_morph_store_and_apply_roundtrip() {
        let mut parts = hair_parts();
        parts.hide("hair").unwrap();
        let mut morphs = blink_morphs();
        morphs.set_named("Blink", 1.0).unwrap();
        assert!((morphs.current_weight() - 1.0).abs() < 1e-5);

        let mut project = CharacterProject {
            schema_version: PROJECT_SCHEMA_VERSION,
            character_id: "vita".into(),
            character_source: "Vita.vrm".into(),
            pose: sample_pose(),
            camera: sample_camera(),
            clip: None,
            visibility: ProjectVisibility::default(),
            morph: ProjectMorph::default(),
        };
        project.store_visibility(&parts);
        project.store_morph(&morphs);
        assert_eq!(project.visibility.hidden, vec!["hair".to_string()]);
        assert_eq!(project.morph.weights.len(), 1);
        assert_eq!(project.morph.weights[0].name, "Blink");
        assert!((project.morph.weights[0].weight - 1.0).abs() < 1e-5);

        let dir = std::env::temp_dir().join("character-platform-project-vis-morph.json");
        project.save_json(&dir).expect("save");
        let text = std::fs::read_to_string(&dir).unwrap();
        assert!(text.contains("\"schema_version\": 2"));
        assert!(text.contains("hair"));
        assert!(text.contains("Blink"));
        let loaded = CharacterProject::load_json(&dir).expect("load");
        assert_eq!(loaded.schema_version, 2);

        let mut parts2 = hair_parts();
        let mut morphs2 = blink_morphs();
        // Leave-state first, as the live window does.
        parts2.show_all();
        morphs2.reset();
        assert!(parts2.hidden.is_empty());
        assert!(morphs2.weights.iter().all(|w| *w == 0.0));
        loaded.apply_visibility(&mut parts2).unwrap();
        loaded.apply_morph(&mut morphs2).unwrap();
        assert_eq!(parts2.hidden, vec!["hair".to_string()]);
        assert!((morphs2.current_weight() - 1.0).abs() < 1e-5);
        let _ = std::fs::remove_file(&dir);
        let _ = MeshPrimitiveRef::default();
    }
}
