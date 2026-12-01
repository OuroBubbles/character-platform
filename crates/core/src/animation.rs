use serde::{Deserialize, Serialize};

use crate::math::{Quat, Transform3, Vec3};
use crate::pose::SkeletonPose;
use crate::skeleton::{BoneId, Skeleton};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnimationTrack {
    pub bone: BoneId,
    pub bone_name: String,
    /// Time in seconds, value pairs. Times must be non-decreasing.
    pub translations: Vec<(f32, Vec3)>,
    pub rotations: Vec<(f32, Quat)>,
    pub scales: Vec<(f32, Vec3)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub looping: bool,
    pub tracks: Vec<AnimationTrack>,
}

impl AnimationClip {
    pub fn sample(&self, skeleton: &Skeleton, time: f32) -> SkeletonPose {
        let t = if self.duration > 1e-6 {
            if self.looping {
                time.rem_euclid(self.duration)
            } else {
                time.clamp(0.0, self.duration)
            }
        } else {
            0.0
        };
        let mut locals = skeleton.rest_locals();
        for track in &self.tracks {
            let i = track.bone.index();
            if i >= locals.len() {
                continue;
            }
            if let Some(v) = sample_vec3(&track.translations, t) {
                locals[i].translation = v;
            }
            if let Some(v) = sample_quat(&track.rotations, t) {
                locals[i].rotation = v;
            }
            if let Some(v) = sample_vec3(&track.scales, t) {
                locals[i].scale = v;
            }
        }
        SkeletonPose::from_locals(skeleton, locals)
    }
}

fn sample_vec3(keys: &[(f32, Vec3)], t: f32) -> Option<Vec3> {
    if keys.is_empty() {
        return None;
    }
    if t <= keys[0].0 {
        return Some(keys[0].1);
    }
    if t >= keys[keys.len() - 1].0 {
        return Some(keys[keys.len() - 1].1);
    }
    for w in keys.windows(2) {
        if t >= w[0].0 && t <= w[1].0 {
            let u = if w[1].0 > w[0].0 {
                (t - w[0].0) / (w[1].0 - w[0].0)
            } else {
                0.0
            };
            return Some(w[0].1.lerp(w[1].1, u));
        }
    }
    Some(keys[keys.len() - 1].1)
}

fn sample_quat(keys: &[(f32, Quat)], t: f32) -> Option<Quat> {
    if keys.is_empty() {
        return None;
    }
    if t <= keys[0].0 {
        return Some(keys[0].1.normalize());
    }
    if t >= keys[keys.len() - 1].0 {
        return Some(keys[keys.len() - 1].1.normalize());
    }
    for w in keys.windows(2) {
        if t >= w[0].0 && t <= w[1].0 {
            let u = if w[1].0 > w[0].0 {
                (t - w[0].0) / (w[1].0 - w[0].0)
            } else {
                0.0
            };
            return Some(w[0].1.normalize().slerp(w[1].1.normalize(), u));
        }
    }
    Some(keys[keys.len() - 1].1.normalize())
}


/// Authored `arm_wave` key times (seconds). Mid is the first raise key; peak
/// is the accepted extremum used by the Vita / MPFB2 import tests (t = 0.9).
pub const ARM_WAVE_MID: f32 = 0.45;
pub const ARM_WAVE_PEAK: f32 = 0.90;
/// Peak time of [`author_left_arm_push`].
pub const LEFT_ARM_PUSH_PEAK: f32 = 0.80;

/// Bevy-free kinematic clip player: play, pause, seek, and tick. Sample a
/// [`SkeletonPose`] from the current time. Used by the live view window and
/// by official injected capture — not a render-only helper.
#[derive(Clone, Debug)]
pub struct ClipPlayer {
    pub clip: AnimationClip,
    pub time: f32,
    pub playing: bool,
    pub speed: f32,
}

impl ClipPlayer {
    pub fn new(clip: AnimationClip) -> Self {
        Self {
            clip,
            time: 0.0,
            playing: false,
            speed: 1.0,
        }
    }

