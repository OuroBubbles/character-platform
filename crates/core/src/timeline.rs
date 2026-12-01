//! Bevy-free first-cut timeline / playhead.
//!
//! Wraps a [`ClipPlayer`] with named marks and seek/scrub that set the
//! playhead (and therefore the sampled pose) immediately. This is not a
//! nonlinear editor: one clip, one playhead, no blending or trimming.

use crate::animation::{AnimationClip, ClipPlayer, ARM_WAVE_MID, ARM_WAVE_PEAK};
use crate::pose::SkeletonPose;
use crate::skeleton::Skeleton;

/// A named time on a timeline (rest / mid / peak / end).
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineMark {
    pub name: String,
    pub time: f32,
}

/// First-cut timeline: current time, duration, playing/paused, seek, and
/// scrub. Drives a [`ClipPlayer`] so the visible pose follows the playhead
/// on the same sample path the live keys use.
#[derive(Clone, Debug)]
pub struct Timeline {
    player: ClipPlayer,
    marks: Vec<TimelineMark>,
}

impl Timeline {
    pub fn from_clip(clip: AnimationClip) -> Self {
        let marks = default_marks_for(&clip);
        let mut player = ClipPlayer::new(clip);
        player.stop();
        Self { player, marks }
    }

    pub fn clip_name(&self) -> &str {
        &self.player.clip.name
    }

    pub fn duration(&self) -> f32 {
        self.player.clip.duration
    }

    pub fn time(&self) -> f32 {
        self.player.time
    }

    pub fn playing(&self) -> bool {
        self.player.playing
    }

    pub fn marks(&self) -> &[TimelineMark] {
        &self.marks
    }

