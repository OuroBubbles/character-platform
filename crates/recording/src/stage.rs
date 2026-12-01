//! Kinematic *stage* recording. Bevy-free, no Rapier, no physics session.
//!
//! A versioned `"kind": "stage-clip"` document stores the shared placements
//! and, at each sample time, every figure's pose (the playing clip and any
//! held figure). Playback restores those stored poses — it is not enough to
//! retick a blank Vita ClipPlayer from t = 0, which would drop the second
//! character. This is a distinct document from [`crate::ClipRecording`]
//! (`kind: "clip"`) and from a stage project (`kind: "stage"`).

use std::path::{Path, PathBuf};

use character_core::{
    ClipPlayer, ProjectCamera, Skeleton, SkeletonPose, StagePlacement,
};
use serde::{Deserialize, Serialize};

use crate::RecordingError;

pub const STAGE_RECORDING_KIND: &str = "stage-clip";
pub const STAGE_RECORDING_SCHEMA_VERSION: u32 = 1;

/// One figure's pose at a sample time.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageFigureSample {
    pub character_id: String,
    pub pose: SkeletonPose,
    #[serde(default)]
    pub hand_l_y: Option<f32>,
    /// True if this figure's clip player was the one advancing at `time`.
    #[serde(default)]
    pub playing: bool,
}

/// One sampled instant of a multi-character stage take.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageRecordingSample {
    pub time: f32,
    #[serde(default)]
    pub label: String,
    pub figures: Vec<StageFigureSample>,
}

impl StageRecordingSample {
    pub fn figure(&self, id: &str) -> Option<&StageFigureSample> {
        self.figures
            .iter()
            .find(|f| f.character_id.eq_ignore_ascii_case(id))
    }
}

/// A saved kinematic stage take: placements plus per-figure sampled poses.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageRecording {
    /// Must be `"stage-clip"` so this cannot be mistaken for a single-character
    /// clip recording or a stage project.
    pub kind: String,
    pub schema_version: u32,
    pub placements: Vec<StagePlacement>,
    /// Selected character id at record time (`vita`, `mpfb2`, …).
    #[serde(default)]
    pub selected: String,
    /// Character whose clip was playing (the other figures are held).
    #[serde(default)]
    pub playing_id: String,
    pub clip_name: String,
    pub start: f32,
    pub end: f32,
    #[serde(default)]
    pub camera: Option<ProjectCamera>,
    pub samples: Vec<StageRecordingSample>,
}

impl StageRecording {
    pub fn new(
        placements: Vec<StagePlacement>,
        selected: impl Into<String>,
        playing_id: impl Into<String>,
        clip_name: impl Into<String>,
        start: f32,
        end: f32,
    ) -> Self {
        Self {
            kind: STAGE_RECORDING_KIND.into(),
            schema_version: STAGE_RECORDING_SCHEMA_VERSION,
            placements,
            selected: selected.into(),
            playing_id: playing_id.into(),
            clip_name: clip_name.into(),
            start,
            end,
            camera: None,
            samples: Vec::new(),
        }
    }

    pub fn sample_named(&self, label: &str) -> Option<&StageRecordingSample> {
        self.samples
            .iter()
            .find(|s| s.label.eq_ignore_ascii_case(label))
    }