    pub fn play(&mut self) {
        self.playing = true;
        if !self.clip.looping && self.time >= self.clip.duration {
            self.time = 0.0;
        }
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.time = 0.0;
    }

    pub fn seek(&mut self, time: f32) {
        self.time = if self.clip.looping && self.clip.duration > 1e-6 {
            time.rem_euclid(self.clip.duration)
        } else {
            time.clamp(0.0, self.clip.duration.max(0.0))
        };
    }

    /// Jump to a named sample time on this clip (`rest` / `start`, `mid`,
    /// `peak`, `end`). `mid` and `peak` are defined for the authored
    /// `arm_wave` clip.
    pub fn seek_mark(&mut self, mark: &str) -> bool {
        let t = match (mark, self.clip.name.as_str()) {
            ("rest" | "start", _) => 0.0,
            ("end", _) => self.clip.duration,
            ("mid", "arm_wave") => ARM_WAVE_MID,
            ("peak", "arm_wave") => ARM_WAVE_PEAK,
            _ => return false,
        };
        self.seek(t);
        true
    }

    /// Advance the playhead when `playing`. Same function the live window
    /// calls with wall-clock `dt` and the official capture script can call
    /// with a fixed step.
    pub fn tick(&mut self, dt: f32) {
        if !self.playing {
            return;
        }
        let next = self.time + dt * self.speed;
        if self.clip.looping && self.clip.duration > 1e-6 {
            self.time = next.rem_euclid(self.clip.duration);
        } else if next >= self.clip.duration {
            self.time = self.clip.duration;
            self.playing = false;
        } else {
            self.time = next.max(0.0);
        }
    }

    pub fn sample(&self, skeleton: &Skeleton) -> SkeletonPose {
        self.clip.sample(skeleton, self.time)
    }
}

/// Constant rest-pose clip so a model with no glTF animations can still "play".
pub fn author_rest_clip(skeleton: &Skeleton) -> AnimationClip {
    let tracks = skeleton
        .bones
        .iter()
        .map(|b| AnimationTrack {
            bone: b.id,
            bone_name: b.name.clone(),
            translations: vec![(0.0, b.rest_local.translation)],
            rotations: vec![(0.0, b.rest_local.rotation)],
            scales: vec![(0.0, b.rest_local.scale)],
        })
        .collect();
    AnimationClip {
        name: "rest".into(),
        duration: 1.0,
        looping: true,
        tracks,
    }
}

