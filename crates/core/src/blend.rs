//! Bevy-free first-cut pose / clip blending.
//!
//! Interpolates two [`SkeletonPose`]s in local space (lerp translation and
//! scale, slerp rotation) and rebuilds world transforms. Weight 0 is pose A,
//! weight 1 is pose B. This is not a timeline seek and not a new authored
//! motion.

use crate::animation::AnimationClip;
use crate::math::Transform3;
use crate::pose::{max_world_translation_error, SkeletonPose};
use crate::skeleton::Skeleton;

/// Blend two skeleton poses by a weight in `[0, 1]`.
///
/// Locals are interpolated independently, then worlds are recomputed from
/// the blended locals. Missing trailing bones stay at rest.
pub fn blend_poses(
    skeleton: &Skeleton,
    pose_a: &SkeletonPose,
    pose_b: &SkeletonPose,
    weight: f32,
) -> SkeletonPose {
    let w = weight.clamp(0.0, 1.0);
    let n = pose_a
        .locals
        .len()
        .min(pose_b.locals.len())
        .min(skeleton.bones.len());
    let mut locals = skeleton.rest_locals();
    for i in 0..n {
        let a = pose_a.locals[i];
        let b = pose_b.locals[i];
        locals[i] = Transform3 {
            translation: a.translation.lerp(b.translation, w),
            rotation: a.rotation.normalize().slerp(b.rotation.normalize(), w),
            scale: a.scale.lerp(b.scale, w),
        };
    }
    SkeletonPose::from_locals(skeleton, locals)
}

/// Sample two clips at chosen times and blend the resulting poses.
pub fn blend_clip_samples(
    skeleton: &Skeleton,
    clip_a: &AnimationClip,
    time_a: f32,
    clip_b: &AnimationClip,
    time_b: f32,
    weight: f32,
) -> SkeletonPose {
    let a = clip_a.sample(skeleton, time_a);
    let b = clip_b.sample(skeleton, time_b);
    blend_poses(skeleton, &a, &b, weight)
}

/// First-cut blend weight in `[0, 1]`. `0` is pose A, `1` is pose B.
/// Official capture and live keys call [`set_weight`](Self::set_weight) /
/// [`step`](Self::step) on this type.
#[derive(Clone, Debug)]
pub struct PoseBlend {
    weight: f32,
}

impl Default for PoseBlend {
    fn default() -> Self {
        Self::new()
    }
}

impl PoseBlend {
    pub fn new() -> Self {
        Self { weight: 0.0 }
    }

    pub fn with_weight(weight: f32) -> Self {
        Self {
            weight: weight.clamp(0.0, 1.0),
        }
    }

    pub fn weight(&self) -> f32 {
        self.weight
    }

    pub fn set_weight(&mut self, weight: f32) {
        self.weight = weight.clamp(0.0, 1.0);
    }

    pub fn step(&mut self, delta: f32) {
        self.set_weight(self.weight + delta);
    }

    pub fn sample(
        &self,
        skeleton: &Skeleton,
        pose_a: &SkeletonPose,
        pose_b: &SkeletonPose,
    ) -> SkeletonPose {
        blend_poses(skeleton, pose_a, pose_b, self.weight)
    }
}

/// Convenience: world-translation difference between two poses (metres).
pub fn pose_translation_error(a: &SkeletonPose, b: &SkeletonPose) -> f32 {
    max_world_translation_error(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{author_arm_wave, ARM_WAVE_MID, ARM_WAVE_PEAK};
    use crate::math::{Quat, Transform3, Vec3};
    use crate::skeleton::{Bone, BoneId, Skeleton};

    fn chain_arm() -> Skeleton {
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

    fn hand_y(skeleton: &Skeleton, pose: &SkeletonPose) -> f32 {
        let h = skeleton.find_by_name("hand_l").unwrap();
        pose.worlds[h.id.index()].translation.y
    }

    #[test]
    fn blend_weight_0_is_pose_a_and_weight_1_is_pose_b() {
        let sk = chain_arm();
        let clip = author_arm_wave(&sk);
        let rest = clip.sample(&sk, 0.0);
        let peak = clip.sample(&sk, ARM_WAVE_PEAK);
        let a = blend_poses(&sk, &rest, &peak, 0.0);
        let b = blend_poses(&sk, &rest, &peak, 1.0);
        assert!(
            max_world_translation_error(&a, &rest) < 1e-5,
            "weight 0 must equal pose A, err={}",
            max_world_translation_error(&a, &rest)
        );
        assert!(
            max_world_translation_error(&b, &peak) < 1e-5,
            "weight 1 must equal pose B, err={}",
            max_world_translation_error(&b, &peak)
        );
    }

    #[test]
    fn mid_weight_is_between_rest_and_peak_and_is_not_a_clip_seek() {
        let sk = chain_arm();
        let clip = author_arm_wave(&sk);
        let rest = clip.sample(&sk, 0.0);
        let mid_clip = clip.sample(&sk, ARM_WAVE_MID);
        let peak = clip.sample(&sk, ARM_WAVE_PEAK);
        let mut blend = PoseBlend::new();
        blend.set_weight(0.5);
        let mid_blend = blend.sample(&sk, &rest, &peak);

        let rest_y = hand_y(&sk, &rest);
        let blend_y = hand_y(&sk, &mid_blend);
        let peak_y = hand_y(&sk, &peak);
        let clip_mid_y = hand_y(&sk, &mid_clip);

        assert!(
            peak_y > rest_y + 0.05,
            "fixture peak must raise the hand, rest={rest_y} peak={peak_y}"
        );
        assert!(
            blend_y > rest_y + 0.02 && blend_y < peak_y - 0.02,
            "mid-weight must be between A and B, rest={rest_y} blend={blend_y} peak={peak_y}"
        );
        // arm_wave mid (0.45s) is not a linear halfway between rest and peak
        // (key angles 0.85/0.50 vs a 0.5 slerp of 0 and 1.15/0.85). The mid
        // blend must not be the same pose as a timeline seek to 0.45 s.
        let err = max_world_translation_error(&mid_blend, &mid_clip);
        assert!(
            err > 0.01,
            "0.5 blend must differ from clip mid (seek 0.45s); err={err} blend_y={blend_y} clip_mid_y={clip_mid_y}"
        );

        // set_weight / step stay clamped.
        blend.set_weight(2.0);
        assert!((blend.weight() - 1.0).abs() < 1e-6);
        blend.set_weight(-1.0);
        assert!(blend.weight().abs() < 1e-6);
        blend.set_weight(0.2);
        blend.step(0.15);
        assert!((blend.weight() - 0.35).abs() < 1e-5);
    }

    #[test]
    fn blend_clip_samples_matches_pose_blend() {
        let sk = chain_arm();
        let clip = author_arm_wave(&sk);
        let from_clips = blend_clip_samples(&sk, &clip, 0.0, &clip, ARM_WAVE_PEAK, 0.5);
        let from_poses = blend_poses(
            &sk,
            &clip.sample(&sk, 0.0),
            &clip.sample(&sk, ARM_WAVE_PEAK),
            0.5,
        );
        assert!(max_world_translation_error(&from_clips, &from_poses) < 1e-5);
    }
}