    pub fn sample_at(&self, time: f32) -> Option<&StageRecordingSample> {
        self.samples
            .iter()
            .min_by(|a, b| {
                (a.time - time)
                    .abs()
                    .partial_cmp(&(b.time - time).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .filter(|s| (s.time - time).abs() < 1e-3)
    }

    pub fn push_sample(&mut self, time: f32, label: impl Into<String>, figures: Vec<StageFigureSample>) {
        let time = time.max(0.0);
        let label = label.into();
        if let Some(existing) = self
            .samples
            .iter_mut()
            .find(|s| (s.time - time).abs() < 1e-4)
        {
            if !label.is_empty() {
                existing.label = label;
            }
            existing.figures = figures;
            return;
        }
        self.samples.push(StageRecordingSample {
            time,
            label,
            figures,
        });
        self.samples
            .sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        if let Some(first) = self.samples.first() {
            self.start = first.time;
        }
        if let Some(last) = self.samples.last() {
            self.end = last.time.max(self.end);
        }
    }

    /// Seek the playing figure's ClipPlayer to a stored sample time (no tick from 0).
    pub fn restore_player(player: &mut ClipPlayer, sample: &StageRecordingSample) {
        player.seek(sample.time);
        player.pause();
    }

    /// Pose to display for one figure in this sample (worlds recomputed).
    pub fn restored_pose(sample: &StageFigureSample, skeleton: &Skeleton) -> SkeletonPose {
        sample.pose.recompute(skeleton)
    }

    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), RecordingError> {
        let path = path.as_ref();
        if is_accepted_clip_recording_path(path) {
            return Err(RecordingError::Message(format!(
                "refusing to write a stage recording over accepted clip recording {}",
                path.display()
            )));
        }
        if is_accepted_stage_project_file(path) {
            return Err(RecordingError::Message(format!(
                "refusing to write a stage recording over accepted stage project {}",
                path.display()
            )));
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, RecordingError> {
        let json = std::fs::read_to_string(path)?;
        Self::from_json_str(&json)
    }

    pub fn from_json_str(text: &str) -> Result<Self, RecordingError> {
        let rec: Self = serde_json::from_str(text)?;
        if rec.kind != STAGE_RECORDING_KIND {
            return Err(RecordingError::Message(format!(
                "not a stage recording (kind {:?}, expected {:?})",
                rec.kind, STAGE_RECORDING_KIND
            )));
        }
        if rec.schema_version != STAGE_RECORDING_SCHEMA_VERSION {
            return Err(RecordingError::Message(format!(
                "unsupported stage recording schema_version {} (supported {})",
                rec.schema_version, STAGE_RECORDING_SCHEMA_VERSION
            )));
        }
        if rec.clip_name.is_empty() {
            return Err(RecordingError::Message(
                "stage recording is missing clip_name".into(),
            ));
        }
        if rec.samples.is_empty() {
            return Err(RecordingError::Message(
                "stage recording has no samples".into(),
            ));
        }
        Ok(rec)
    }
}

fn accepted_clip_recording_paths() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/workspace/character-platform-preview-p001-record/clip-recording.json"),
        PathBuf::from("/workspace/character-platform-preview-p001-record-r2/clip-recording.json"),
    ]
}

fn accepted_stage_project_files() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/workspace/character-platform-preview-p001-stage-project/stage-project.json"),
        PathBuf::from(
            "/workspace/character-platform-preview-p001-stage-project-r2/stage-project.json",
        ),
    ]
}