/// Simple authored left-arm wave, written in the engine-agnostic clip model.
/// The MPFB2 sample has no embedded animation, and we do not use Mixamo.
pub fn author_arm_wave(skeleton: &Skeleton) -> AnimationClip {
    let upper = skeleton
        .find_by_name("upperarm_l")
        .expect("upperarm_l required to author arm_wave");
    let lower = skeleton
        .find_by_name("lowerarm_l")
        .expect("lowerarm_l required to author arm_wave");

    let worlds = skeleton.rest_world();
    let parent_of = |bone_id: BoneId| -> Transform3 {
        let bone = skeleton.bone(bone_id).unwrap();
        match bone.parent {
            Some(p) => worlds[p.index()],
            None => Transform3::IDENTITY,
        }
    };

    // Raise the left arm in world space and bend the elbow. +Z lifts the
    // MPFB2 rest pose; a T-pose along -X (Vita) would go *down* around +Z,
    // so pick the sign that increases left-hand height.
    let hand_rest = skeleton
        .find_by_name("hand_l")
        .map(|h| worlds[h.id.index()].translation)
        .unwrap_or(worlds[upper.id.index()].translation);
    let raise_axis = {
        let q = Quat::from_axis_angle(Vec3::Z, 0.3);
        let rel = hand_rest - worlds[upper.id.index()].translation;
        let raised = worlds[upper.id.index()].translation + q * rel;
        if raised.y >= hand_rest.y {
            Vec3::Z
        } else {
            -Vec3::Z
        }
    };

    // Raise the left arm around `raise_axis` (side raise) and bend the elbow a little.
    let key_angles: [(f32, f32, f32); 5] = [
        (0.0, 0.0, 0.0),
        (0.45, 0.85, 0.50),
        (0.90, 1.15, 0.85),
        (1.35, 0.70, 0.40),
        (2.00, 0.0, 0.0),
    ];

    let mut upper_rots = Vec::new();
    let mut lower_rots = Vec::new();
    for (t, raise, bend) in key_angles {
        let upper_world =
            Transform3::from_translation_rotation(Vec3::ZERO, Quat::from_axis_angle(raise_axis, raise))
                .mul_transform(worlds[upper.id.index()]);
        // Re-apply translation; we only authored rotation.
        let upper_world = Transform3::from_translation_rotation(
            worlds[upper.id.index()].translation,
            upper_world.rotation,
        );
        let upper_local = parent_of(upper.id).inverse().mul_transform(upper_world);
        upper_rots.push((t, upper_local.rotation.normalize()));

        // Elbow bend around the rest plane normal, applied in world then converted.
        let shoulder = worlds[upper.id.index()].translation;
        let elbow = worlds[lower.id.index()].translation;
        let hand = skeleton
            .find_by_name("hand_l")
            .map(|h| worlds[h.id.index()].translation)
            .unwrap_or(elbow + Vec3::X * 0.2);
        let axis = (elbow - shoulder)
            .cross(hand - elbow)
            .normalize_or(Vec3::Z);
        let lower_world_rot =
            Quat::from_axis_angle(axis, bend) * worlds[lower.id.index()].rotation;
        let lower_world = Transform3::from_translation_rotation(
            worlds[lower.id.index()].translation,
            lower_world_rot,
        );
        // Parent of lower is upper; use the posed upper world at this key so the
        // local elbow rotation stays a true local clip value.
        let posed_upper_world = upper_world;
        let lower_local = posed_upper_world.inverse().mul_transform(lower_world);
        lower_rots.push((t, lower_local.rotation.normalize()));
    }

    AnimationClip {
        name: "arm_wave".into(),
        duration: 2.0,
        looping: true,
        tracks: vec![
            AnimationTrack {
                bone: upper.id,
                bone_name: upper.name.clone(),
                translations: vec![],
                rotations: upper_rots,
                scales: vec![],
            },
            AnimationTrack {
                bone: lower.id,
                bone_name: lower.name.clone(),
                translations: vec![],
                rotations: lower_rots,
                scales: vec![],
            },
        ],
    }
}