    /// Playhead as a 0..1 fraction of duration (0 if duration is 0).
    pub fn progress(&self) -> f32 {
        let d = self.duration();
        if d > 1e-6 {
            (self.time() / d).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn play(&mut self) {
        self.player.play();
    }

    pub fn pause(&mut self) {
        self.player.pause();
    }

    pub fn toggle(&mut self) {
        self.player.toggle();
    }

    pub fn stop(&mut self) {
        self.player.stop();
    }

    /// Set the playhead. The next [`sample`](Self::sample) uses this time
    /// immediately; this does not wait for playback to reach the time.
    pub fn seek(&mut self, time: f32) {
        self.player.seek(time);
    }

    /// Seek and pause, so a scrub / official capture hold the chosen pose.
    pub fn scrub(&mut self, time: f32) {
        self.player.seek(time);
        self.player.pause();
    }

    /// Scrub to `fraction * duration`, then pause.
    pub fn scrub_fraction(&mut self, fraction: f32) {
        let t = fraction.clamp(0.0, 1.0) * self.duration();
        self.scrub(t);
    }

    /// Step the playhead by `dt` seconds and pause (left/right key scrub).
    pub fn step(&mut self, dt: f32) {
        let next = (self.time() + dt).clamp(0.0, self.duration().max(0.0));
        self.scrub(next);
    }

    /// Seek a named mark (`rest` / `start`, `mid`, `peak`, `end`) and pause.
    /// Returns false if the mark is not on this timeline.
    pub fn seek_mark(&mut self, mark: &str) -> bool {
        let Some(t) = self
            .marks
            .iter()
            .find(|m| m.name == mark)
            .map(|m| m.time)
        else {
            return false;
        };
        self.scrub(t);
        true
    }

    /// Advance the playhead when playing. Same `dt` path the live window uses.
    pub fn tick(&mut self, dt: f32) {
        self.player.tick(dt);
    }

    pub fn sample(&self, skeleton: &Skeleton) -> SkeletonPose {
        self.player.sample(skeleton)
    }

    /// The name of the nearest mark within 1/60 s, if any.
    pub fn nearest_mark(&self) -> Option<&TimelineMark> {
        let t = self.time();
        self.marks
            .iter()
            .filter(|m| (m.time - t).abs() <= 1.0 / 60.0)
            .min_by(|a, b| {
                (a.time - t)
                    .abs()
                    .partial_cmp(&(b.time - t).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }
}

/// Default marks: `rest`/`start` at 0, `end` at duration, plus `mid`/`peak`
/// for the accepted `arm_wave` clip.
pub fn default_marks_for(clip: &AnimationClip) -> Vec<TimelineMark> {
    let mut marks = vec![
        TimelineMark {
            name: "rest".into(),
            time: 0.0,
        },
        TimelineMark {
            name: "start".into(),
            time: 0.0,
        },
        TimelineMark {
            name: "end".into(),
            time: clip.duration.max(0.0),
        },
    ];
    if clip.name == "arm_wave" {
        marks.push(TimelineMark {
            name: "mid".into(),
            time: ARM_WAVE_MID,
        });
        marks.push(TimelineMark {
            name: "peak".into(),
            time: ARM_WAVE_PEAK,
        });
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::author_arm_wave;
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

    #[test]
    fn timeline_seek_sets_time_immediately_and_pauses() {
        let sk = chain_arm();
        let clip = author_arm_wave(&sk);
        let mut tl = Timeline::from_clip(clip);
        assert!(!tl.playing());
        assert!((tl.time() - 0.0).abs() < 1e-6);
        assert!((tl.duration() - 2.0).abs() < 1e-5);

        tl.play();
        assert!(tl.playing());
        tl.tick(0.10);
        assert!((tl.time() - 0.10).abs() < 1e-5);

        // Seek/scrub must land on the time at once, not wait for playback.
        assert!(tl.seek_mark("peak"));
        assert!(!tl.playing());
        assert!((tl.time() - ARM_WAVE_PEAK).abs() < 1e-6);
        let peak = tl.sample(&sk);
        let hand = sk.find_by_name("hand_l").unwrap();
        let rest_y = crate::pose::SkeletonPose::rest(&sk).worlds[hand.id.index()].translation.y;
        let peak_y = peak.worlds[hand.id.index()].translation.y;
        assert!(
            peak_y > rest_y + 0.05,
            "seek to peak must raise the hand immediately, rest={rest_y} peak={peak_y}"
        );

        assert!(tl.seek_mark("mid"));
        assert!((tl.time() - ARM_WAVE_MID).abs() < 1e-6);
        let mid_y = tl.sample(&sk).worlds[hand.id.index()].translation.y;
        assert!(mid_y > rest_y && mid_y < peak_y);

        assert!(tl.seek_mark("rest"));
        assert!((tl.time() - 0.0).abs() < 1e-6);

        tl.scrub_fraction(0.5);
        assert!(!tl.playing());
        assert!((tl.time() - 1.0).abs() < 1e-5);

        let before = tl.time();
        tl.step(0.05);
        assert!((tl.time() - (before + 0.05)).abs() < 1e-5);
        assert!(!tl.playing());

        // tick does nothing while paused
        let held = tl.time();
        tl.tick(0.25);
        assert!((tl.time() - held).abs() < 1e-6);
    }

    #[test]
    fn timeline_arm_wave_marks_include_mid_and_peak() {
        let sk = chain_arm();
        let clip = author_arm_wave(&sk);
        let marks = default_marks_for(&clip);
        let names: Vec<_> = marks.iter().map(|m| m.name.as_str()).collect();
        assert!(names.contains(&"rest"));
        assert!(names.contains(&"mid"));
        assert!(names.contains(&"peak"));
        assert!(names.contains(&"end"));
        let mid = marks.iter().find(|m| m.name == "mid").unwrap();
        let peak = marks.iter().find(|m| m.name == "peak").unwrap();
        assert!((mid.time - ARM_WAVE_MID).abs() < 1e-6);
        assert!((peak.time - ARM_WAVE_PEAK).abs() < 1e-6);
    }
}
