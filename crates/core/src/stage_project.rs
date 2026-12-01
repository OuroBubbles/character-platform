//! Versioned multi-character *stage* project. Bevy-free.
//!
//! This is a separate document from the single-character [`crate::CharacterProject`]
//! (schema 1 and schema 2). It is identified by `"kind": "stage"` and its own
//! `schema_version`. Schema 2 adds optional per-figure visibility and morph
//! weights. Schema 1 files still load; missing fields mean show-all and morph
//! reset. Loading or saving a stage project must not rewrite the accepted
//! single-character project files or the accepted schema 1 stage-project file.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::morph::MorphController;
use crate::pose::SkeletonPose;
use crate::project::{ProjectCamera, ProjectMorph, ProjectVisibility};
use crate::stage::{CharacterStage, StagePlacement};
use crate::visibility::PartVisibility;

/// Document kind written into every stage project file.
pub const STAGE_PROJECT_KIND: &str = "stage";
/// Current write version for stage projects. Independent of
/// [`crate::PROJECT_SCHEMA_VERSION`] (the single-character schema).
/// Schema 2 adds optional per-figure visibility and morph; schema 1 still loads.
pub const STAGE_PROJECT_SCHEMA_VERSION: u32 = 2;
/// Oldest stage schema this crate will load (the accepted first-cut stage file).
pub const STAGE_PROJECT_SCHEMA_VERSION_MIN: u32 = 1;

/// One figure's pose (and, from schema 2, visibility and morph) in a stage project.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageFigureState {
    pub character_id: String,
    pub pose: SkeletonPose,
    /// Hidden part ids. Absent or empty in schema 1 means show all.
    #[serde(default)]
    pub visibility: ProjectVisibility,
    /// Named morph weights. Absent or empty in schema 1 means all-zero / reset.
    #[serde(default)]
    pub morph: ProjectMorph,
}

impl StageFigureState {
    pub fn new(character_id: impl Into<String>, pose: SkeletonPose) -> Self {
        Self {
            character_id: character_id.into(),
            pose,
            visibility: ProjectVisibility::default(),
            morph: ProjectMorph::default(),
        }
    }

    pub fn store_visibility(&mut self, parts: &PartVisibility) {
        self.visibility.store(parts);
    }

    pub fn store_morph(&mut self, morphs: &MorphController) {
        self.morph.store(morphs);
    }

    pub fn apply_visibility(&self, parts: &mut PartVisibility) -> Result<(), CoreError> {
        self.visibility.apply(parts)
    }

    pub fn apply_morph(&self, morphs: &mut MorphController) -> Result<(), CoreError> {
        self.morph.apply(morphs)
    }
}

/// A saved multi-character stage: placements, selection, per-figure poses,
/// the OrbitRig camera, and (schema 2) per-figure visibility and morph.
/// Visibility and morph are omitted in schema 1 and default to show-all / reset.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageProject {
    /// Must be `"stage"` so this cannot be mistaken for a single-character
    /// `CharacterProject`.
    pub kind: String,
    pub schema_version: u32,
    pub placements: Vec<StagePlacement>,
    /// Selected character id (`vita`, `mpfb2`, …).
    pub selected: String,
    pub figures: Vec<StageFigureState>,
    pub camera: ProjectCamera,
}