/// First-cut left-arm forward reach used by the Stage 4 prop-contact demo.
///
/// The clip only authors `upperarm_l` / `lowerarm_l` rotations (same pattern
/// as [`author_arm_wave`]). It is a PD target, not a teleport and not a morph.
pub fn author_left_arm_push(skeleton: &Skeleton) -> AnimationClip {
    let upper = skeleton
        .find_by_name("upperarm_l")
        .expect("upperarm_l required to author left_arm_push");
    let lower = skeleton
        .find_by_name("lowerarm_l")
        .expect("lowerarm_l required to author left_arm_push");

    let worlds = skeleton.rest_world();
    let parent_of = |bone_id: BoneId| -> Transform3 {
        let bone = skeleton.bone(bone_id).unwrap();
        match bone.parent {
            Some(p) => worlds[p.index()],
            None => Transform3::IDENTITY,
        }
    };

    let hand_rest = skeleton
        .find_by_name("hand_l")
        .map(|h| worlds[h.id.index()].translation)
        .unwrap_or(worlds[upper.id.index()].translation);
    let shoulder = worlds[upper.id.index()].translation;
    let rel = hand_rest - shoulder;
    // Pick the yaw sign that carries the left hand toward +Z (MPFB2 front).
    let tried = shoulder + Quat::from_axis_angle(Vec3::Y, -0.4) * rel;
    let yaw_sign = if tried.z >= hand_rest.z { -1.0 } else { 1.0 };

    // (time, yaw radians, elbow bend). Hold the reach at the end so a
    // contact still can be read after the crate has started to move.
    let key_angles: [(f32, f32, f32); 4] = [
        (0.0, 0.0, 0.0),
        (0.40, 0.80, 0.25),
        (LEFT_ARM_PUSH_PEAK, 1.45, 0.35),
        (1.40, 1.45, 0.35),
    ];

    let mut upper_rots = Vec::new();
    let mut lower_rots = Vec::new();
    for (t, yaw, bend) in key_angles {
        let upper_world_rot =
            Quat::from_axis_angle(Vec3::Y, yaw_sign * yaw) * worlds[upper.id.index()].rotation;
        let upper_world = Transform3::from_translation_rotation(shoulder, upper_world_rot);
        let upper_local = parent_of(upper.id).inverse().mul_transform(upper_world);
        upper_rots.push((t, upper_local.rotation.normalize()));

        let elbow = worlds[lower.id.index()].translation;
        let axis = (elbow - shoulder)
            .cross(hand_rest - elbow)
            .normalize_or(Vec3::Z);
        let lower_world_rot =
            Quat::from_axis_angle(axis, bend) * worlds[lower.id.index()].rotation;
        let lower_world = Transform3::from_translation_rotation(elbow, lower_world_rot);
        let lower_local = upper_world.inverse().mul_transform(lower_world);
        lower_rots.push((t, lower_local.rotation.normalize()));
    }

    AnimationClip {
        name: "left_arm_push".into(),
        duration: 1.40,
        looping: false,
        tracks: vec![
            AnimationTrack {
                bone: upper.id,
                bone_name: upper.name.clone(),
                translations: vec![],
                rotations: upper_rots,
                scales: vec![],
            },
            AnimationTrack {
                bone: lower.id,
                bone_name: lower.name.clone(),
                translations: vec![],
                rotations: lower_rots,
                scales: vec![],
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{Bone, BoneId};

    #[test]
    fn rest_clip_matches_rest_pose() {
        let skel = Skeleton {
            bones: vec![Bone {
                id: BoneId(0),
                name: "root".into(),
                parent: None,
                rest_local: Transform3::from_translation(Vec3::Y),
            }],
            ..Default::default()
        };
        let clip = author_rest_clip(&skel);
        let pose = clip.sample(&skel, 0.3);
        assert!((pose.worlds[0].translation - Vec3::Y).length() < 1e-6);
    }

    #[test]
    fn clip_player_play_pause_seek_and_tick() {
        let skel = Skeleton {
            bones: vec![Bone {
                id: BoneId(0),
                name: "root".into(),
                parent: None,
                rest_local: Transform3::from_translation(Vec3::Y),
            }],
            ..Default::default()
        };
        let mut player = ClipPlayer::new(author_rest_clip(&skel));
        assert!(!player.playing);
        assert_eq!(player.time, 0.0);
        player.play();
        player.tick(0.3);
        assert!((player.time - 0.3).abs() < 1e-6);
        player.pause();
        player.tick(1.0);
        assert!((player.time - 0.3).abs() < 1e-6, "paused tick must not advance");
        player.seek(0.8);
        assert!((player.time - 0.8).abs() < 1e-6);
        assert!(player.seek_mark("rest"));
        assert_eq!(player.time, 0.0);
        // looping rest clip wraps
        player.play();
        player.tick(2.5);
        assert!(player.time >= 0.0 && player.time < player.clip.duration + 1e-5);
        let pose = player.sample(&skel);
        assert!((pose.worlds[0].translation - Vec3::Y).length() < 1e-6);
    }

    #[test]
    fn arm_wave_marks_are_the_authored_keys() {
        // Marks exist even before a real humanoid is loaded.
        let clip = AnimationClip {
            name: "arm_wave".into(),
            duration: 2.0,
            looping: true,
            tracks: vec![],
        };
        let mut player = ClipPlayer::new(clip);
        assert!(player.seek_mark("mid"));
        assert!((player.time - ARM_WAVE_MID).abs() < 1e-6);
        assert!(player.seek_mark("peak"));
        assert!((player.time - ARM_WAVE_PEAK).abs() < 1e-6);
        assert!(!player.seek_mark("no-such-mark"));
    }
}