fn same_path(a: &Path, b: &Path) -> bool {
    let ca = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
    let cb = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

pub fn is_accepted_clip_recording_path(path: &Path) -> bool {
    accepted_clip_recording_paths()
        .iter()
        .any(|p| same_path(path, p))
}

fn is_accepted_stage_project_file(path: &Path) -> bool {
    accepted_stage_project_files()
        .iter()
        .any(|p| same_path(path, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use character_core::math::Transform3;
    use character_core::{AnimationClip, Bone, BoneId, ClipPlayer, Skeleton, SkeletonPose, Vec3, ARM_WAVE_PEAK};

    fn one_bone_skel() -> Skeleton {
        let mut skel = Skeleton::default();
        skel.bones = vec![Bone {
            id: BoneId(0),
            name: "hand_l".into(),
            parent: None,
            rest_local: Transform3::from_translation(Vec3::Y),
        }];
        skel
    }

    fn pose_at(y: f32) -> SkeletonPose {
        SkeletonPose {
            locals: vec![Transform3::from_translation(Vec3::new(0.0, y, 0.0))],
            worlds: vec![Transform3::from_translation(Vec3::new(0.0, y, 0.0))],
        }
    }

    fn placements() -> Vec<StagePlacement> {
        vec![
            StagePlacement {
                character_id: "vita".into(),
                translation: [1.05, 0.102, 0.0],
                yaw: 0.0,
            },
            StagePlacement {
                character_id: "mpfb2".into(),
                translation: [-1.05, 0.168, 0.0],
                yaw: std::f32::consts::PI,
            },
        ]
    }

    fn figures(vita_y: f32, mpfb2_y: f32, playing_vita: bool) -> Vec<StageFigureSample> {
        vec![
            StageFigureSample {
                character_id: "vita".into(),
                pose: pose_at(vita_y),
                hand_l_y: Some(vita_y),
                playing: playing_vita,
            },
            StageFigureSample {
                character_id: "mpfb2".into(),
                pose: pose_at(mpfb2_y),
                hand_l_y: Some(mpfb2_y),
                playing: false,
            },
        ]
    }

    #[test]
    fn stage_recording_roundtrip_keeps_placements_and_both_poses() {
        let skel = one_bone_skel();
        let clip = AnimationClip {
            name: "arm_wave".into(),
            duration: 2.0,
            looping: false,
            tracks: vec![],
        };
        let mut player = ClipPlayer::new(clip);
        let mut rec = StageRecording::new(placements(), "vita", "vita", "arm_wave", 0.0, ARM_WAVE_PEAK);
        rec.push_sample(0.0, "rest", figures(1.34, 1.10, true));
        rec.push_sample(0.45, "mid", figures(1.56, 1.10, true));
        rec.push_sample(0.90, "peak", figures(1.63, 1.10, true));
        rec.push_sample(0.15, "frame", figures(1.40, 1.10, true));

        let dir = std::env::temp_dir().join("character-platform-stage-recording-roundtrip.json");
        rec.save_json(&dir).expect("save");
        let text = std::fs::read_to_string(&dir).unwrap();
        assert!(text.contains("\"kind\": \"stage-clip\""));
        assert!(text.contains("\"schema_version\": 1"));
        assert!(text.contains("arm_wave"));
        assert!(text.contains("placements"));
        assert!(text.contains("vita"));
        assert!(text.contains("mpfb2"));
        assert!(text.contains("\"playing_id\""));
        let loaded = StageRecording::load_json(&dir).expect("load");
        assert_eq!(loaded.kind, STAGE_RECORDING_KIND);
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.clip_name, "arm_wave");
        assert_eq!(loaded.playing_id, "vita");
        assert_eq!(loaded.placements.len(), 2);
        assert_eq!(loaded.samples.len(), 4);
        assert!((loaded.start - 0.0).abs() < 1e-6);
        assert!((loaded.end - 0.90).abs() < 1e-6);
        let peak = loaded.sample_named("peak").expect("peak");
        assert!((peak.time - 0.90).abs() < 1e-6);
        let vita = peak.figure("vita").expect("vita figure");
        let mpfb2 = peak.figure("mpfb2").expect("mpfb2 figure");
        assert!((vita.hand_l_y.unwrap() - 1.63).abs() < 1e-5);
        assert!((mpfb2.hand_l_y.unwrap() - 1.10).abs() < 1e-5);
        assert!(vita.playing);
        assert!(!mpfb2.playing);

        // Playback restores the stored time and both poses without ticking from 0.
        player.play();
        player.tick(0.10);
        assert!(player.time > 0.05, "player had been ticking");
        StageRecording::restore_player(&mut player, peak);
        assert!((player.time - 0.90).abs() < 1e-5);
        assert!(!player.playing);
        let vita_pose = StageRecording::restored_pose(vita, &skel);
        let mpfb2_pose = StageRecording::restored_pose(mpfb2, &skel);
        assert!((vita_pose.worlds[0].translation.y - 1.63).abs() < 1e-5);
        assert!((mpfb2_pose.worlds[0].translation.y - 1.10).abs() < 1e-5);
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn clip_recording_does_not_parse_as_a_stage_recording() {
        let text = r#"{
            "kind": "clip",
            "schema_version": 1,
            "character_id": "vita",
            "character_source": "Vita.vrm",
            "clip_name": "arm_wave",
            "start": 0.0,
            "end": 0.9,
            "samples": [{"time": 0.0, "label": "rest", "pose": {"locals": [], "worlds": []}}]
        }"#;
        assert!(StageRecording::from_json_str(text).is_err());
    }

    #[test]
    fn stage_project_does_not_parse_as_a_stage_recording() {
        let text = r#"{
            "kind": "stage",
            "schema_version": 2,
            "placements": [],
            "selected": "vita",
            "figures": [],
            "camera": {"look_at": [0,1,0], "yaw": 0.0, "pitch": 0.0, "distance": 4.0}
        }"#;
        assert!(StageRecording::from_json_str(text).is_err());
    }

    #[test]
    fn physics_recording_does_not_parse_as_a_stage_recording() {
        let text = r#"{
            "header": {"format_version": 1, "params": {
                "timestep_hz": 120, "gravity": [0, -9.8, 0],
                "motors_enabled": true, "stance_enabled": true,
                "character_source": "x", "notes": ""
            }, "body_names": []},
            "frames": [],
            "events": []
        }"#;
        assert!(StageRecording::from_json_str(text).is_err());
    }

    #[test]
    fn accepted_clip_recordings_load_as_clip_and_are_not_rewritten() {
        use crate::ClipRecording;
        for path in accepted_clip_recording_paths() {
            if !path.exists() {
                continue;
            }
            let before = std::fs::read(&path).expect("read accepted");
            let loaded = ClipRecording::load_json(&path).expect("accepted clip still loads");
            assert_eq!(loaded.kind, crate::CLIP_RECORDING_KIND);
            let rec = StageRecording::new(placements(), "vita", "vita", "arm_wave", 0.0, 0.9);
            // empty samples would also fail from_json, but save must refuse first.
            let err = rec.save_json(&path).expect_err("must refuse accepted clip path");
            let after = std::fs::read(&path).expect("re-read accepted");
            assert_eq!(before, after, "accepted clip recording was rewritten: {}", path.display());
            let msg = err.to_string();
            assert!(
                msg.contains("refusing") || msg.contains("accepted"),
                "unexpected error: {msg}"
            );
        }
    }
}