impl StageProject {
    pub fn new(
        placements: Vec<StagePlacement>,
        selected: impl Into<String>,
        figures: Vec<StageFigureState>,
        camera: ProjectCamera,
    ) -> Self {
        Self {
            kind: STAGE_PROJECT_KIND.into(),
            schema_version: STAGE_PROJECT_SCHEMA_VERSION,
            placements,
            selected: selected.into(),
            figures,
            camera,
        }
    }

    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), CoreError> {
        let path = path.as_ref();
        refuse_accepted_character_project_path(path)?;
        refuse_accepted_stage_project_path(path)?;
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json_str(&text)
    }

    pub fn from_json_str(text: &str) -> Result<Self, CoreError> {
        let project: Self = serde_json::from_str(text)?;
        if project.kind != STAGE_PROJECT_KIND {
            return Err(CoreError::msg(format!(
                "not a stage project (kind {:?}, expected {:?})",
                project.kind, STAGE_PROJECT_KIND
            )));
        }
        if project.schema_version < STAGE_PROJECT_SCHEMA_VERSION_MIN
            || project.schema_version > STAGE_PROJECT_SCHEMA_VERSION
        {
            return Err(CoreError::msg(format!(
                "unsupported stage project schema_version {} (supported {}..={})",
                project.schema_version,
                STAGE_PROJECT_SCHEMA_VERSION_MIN,
                STAGE_PROJECT_SCHEMA_VERSION
            )));
        }
        if project.placements.is_empty() {
            return Err(CoreError::msg("stage project has no placements"));
        }
        if project.selected.is_empty() {
            return Err(CoreError::msg("stage project is missing selected"));
        }
        if project.figure(&project.selected).is_none()
            && project
                .placements
                .iter()
                .all(|p| p.character_id != project.selected)
        {
            return Err(CoreError::msg(format!(
                "stage project selected '{}' is not in placements",
                project.selected
            )));
        }
        Ok(project)
    }

    pub fn figure(&self, id: &str) -> Option<&StageFigureState> {
        self.figures
            .iter()
            .find(|f| f.character_id.eq_ignore_ascii_case(id))
    }

    /// Copy placements and the selected character onto a live `CharacterStage`.
    /// Poses and camera are applied by the desktop session.
    pub fn apply_stage(&self, stage: &mut CharacterStage) -> Result<(), CoreError> {
        stage.placements = self.placements.clone();
        if !stage.select(&self.selected) {
            return Err(CoreError::msg(format!(
                "stage project selected '{}' is not in placements",
                self.selected
            )));
        }
        Ok(())
    }
}

/// Paths of the accepted single-character projects that must never be rewritten.
pub fn accepted_character_project_paths() -> &'static [&'static str] {
    &[
        "/workspace/character-platform-preview-p001-view-project/project.json",
        "/workspace/character-platform-preview-p001-view-project-r2/project.json",
    ]
}

/// Accepted schema 1 stage project that must never be rewritten.
pub fn accepted_stage_project_paths() -> &'static [&'static str] {
    &["/workspace/character-platform-preview-p001-stage-project/stage-project.json"]
}

pub fn is_accepted_stage_project_path(path: &Path) -> bool {
    let Ok(canon) = path.canonicalize().or_else(|_| {
        Ok::<_, std::io::Error>(path.to_path_buf())
    }) else {
        return false;
    };
    accepted_stage_project_paths().iter().any(|accepted| {
        Path::new(accepted) == canon
            || Path::new(accepted) == path
            || canon.ends_with("p001-stage-project/stage-project.json")
            || path.ends_with("p001-stage-project/stage-project.json")
    })
}

fn refuse_accepted_stage_project_path(path: &Path) -> Result<(), CoreError> {
    if is_accepted_stage_project_path(path) {
        return Err(CoreError::msg(format!(
            "refusing to write a stage project over accepted schema 1 stage file {}",
            path.display()
        )));
    }
    Ok(())
}

pub fn is_accepted_character_project_path(path: &Path) -> bool {
    let Ok(canon) = path.canonicalize().or_else(|_| {
        // The file may not exist yet; compare the lexical form.
        Ok::<_, std::io::Error>(path.to_path_buf())
    }) else {
        return false;
    };
    accepted_character_project_paths().iter().any(|accepted| {
        Path::new(accepted) == canon
            || Path::new(accepted) == path
            || canon.ends_with("p001-view-project/project.json")
            || canon.ends_with("p001-view-project-r2/project.json")
            || path.ends_with("p001-view-project/project.json")
            || path.ends_with("p001-view-project-r2/project.json")
    })
}

