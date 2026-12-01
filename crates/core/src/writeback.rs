//! Bevy-free one-way animation writeback document.
//!
//! Serializes an already-authored [`AnimationClip`] (the accepted `arm_wave`,
//! not a new motion) so an external headless Blender script can bake it as an
//! Action on a *new* derived `.blend` / `.glb`. The retained source `.blend`
//! is never overwritten.

use serde::{Deserialize, Serialize};

use crate::animation::{AnimationClip, ARM_WAVE_MID, ARM_WAVE_PEAK};
use crate::math::{Quat, Vec3};
use crate::pose::SkeletonPose;
use crate::skeleton::Skeleton;

/// Default bake rate for the written-back Action / glTF sampler.
pub const WRITEBACK_FPS: u32 = 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackDocument {
    pub clip: String,
    pub duration: f32,
    pub looping: bool,
    pub fps: u32,
    pub mid_time: f32,
    pub peak_time: f32,
    /// World translations in this document are glTF Y-up (same as the imported
    /// skeleton). Blender Z-up is recovered by `(x, -z, y)`.
    pub coordinate_space: String,
    pub bones: Vec<WritebackBoneRest>,
    /// Local-space keys from the clip tracks (full locals, not rest-relative).
    pub tracks: Vec<WritebackTrack>,
    /// Dense world samples used to set Blender pose bones so mid/peak hand
    /// height matches the accepted raise.
    pub frames: Vec<WritebackFrame>,
    pub expected: WritebackExpected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackBoneRest {
    pub name: String,
    pub parent: Option<String>,
    pub rest_local_translation: [f32; 3],
    pub rest_local_rotation: [f32; 4],
    pub rest_local_scale: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackTrack {
    pub name: String,
    pub translations: Vec<WritebackVec3Key>,
    pub rotations: Vec<WritebackQuatKey>,
    pub scales: Vec<WritebackVec3Key>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackVec3Key {
    pub t: f32,
    pub value: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackQuatKey {
    pub t: f32,
    pub value: [f32; 4],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackFrame {
    pub t: f32,
    pub label: String,
    pub worlds: Vec<WritebackWorld>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackWorld {
    pub name: String,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WritebackExpected {
    pub hand_l_rest_y: f32,
    pub hand_l_mid_y: f32,
    pub hand_l_peak_y: f32,
    pub hand_l_peak_dy: f32,
}

fn vec3_arr(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn quat_arr(q: Quat) -> [f32; 4] {
    let q = q.normalize();
    [q.x, q.y, q.z, q.w]
}

fn pose_worlds(skeleton: &Skeleton, pose: &SkeletonPose) -> Vec<WritebackWorld> {
    skeleton
        .bones
        .iter()
        .map(|b| {
            let w = pose.worlds[b.id.index()];
            WritebackWorld {
                name: b.name.clone(),
                translation: vec3_arr(w.translation),
                rotation: quat_arr(w.rotation),
            }
        })
        .collect()
}

fn label_for(t: f32, mid: f32, peak: f32) -> String {
    if (t - 0.0).abs() < 1e-5 {
        "rest".into()
    } else if (t - mid).abs() < 1e-5 {
        "mid".into()
    } else if (t - peak).abs() < 1e-5 {
        "peak".into()
    } else {
        String::new()
    }
}

/// Build a writeback document from an already-authored (or imported) clip.
///
/// Times include a dense `fps` grid plus the clip's own key times and the
/// accepted mid / peak marks so Blender can hit those frames exactly.
pub fn writeback_document(skeleton: &Skeleton, clip: &AnimationClip, fps: u32) -> WritebackDocument {
    let fps = fps.max(1);
    let mid = if clip.name == "arm_wave" {
        ARM_WAVE_MID
    } else {
        (clip.duration * 0.25).clamp(0.0, clip.duration.max(0.0))
    };
    let peak = if clip.name == "arm_wave" {
        ARM_WAVE_PEAK
    } else {
        (clip.duration * 0.5).clamp(0.0, clip.duration.max(0.0))
    };

    let bones = skeleton
        .bones
        .iter()
        .map(|b| WritebackBoneRest {
            name: b.name.clone(),
            parent: b
                .parent
                .and_then(|p| skeleton.bone(p).map(|pb| pb.name.clone())),
            rest_local_translation: vec3_arr(b.rest_local.translation),
            rest_local_rotation: quat_arr(b.rest_local.rotation),
            rest_local_scale: vec3_arr(b.rest_local.scale),
        })
        .collect();

    let tracks = clip
        .tracks
        .iter()
        .map(|tr| WritebackTrack {
            name: tr.bone_name.clone(),
            translations: tr
                .translations
                .iter()
                .map(|(t, v)| WritebackVec3Key {
                    t: *t,
                    value: vec3_arr(*v),
                })
                .collect(),
            rotations: tr
                .rotations
                .iter()
                .map(|(t, q)| WritebackQuatKey {
                    t: *t,
                    value: quat_arr(*q),
                })
                .collect(),
            scales: tr
                .scales
                .iter()
                .map(|(t, v)| WritebackVec3Key {
                    t: *t,
                    value: vec3_arr(*v),
                })
                .collect(),
        })
        .collect();

    let mut times: Vec<f32> = Vec::new();
    times.push(0.0);
    times.push(mid);
    times.push(peak);
    times.push(clip.duration.max(0.0));
    for tr in &clip.tracks {
        for (t, _) in tr
            .translations
            .iter()
            .chain(tr.scales.iter())
        {
            times.push(*t);
        }
        for (t, _) in &tr.rotations {
            times.push(*t);
        }
    }
    if clip.duration > 0.0 {
        let step = 1.0 / fps as f32;
        let n = (clip.duration * fps as f32).round() as u32;
        for i in 0..=n {
            times.push(i as f32 * step);
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-5);

    let frames = times
        .iter()
        .map(|&t| {
            let pose = clip.sample(skeleton, t);
            WritebackFrame {
                t,
                label: label_for(t, mid, peak),
                worlds: pose_worlds(skeleton, &pose),
            }
        })
        .collect();

    let rest = clip.sample(skeleton, 0.0);
    let mid_pose = clip.sample(skeleton, mid);
    let peak_pose = clip.sample(skeleton, peak);
    let hand_y = |pose: &SkeletonPose| {
        skeleton
            .find_by_name("hand_l")
            .map(|h| pose.worlds[h.id.index()].translation.y)
            .unwrap_or(0.0)
    };
    let rest_y = hand_y(&rest);
    let mid_y = hand_y(&mid_pose);
    let peak_y = hand_y(&peak_pose);

    WritebackDocument {
        clip: clip.name.clone(),
        duration: clip.duration,
        looping: clip.looping,
        fps,
        mid_time: mid,
        peak_time: peak,
        coordinate_space: "gltf_yup".into(),
        bones,
        tracks,
        frames,
        expected: WritebackExpected {
            hand_l_rest_y: rest_y,
            hand_l_mid_y: mid_y,
            hand_l_peak_y: peak_y,
            hand_l_peak_dy: peak_y - rest_y,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::author_arm_wave;
    use crate::math::Transform3;
    use crate::skeleton::{Bone, BoneId, Skeleton};

    fn chain_arm() -> Skeleton {
        // A tiny left-arm chain in Y-up so the authored raise can run.
        let bones = vec![
            Bone {
                id: BoneId(0),
                name: "root".into(),
                parent: None,
                rest_local: Transform3::from_translation_rotation(Vec3::ZERO, Quat::IDENTITY),
            },
            Bone {
                id: BoneId(1),
                name: "upperarm_l".into(),
                parent: Some(BoneId(0)),
                rest_local: Transform3::from_translation_rotation(
                    Vec3::new(0.16, 1.28, 0.02),
                    Quat::IDENTITY,
                ),
            },
            Bone {
                id: BoneId(2),
                name: "lowerarm_l".into(),
                parent: Some(BoneId(1)),
                rest_local: Transform3::from_translation_rotation(
                    Vec3::new(0.16, -0.17, 0.0),
                    Quat::IDENTITY,
                ),
            },
            Bone {
                id: BoneId(3),
                name: "hand_l".into(),
                parent: Some(BoneId(2)),
                rest_local: Transform3::from_translation_rotation(
                    Vec3::new(0.11, -0.12, 0.14),
                    Quat::IDENTITY,
                ),
            },
        ];
        Skeleton {
            bones,
            inverse_bind: vec![crate::math::Mat4::IDENTITY; 4],
            aliases: Default::default(),
        }
    }

    #[test]
    fn writeback_document_keeps_accepted_arm_wave_marks() {
        let sk = chain_arm();
        let clip = author_arm_wave(&sk);
        let doc = writeback_document(&sk, &clip, WRITEBACK_FPS);
        assert_eq!(doc.clip, "arm_wave");
        assert!((doc.duration - 2.0).abs() < 1e-5);
        assert_eq!(doc.fps, 60);
        assert!((doc.mid_time - ARM_WAVE_MID).abs() < 1e-6);
        assert!((doc.peak_time - ARM_WAVE_PEAK).abs() < 1e-6);
        assert_eq!(doc.coordinate_space, "gltf_yup");
        let names: Vec<_> = doc.tracks.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"upperarm_l"));
        assert!(names.contains(&"lowerarm_l"));
        assert!(doc.bones.iter().any(|b| b.name == "hand_l"));
        let mid = doc
            .frames
            .iter()
            .find(|f| f.label == "mid")
            .expect("mid frame");
        let peak = doc
            .frames
            .iter()
            .find(|f| f.label == "peak")
            .expect("peak frame");
        assert!((mid.t - ARM_WAVE_MID).abs() < 1e-5);
        assert!((peak.t - ARM_WAVE_PEAK).abs() < 1e-5);
        assert!(
            doc.expected.hand_l_peak_dy > 0.05,
            "dummy chain must still raise, dy={}",
            doc.expected.hand_l_peak_dy
        );
        assert!(
            doc.expected.hand_l_peak_y > doc.expected.hand_l_mid_y
                && doc.expected.hand_l_mid_y > doc.expected.hand_l_rest_y,
            "raise must be monotonic rest < mid < peak"
        );
        // Dense bake includes t=0, mid, peak, and t=2.
        assert!(doc.frames.len() >= 120);
    }
}
