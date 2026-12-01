//! Kinematic clip recording. Bevy-free, no Rapier, no physics session.
//!
//! A versioned `"kind": "clip"` document stores the clip name, start/end, and
//! sampled pose times (with the pose itself) so playback can restore those
//! times by seek + stored pose, not only by reticking a blank ClipPlayer
//! from t = 0.

use std::path::Path;

use character_core::{ClipPlayer, Skeleton, SkeletonPose};
use serde::{Deserialize, Serialize};

use crate::RecordingError;

pub const CLIP_RECORDING_KIND: &str = "clip";
pub const CLIP_RECORDING_SCHEMA_VERSION: u32 = 1;

/// One sampled pose in a kinematic clip recording.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipRecordingSample {
    pub time: f32,
    #[serde(default)]
    pub label: String,
    /// Pose at `time`. Playback applies this (recomputed against the skeleton)
    /// rather than reticking from a blank player as the only path.
    pub pose: SkeletonPose,
    #[serde(default)]
    pub hand_l_y: Option<f32>,
}

/// A saved kinematic clip take, distinct from the physics [`crate::Recording`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipRecording {
    /// Must be `"clip"` so this cannot be mistaken for a physics recording.
    pub kind: String,
    pub schema_version: u32,
    #[serde(default)]
    pub character_id: String,
    #[serde(default)]
    pub character_source: String,
    pub clip_name: String,
    pub start: f32,
    pub end: f32,
    pub samples: Vec<ClipRecordingSample>,
}

impl ClipRecording {
    pub fn new(
        character_id: impl Into<String>,
        character_source: impl Into<String>,
        clip_name: impl Into<String>,
        start: f32,
        end: f32,
    ) -> Self {
        Self {
            kind: CLIP_RECORDING_KIND.into(),
            schema_version: CLIP_RECORDING_SCHEMA_VERSION,
            character_id: character_id.into(),
            character_source: character_source.into(),
            clip_name: clip_name.into(),
            start,
            end,
            samples: Vec::new(),
        }
    }

    pub fn push_sample(
        &mut self,
        time: f32,
        label: impl Into<String>,
        pose: SkeletonPose,
        hand_l_y: Option<f32>,
    ) {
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
            existing.pose = pose;
            existing.hand_l_y = hand_l_y.or(existing.hand_l_y);
            return;
        }
        self.samples.push(ClipRecordingSample {
            time,
            label,
            pose,
            hand_l_y,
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

    pub fn sample_named(&self, label: &str) -> Option<&ClipRecordingSample> {
        self.samples
            .iter()
            .find(|s| s.label.eq_ignore_ascii_case(label))
    }

    pub fn sample_at(&self, time: f32) -> Option<&ClipRecordingSample> {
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

    /// Restore the playhead to a stored sample time without ticking from 0.
    /// The caller should display `sample.pose.recompute(skeleton)`.
    pub fn restore_player(player: &mut ClipPlayer, sample: &ClipRecordingSample) {
        player.seek(sample.time);
        player.pause();
    }

    /// Pose to display for this sample (worlds recomputed against the skeleton).
    pub fn restored_pose(sample: &ClipRecordingSample, skeleton: &Skeleton) -> SkeletonPose {
        sample.pose.recompute(skeleton)
    }

    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), RecordingError> {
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
        if rec.kind != CLIP_RECORDING_KIND {
            return Err(RecordingError::Message(format!(
                "not a clip recording (kind {:?}, expected {:?})",
                rec.kind, CLIP_RECORDING_KIND
            )));
        }
        if rec.schema_version != CLIP_RECORDING_SCHEMA_VERSION {
            return Err(RecordingError::Message(format!(
                "unsupported clip recording schema_version {} (supported {})",
                rec.schema_version, CLIP_RECORDING_SCHEMA_VERSION
            )));
        }
        if rec.clip_name.is_empty() {
            return Err(RecordingError::Message(
                "clip recording is missing clip_name".into(),
            ));
        }
        if rec.samples.is_empty() {
            return Err(RecordingError::Message(
                "clip recording has no samples".into(),
            ));
        }
        Ok(rec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use character_core::math::Transform3;
    use character_core::{AnimationClip, Bone, BoneId, ClipPlayer, Skeleton, SkeletonPose, Vec3};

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

    #[test]
    fn clip_recording_roundtrip_and_restore_without_ticking() {
        let skel = one_bone_skel();
        let clip = AnimationClip {
            name: "arm_wave".into(),
            duration: 2.0,
            looping: false,
            tracks: vec![],
        };
        let mut player = ClipPlayer::new(clip);
        let mut rec = ClipRecording::new("vita", "Vita.vrm", "arm_wave", 0.0, 0.9);
        rec.push_sample(0.0, "rest", pose_at(1.34), Some(1.34));
        rec.push_sample(0.45, "mid", pose_at(1.56), Some(1.56));
        rec.push_sample(0.90, "peak", pose_at(1.63), Some(1.63));
        // An in-between frame, no special label.
        rec.push_sample(0.15, "frame", pose_at(1.40), Some(1.40));

        let dir = std::env::temp_dir().join("character-platform-clip-recording-roundtrip.json");
        rec.save_json(&dir).expect("save");
        let text = std::fs::read_to_string(&dir).unwrap();
        assert!(text.contains("\"kind\": \"clip\""));
        assert!(text.contains("\"schema_version\": 1"));
        assert!(text.contains("arm_wave"));
        assert!(text.contains("\"start\""));
        assert!(text.contains("\"end\""));
        assert!(text.contains("samples"));
        let loaded = ClipRecording::load_json(&dir).expect("load");
        assert_eq!(loaded.kind, CLIP_RECORDING_KIND);
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.clip_name, "arm_wave");
        assert_eq!(loaded.samples.len(), 4);
        assert!((loaded.start - 0.0).abs() < 1e-6);
        assert!((loaded.end - 0.90).abs() < 1e-6);
        let peak = loaded.sample_named("peak").expect("peak sample");
        assert!((peak.time - 0.90).abs() < 1e-6);

        // Playback restores the stored time and pose without ticking from 0.
        player.play();
        player.tick(0.10);
        assert!(player.time > 0.05, "player had been ticking");
        ClipRecording::restore_player(&mut player, peak);
        assert!((player.time - 0.90).abs() < 1e-5);
        assert!(!player.playing);
        let pose = ClipRecording::restored_pose(peak, &skel);
        assert!((pose.worlds[0].translation.y - 1.63).abs() < 1e-5);
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn physics_recording_does_not_parse_as_a_clip_recording() {
        let text = r#"{
            "header": {"format_version": 1, "params": {
                "timestep_hz": 120, "gravity": [0, -9.8, 0],
                "motors_enabled": true, "stance_enabled": true,
                "character_source": "x", "notes": ""
            }, "body_names": []},
            "frames": [],
            "events": []
        }"#;
        assert!(ClipRecording::from_json_str(text).is_err());
    }
}