fn refuse_accepted_character_project_path(path: &Path) -> Result<(), CoreError> {
    if is_accepted_character_project_path(path) {
        return Err(CoreError::msg(format!(
            "refusing to write a stage project over accepted single-character file {}",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Quat, Transform3, Vec3};
    use crate::project::CharacterProject;

    fn sample_pose() -> SkeletonPose {
        SkeletonPose {
            locals: vec![Transform3::from_translation(Vec3::Y)],
            worlds: vec![Transform3::from_translation(Vec3::Y)],
        }
    }

    fn sample_camera() -> ProjectCamera {
        ProjectCamera {
            look_at: [0.0, 1.0, 0.0],
            yaw: 0.87,
            pitch: 0.05,
            distance: 4.3,
        }
    }

    fn sample_stage_project() -> StageProject {
        let mut stage = CharacterStage::vita_mpfb2_side_by_side();
        stage.placements[0].translation[1] = 0.10;
        stage.placements[1].translation[1] = 0.17;
        stage.select("mpfb2");
        StageProject::new(
            stage.placements.clone(),
            stage.current_id(),
            vec![
                StageFigureState::new("vita", sample_pose()),
                StageFigureState::new(
                    "mpfb2",
                    SkeletonPose {
                        locals: vec![Transform3::from_translation_rotation(
                            Vec3::Y,
                            Quat::from_rotation_z(-80.0_f32.to_radians()),
                        )],
                        worlds: vec![Transform3::from_translation(Vec3::Y)],
                    },
                ),
            ],
            sample_camera(),
        )
    }

    #[test]
    fn stage_project_json_roundtrip_keeps_placements_selection_poses_and_camera() {
        let project = sample_stage_project();
        let dir = std::env::temp_dir().join("character-platform-stage-project-roundtrip.json");
        project.save_json(&dir).expect("save");
        let text = std::fs::read_to_string(&dir).unwrap();
        assert!(text.contains("\"kind\": \"stage\""));
        assert!(text.contains("\"schema_version\": 2"));
        assert!(text.contains("visibility"));
        assert!(text.contains("morph"));
        assert!(text.contains("mpfb2"));
        assert!(text.contains("vita"));
        assert!(text.contains("placements"));
        assert!(text.contains("selected"));
        assert!(text.contains("figures"));
        assert!(text.contains("camera"));
        let loaded = StageProject::load_json(&dir).expect("load");
        assert_eq!(loaded.kind, STAGE_PROJECT_KIND);
        assert_eq!(loaded.schema_version, 2);
        assert!(loaded.figure("vita").unwrap().visibility.hidden.is_empty());
        assert!(loaded.figure("vita").unwrap().morph.weights.is_empty());
        assert_eq!(loaded.selected, "mpfb2");
        assert_eq!(loaded.placements.len(), 2);
        assert_eq!(loaded.figures.len(), 2);
        assert!((loaded.camera.yaw - 0.87).abs() < 1e-6);
        let mut stage = CharacterStage::vita_mpfb2_side_by_side();
        loaded.apply_stage(&mut stage).expect("apply");
        assert_eq!(stage.current_id(), "mpfb2");
        assert_eq!(
            stage.placement("vita").unwrap().translation,
            loaded.placements[0].translation
        );
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn stage_project_refuses_to_write_accepted_character_project_files() {
        for path in accepted_character_project_paths() {
            let p = Path::new(path);
            if !p.exists() {
                continue;
            }
            let before = std::fs::read(p).unwrap();
            let err = sample_stage_project()
                .save_json(p)
                .expect_err("must refuse accepted character project path");
            let after = std::fs::read(p).unwrap();
            assert_eq!(before, after, "must not rewrite {path}");
            let msg = format!("{err}");
            assert!(
                msg.contains("refusing") || msg.contains("accepted"),
                "unexpected error: {msg}"
            );
        }
    }

    #[test]
    fn accepted_single_character_v1_and_v2_project_files_load_in_place_and_are_not_rewritten() {
        let cases: &[(&str, u32, &str)] = &[
            (
                "/workspace/character-platform-preview-p001-view-project/project.json",
                1,
                "mpfb2",
            ),
            (
                "/workspace/character-platform-preview-p001-view-project-r2/project.json",
                2,
                "vita",
            ),
        ];
        for (path, schema, character) in cases {
            let p = Path::new(path);
            if !p.exists() {
                continue;
            }
            let before = std::fs::read(p).expect("read accepted project");
            let loaded = CharacterProject::load_json(p)
                .unwrap_or_else(|e| panic!("accepted schema {schema} {path} must load: {e}"));
            assert_eq!(loaded.schema_version, *schema, "{path}");
            assert_eq!(loaded.character_id, *character, "{path}");
            let after = std::fs::read(p).expect("re-read accepted project");
            assert_eq!(
                before, after,
                "must not rewrite accepted single-character project {path}"
            );
            // A stage loader must not accept or rewrite these files either.
            assert!(
                StageProject::load_json(p).is_err(),
                "single-character project must not parse as a stage project: {path}"
            );
            let after2 = std::fs::read(p).expect("re-read after rejected stage load");
            assert_eq!(before, after2, "stage load must not rewrite {path}");
        }
    }


    #[test]
    fn schema_v1_stage_json_without_visibility_or_morph_still_loads() {
        let v1 = serde_json::json!({
            "kind": "stage",
            "schema_version": 1,
            "placements": [
                {"character_id": "vita", "translation": [1.05, 0.1, 0.0], "yaw": 0.0},
                {"character_id": "mpfb2", "translation": [-1.05, 0.17, 0.0], "yaw": 3.14159}
            ],
            "selected": "vita",
            "figures": [
                {"character_id": "vita", "pose": {"locals": [], "worlds": []}},
                {"character_id": "mpfb2", "pose": {"locals": [], "worlds": []}}
            ],
            "camera": {"look_at": [0.0, 1.0, 0.0], "yaw": 0.0, "pitch": 0.0, "distance": 4.3}
        });
        let loaded = StageProject::from_json_str(&v1.to_string()).expect("schema 1 must load");
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.selected, "vita");
        for fig in &loaded.figures {
            assert!(
                fig.visibility.hidden.is_empty(),
                "schema 1 defaults to show-all"
            );
            assert!(
                fig.morph.weights.is_empty(),
                "schema 1 defaults to morph reset"
            );
        }
    }

    #[test]
    fn accepted_stage_schema_v1_file_loads_in_place_and_is_not_rewritten() {
        let path = "/workspace/character-platform-preview-p001-stage-project/stage-project.json";
        let p = Path::new(path);
        if !p.exists() {
            return;
        }
        let before = std::fs::read(p).expect("read accepted stage project");
        let loaded = StageProject::load_json(p)
            .unwrap_or_else(|e| panic!("accepted stage schema 1 {path} must load: {e}"));
        assert_eq!(loaded.kind, STAGE_PROJECT_KIND);
        assert_eq!(loaded.schema_version, 1, "{path}");
        assert_eq!(loaded.selected, "mpfb2");
        assert_eq!(loaded.placements.len(), 2);
        for fig in &loaded.figures {
            assert!(
                fig.visibility.hidden.is_empty(),
                "{} missing vis must mean show-all",
                fig.character_id
            );
            assert!(
                fig.morph.weights.is_empty(),
                "{} missing morph must mean reset",
                fig.character_id
            );
        }
        let after = std::fs::read(p).expect("re-read accepted stage project");
        assert_eq!(before, after, "must not rewrite accepted stage project {path}");
        let err = loaded
            .save_json(p)
            .expect_err("must refuse to overwrite accepted schema 1 stage file");
        let after2 = std::fs::read(p).expect("re-read after refused save");
        assert_eq!(before, after2, "refused save must not rewrite {path}");
        let msg = format!("{err}");
        assert!(
            msg.contains("refusing") || msg.contains("accepted"),
            "unexpected error: {msg}"
        );
    }

    #[test]
    fn schema_v2_roundtrip_keeps_per_figure_visibility_and_morph() {
        let mut project = sample_stage_project();
        project.schema_version = STAGE_PROJECT_SCHEMA_VERSION;
        if let Some(vita) = project
            .figures
            .iter_mut()
            .find(|f| f.character_id == "vita")
        {
            vita.visibility.hidden = vec!["hair".into()];
            vita.morph.weights = vec![crate::project::ProjectMorphWeight {
                name: "Blink".into(),
                weight: 1.0,
            }];
        }
        let dir = std::env::temp_dir().join("character-platform-stage-project-r2-roundtrip.json");
        project.save_json(&dir).expect("save");
        let text = std::fs::read_to_string(&dir).unwrap();
        assert!(text.contains("\"schema_version\": 2"));
        assert!(text.contains("hair"));
        assert!(text.contains("Blink"));
        let loaded = StageProject::load_json(&dir).expect("load");
        assert_eq!(loaded.schema_version, 2);
        let vita = loaded.figure("vita").unwrap();
        assert_eq!(vita.visibility.hidden, ["hair"]);
        assert_eq!(vita.morph.weights.len(), 1);
        assert_eq!(vita.morph.weights[0].name, "Blink");
        assert!((vita.morph.weights[0].weight - 1.0).abs() < 1e-6);
        let mpfb2 = loaded.figure("mpfb2").unwrap();
        assert!(mpfb2.visibility.hidden.is_empty());
        assert!(mpfb2.morph.weights.is_empty());
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn character_project_rejects_a_stage_document() {
        let project = sample_stage_project();
        let text = serde_json::to_string_pretty(&project).unwrap();
        assert!(
            CharacterProject::from_json_str(&text).is_err(),
            "a stage document must not load as a single-character CharacterProject"
        );
    }
}
