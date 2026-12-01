//! Simulation recording format (engine-agnostic).
//!
//! A physics [`Recording`] stores body state, control targets, constraints,
//! and interaction events. A kinematic [`ClipRecording`] (`kind: "clip"`)
//! stores an authored single-character clip take. A kinematic
//! [`StageRecording`] (`kind: "stage-clip"`) stores a multi-character stage
//! take (placements plus each figure's sampled pose). No Rapier, no Bevy.

use std::path::Path;

use character_core::math::Vec3;
use character_core::physics::PhysicsDefinition;
use character_core::pose::{BodyState, PoseBuffer};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod clip;
pub mod stage;

pub use clip::{ClipRecording, ClipRecordingSample, CLIP_RECORDING_KIND, CLIP_RECORDING_SCHEMA_VERSION};
pub use stage::{
    is_accepted_clip_recording_path, StageFigureSample, StageRecording, StageRecordingSample,
    STAGE_RECORDING_KIND, STAGE_RECORDING_SCHEMA_VERSION,
};

pub const RECORDING_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum RecordingError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Message(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum InteractionEventKind {
    GrabStart {
        body: String,
        local_anchor: Vec3,
        target_world: Vec3,
    },
    GrabMove {
        target_world: Vec3,
    },
    GrabEnd,
    /// Kinematic soft-tissue probe (Rapier prototype). The body is never teleported.
    ProbeStart {
        target_world: Vec3,
    },
    ProbeMove {
        target_world: Vec3,
    },
    ProbeEnd,
    MotorsEnabled {
        enabled: bool,
    },
    StanceEnabled {
        enabled: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InteractionEvent {
    pub step: u64,
    pub time: f32,
    pub kind: InteractionEventKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlTargetRecord {
    pub body: String,
    pub rotation: [f32; 4],
    pub translation: Option<[f32; 3]>,
    /// World-space target angular velocity, if the clip player provided it.
    #[serde(default)]
    pub angvel: Option<[f32; 3]>,
    /// World-space target angular acceleration, if provided.
    #[serde(default)]
    pub angacc: Option<[f32; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrabConstraintState {
    pub body: String,
    pub local_anchor: [f32; 3],
    pub target_world: [f32; 3],
    /// Spring parameters; the wrist body is never teleported.
    pub stiffness: f32,
    pub damping: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordingFrame {
    pub step: u64,
    pub time: f32,
    pub bodies: Vec<BodyState>,
    pub control_targets: Vec<ControlTargetRecord>,
    pub grab: Option<GrabConstraintState>,
    /// Soft-lattice particle world positions, if a region was attached.
    #[serde(default)]
    pub soft_particles: Vec<[f32; 3]>,
    #[serde(default)]
    pub probe: Option<[f32; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordingParams {
    pub timestep_hz: u32,
    pub gravity: [f32; 3],
    pub motors_enabled: bool,
    pub stance_enabled: bool,
    pub character_source: String,
    pub notes: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordingHeader {
    pub format_version: u32,
    pub params: RecordingParams,
    pub body_names: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recording {
    pub header: RecordingHeader,
    pub frames: Vec<RecordingFrame>,
    pub events: Vec<InteractionEvent>,
}

impl Recording {
    pub fn new(def: &PhysicsDefinition, params: RecordingParams) -> Self {
        Self {
            header: RecordingHeader {
                format_version: RECORDING_FORMAT_VERSION,
                params,
                body_names: def.bodies.iter().map(|b| b.name.clone()).collect(),
            },
            frames: Vec::with_capacity(2048),
            events: Vec::with_capacity(256),
        }
    }

    pub fn push_frame(&mut self, frame: RecordingFrame) {
        self.frames.push(frame);
    }

    pub fn push_event(&mut self, event: InteractionEvent) {
        self.events.push(event);
    }

    pub fn events_at(&self, step: u64) -> impl Iterator<Item = &InteractionEvent> {
        self.events.iter().filter(move |e| e.step == step)
    }

    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), RecordingError> {
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, RecordingError> {
        let json = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&json)?)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodyError {
    pub name: String,
    pub position_error: f32,
    pub rotation_error_rad: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReplayCompare {
    pub frames_compared: usize,
    pub max_position_error: f32,
    pub mean_position_error: f32,
    pub max_rotation_error_rad: f32,
    pub mean_rotation_error_rad: f32,
    pub worst_bodies: Vec<BodyError>,
}

/// Compare two pose buffers body-by-body. Names must match.
pub fn compare_poses(live: &PoseBuffer, replay: &PoseBuffer) -> Vec<BodyError> {
    let mut out = Vec::new();
    for a in &live.bodies {
        let Some(b) = replay.find(&a.name) else {
            continue;
        };
        let position_error = (a.translation - b.translation).length();
        let mut q = (a.rotation.normalize().inverse() * b.rotation.normalize()).normalize();
        if q.w < 0.0 {
            q = -q;
        }
        let rotation_error_rad = 2.0 * q.w.clamp(-1.0, 1.0).acos();
        out.push(BodyError {
            name: a.name.clone(),
            position_error,
            rotation_error_rad,
        });
    }
    out
}

pub fn summarize_comparison(per_frame: &[Vec<BodyError>]) -> ReplayCompare {
    let mut max_p = 0.0f32;
    let mut max_r = 0.0f32;
    let mut sum_p = 0.0f32;
    let mut sum_r = 0.0f32;
    let mut n = 0usize;
    let mut last: Vec<BodyError> = vec![];
    for frame in per_frame {
        for e in frame {
            max_p = max_p.max(e.position_error);
            max_r = max_r.max(e.rotation_error_rad);
            sum_p += e.position_error;
            sum_r += e.rotation_error_rad;
            n += 1;
        }
        last = frame.clone();
    }
    last.sort_by(|a, b| b.position_error.total_cmp(&a.position_error));
    last.truncate(8);
    ReplayCompare {
        frames_compared: per_frame.len(),
        max_position_error: max_p,
        mean_position_error: if n == 0 { 0.0 } else { sum_p / n as f32 },
        max_rotation_error_rad: max_r,
        mean_rotation_error_rad: if n == 0 { 0.0 } else { sum_r / n as f32 },
        worst_bodies: last,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use character_core::math::Quat;

    #[test]
    fn identical_poses_have_zero_error() {
        let pose = PoseBuffer {
            bodies: vec![BodyState {
                name: "hand_l".into(),
                translation: Vec3::Y,
                rotation: Quat::IDENTITY,
                linvel: Vec3::ZERO,
                angvel: Vec3::ZERO,
            }],
        };
        let err = compare_poses(&pose, &pose);
        assert_eq!(err.len(), 1);
        assert!(err[0].position_error < 1e-7);
        assert!(err[0].rotation_error_rad < 1e-6);
    }
}
