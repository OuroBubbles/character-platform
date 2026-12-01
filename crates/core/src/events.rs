//! Bevy-free first-cut interaction events.
//!
//! Named markers sit on an existing [`Timeline`]. Crossing a marker — by
//! playing through it, or by seeking/scrubbing past it — fires the event
//! once until it is armed again. Seeking backward before a marker arms it.
//! Rest / t=0 has no events fired. This is not a nonlinear editor and not
//! a relabel of a log line: the fired set is the source of a visible cue.

use crate::animation::{AnimationClip, ARM_WAVE_MID, ARM_WAVE_PEAK};
use crate::lights::{AmbientLightParams, DirectionalKey, LightSetup, SceneLighting};
use crate::pose::SkeletonPose;
use crate::skeleton::Skeleton;
use crate::timeline::{Timeline, TimelineMark};

/// A named interaction marker on a clip timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct InteractionMarker {
    pub name: String,
    pub time: f32,
}

/// One firing of a named marker.
#[derive(Clone, Debug, PartialEq)]
pub struct FiredEvent {
    pub name: String,
    pub time: f32,
}

/// The set of interaction markers and which of them have already fired.
#[derive(Clone, Debug)]
pub struct InteractionTrack {
    markers: Vec<InteractionMarker>,
    fired: Vec<String>,
    last: Option<FiredEvent>,
}

impl InteractionTrack {
    pub fn new(markers: Vec<InteractionMarker>) -> Self {
        Self {
            markers,
            fired: Vec::new(),
            last: None,
        }
    }

    /// Mid at 0.45 s and peak at 0.90 s on the accepted `arm_wave` clip.
    pub fn arm_wave() -> Self {
        Self::new(vec![
            InteractionMarker {
                name: "mid".into(),
                time: ARM_WAVE_MID,
            },
            InteractionMarker {
                name: "peak".into(),
                time: ARM_WAVE_PEAK,
            },
        ])
    }

    pub fn markers(&self) -> &[InteractionMarker] {
        &self.markers
    }

    pub fn fired(&self) -> &[String] {
        &self.fired
    }

    pub fn last(&self) -> Option<&FiredEvent> {
        self.last.as_ref()
    }

    pub fn is_fired(&self, name: &str) -> bool {
        self.fired.iter().any(|n| n == name)
    }

    pub fn any_fired(&self) -> bool {
        !self.fired.is_empty()
    }

    pub fn reset(&mut self) {
        self.fired.clear();
        self.last = None;
    }

    /// Lighting preset driven by the fired set: studio at rest, warm-side
    /// after mid, cool-peak after peak. These are existing/simple named
    /// setups used as a visible scene change, not a lookdev pass.
    pub fn lighting_id(&self) -> &'static str {
        if self.is_fired("peak") {
            "cool-peak"
        } else if self.is_fired("mid") {
            "warm-side"
        } else {
            "studio"
        }
    }

    /// Apply a playhead move from `from` to `to`.
    ///
    /// Forward (`to >= from`): every marker with `from < t <= to` fires
    /// once if it is not already fired.
    /// Backward (`to < from`): every marker with `t > to` is armed again.
    /// Markers still at or behind `to` stay fired. Rest (`to == 0`) therefore
    /// has an empty fired set.
    pub fn apply_time(&mut self, from: f32, to: f32) -> Vec<FiredEvent> {
        if (to - from).abs() <= 1e-9 {
            return Vec::new();
        }
        if to + 1e-9 < from {
            self.arm_after(to);
            Vec::new()
        } else {
            self.cross_forward(from, to)
        }
    }

    fn arm_after(&mut self, time: f32) {
        self.fired.retain(|name| {
            self.markers
                .iter()
                .find(|m| m.name == *name)
                .map(|m| m.time <= time + 1e-6)
                .unwrap_or(false)
        });
        self.refresh_last();
    }

    fn cross_forward(&mut self, from: f32, to: f32) -> Vec<FiredEvent> {
        let mut newly = Vec::new();
        // Stable order: earlier markers first.
        let mut pending: Vec<InteractionMarker> = self
            .markers
            .iter()
            .filter(|m| m.time > from && m.time <= to + 1e-6 && !self.is_fired(&m.name))
            .cloned()
            .collect();
        pending.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        for m in pending {
            self.fired.push(m.name.clone());
            let ev = FiredEvent {
                name: m.name,
                time: m.time,
            };
            self.last = Some(ev.clone());
            newly.push(ev);
        }
        newly
    }

    fn refresh_last(&mut self) {
        self.last = self
            .markers
            .iter()
            .filter(|m| self.is_fired(&m.name))
            .max_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal))
            .map(|m| FiredEvent {
                name: m.name.clone(),
                time: m.time,
            });
    }
}

/// Three clearly different lighting setups for the event cues: the accepted
/// studio default (idle), the accepted warm-side preset (mid fired), and a
/// cool cyan key (peak fired). Does not change `SceneLighting::studio_and_warm_side`.
pub fn event_lighting() -> SceneLighting {
    SceneLighting {
        setups: vec![
            LightSetup::studio(),
            LightSetup::warm_side(),
            cool_peak_setup(),
        ],
        selected: 0,
        intensity: 1.0,
    }
}

fn cool_peak_setup() -> LightSetup {
    LightSetup {
        id: "cool-peak".into(),
        name: "Cool peak".into(),
        key: DirectionalKey {
            color: [0.40, 0.72, 1.0],
            illuminance: 13_500.0,
            // Upper front-left, opposite the warm-side key, so the three
            // event states read as different light, not just a HUD word.
            position: [3.2, 4.2, -1.8],
            look_at: [0.0, 1.05, 0.0],
        },
        ambient: AmbientLightParams {
            color: [0.50, 0.72, 1.0],
            brightness: 160.0,
        },
    }
}

/// A [`Timeline`] plus an [`InteractionTrack`] that stay in sync: every
/// seek, scrub, step, reset, and tick updates the fired set with the same
/// fire-on-cross rules the live keys use.
#[derive(Clone, Debug)]
pub struct EventedTimeline {
    timeline: Timeline,
    events: InteractionTrack,
}

impl EventedTimeline {
    pub fn from_clip(clip: AnimationClip) -> Self {
        let events = if clip.name == "arm_wave" {
            InteractionTrack::arm_wave()
        } else {
            InteractionTrack::new(Vec::new())
        };
        Self {
            timeline: Timeline::from_clip(clip),
            events,
        }
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    pub fn events(&self) -> &InteractionTrack {
        &self.events
    }

    pub fn clip_name(&self) -> &str {
        self.timeline.clip_name()
    }

    pub fn duration(&self) -> f32 {
        self.timeline.duration()
    }

    pub fn time(&self) -> f32 {
        self.timeline.time()
    }

    pub fn playing(&self) -> bool {
        self.timeline.playing()
    }

    pub fn marks(&self) -> &[TimelineMark] {
        self.timeline.marks()
    }

    pub fn progress(&self) -> f32 {
        self.timeline.progress()
    }

    pub fn nearest_mark(&self) -> Option<&TimelineMark> {
        self.timeline.nearest_mark()
    }

    pub fn sample(&self, skeleton: &Skeleton) -> SkeletonPose {
        self.timeline.sample(skeleton)
    }

    pub fn play(&mut self) {
        self.timeline.play();
    }

    pub fn pause(&mut self) {
        self.timeline.pause();
    }

    pub fn toggle(&mut self) {
        self.timeline.toggle();
    }

    /// Seek rest and clear every fired event.
    pub fn reset(&mut self) {
        self.timeline.seek_mark("rest");
        self.events.reset();
    }

    pub fn seek(&mut self, time: f32) -> Vec<FiredEvent> {
        let from = self.timeline.time();
        self.timeline.seek(time);
        self.events.apply_time(from, self.timeline.time())
    }

    pub fn scrub(&mut self, time: f32) -> Vec<FiredEvent> {
        let from = self.timeline.time();
        self.timeline.scrub(time);
        self.events.apply_time(from, self.timeline.time())
    }

    pub fn scrub_fraction(&mut self, fraction: f32) -> Vec<FiredEvent> {
        let from = self.timeline.time();
        self.timeline.scrub_fraction(fraction);
        self.events.apply_time(from, self.timeline.time())
    }

    pub fn step(&mut self, dt: f32) -> Vec<FiredEvent> {
        let from = self.timeline.time();
        self.timeline.step(dt);
        self.events.apply_time(from, self.timeline.time())
    }

    pub fn seek_mark(&mut self, mark: &str) -> (bool, Vec<FiredEvent>) {
        let from = self.timeline.time();
        if !self.timeline.seek_mark(mark) {
            return (false, Vec::new());
        }
        let newly = if mark == "rest" || mark == "start" {
            self.events.reset();
            Vec::new()
        } else {
            self.events.apply_time(from, self.timeline.time())
        };
        (true, newly)
    }

    /// Advance the playhead when playing. A looping wrap (time jumps from
    /// near the end back toward 0) fires any remaining markers, then arms
    /// them all and applies the wrapped time, so rest after a loop is idle.
    pub fn tick(&mut self, dt: f32) -> Vec<FiredEvent> {
        if !self.timeline.playing() {
            return Vec::new();
        }
        let from = self.timeline.time();
        self.timeline.tick(dt);
        let to = self.timeline.time();
        if dt > 0.0 && to + 1e-6 < from {
            let mut newly = self.events.cross_forward(from, self.timeline.duration() + 1.0);
            self.events.reset();
            newly.extend(self.events.cross_forward(0.0, to));
            newly
        } else {
            self.events.apply_time(from, to)
        }
    }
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

    fn arm_wave_session() -> (Skeleton, EventedTimeline) {
        let sk = chain_arm();
        let clip = author_arm_wave(&sk);
        (sk, EventedTimeline::from_clip(clip))
    }

    #[test]
    fn rest_has_no_events_fired() {
        let (_sk, session) = arm_wave_session();
        assert!((session.time() - 0.0).abs() < 1e-6);
        assert!(!session.events().any_fired());
        assert!(!session.events().is_fired("mid"));
        assert!(!session.events().is_fired("peak"));
        assert_eq!(session.events().lighting_id(), "studio");
        assert!(session.events().last().is_none());
    }

    #[test]
    fn seek_mid_fires_only_mid_and_seek_peak_fires_both_when_crossing_from_rest() {
        let (_sk, mut session) = arm_wave_session();

        let (ok, newly) = session.seek_mark("mid");
        assert!(ok);
        assert!((session.time() - ARM_WAVE_MID).abs() < 1e-6);
        assert_eq!(newly.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["mid"]);
        assert!(session.events().is_fired("mid"));
        assert!(!session.events().is_fired("peak"));
        assert_eq!(session.events().last().unwrap().name, "mid");
        assert_eq!(session.events().lighting_id(), "warm-side");

        // Seeking mid again does not re-fire.
        let (_, again) = session.seek_mark("mid");
        assert!(again.is_empty());
        assert!(session.events().is_fired("mid"));
        assert!(!session.events().is_fired("peak"));

        let (ok, newly) = session.seek_mark("peak");
        assert!(ok);
        assert!((session.time() - ARM_WAVE_PEAK).abs() < 1e-6);
        assert_eq!(newly.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["peak"]);
        assert!(session.events().is_fired("mid"));
        assert!(session.events().is_fired("peak"));
        assert_eq!(session.events().last().unwrap().name, "peak");
        assert_eq!(session.events().lighting_id(), "cool-peak");
    }

    #[test]
    fn seek_peak_from_rest_crosses_mid_and_peak() {
        let (_sk, mut session) = arm_wave_session();
        let (ok, newly) = session.seek_mark("peak");
        assert!(ok);
        let names: Vec<_> = newly.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["mid", "peak"]);
        assert!(session.events().is_fired("mid"));
        assert!(session.events().is_fired("peak"));
        assert_eq!(session.events().lighting_id(), "cool-peak");
    }

    #[test]
    fn seeking_backward_before_a_marker_arms_it_again() {
        let (_sk, mut session) = arm_wave_session();
        let _ = session.seek_mark("peak");
        assert!(session.events().is_fired("mid") && session.events().is_fired("peak"));

        // Back to mid: peak arms, mid stays fired.
        let (ok, _) = session.seek_mark("mid");
        assert!(ok);
        assert!(session.events().is_fired("mid"));
        assert!(!session.events().is_fired("peak"));
        assert_eq!(session.events().lighting_id(), "warm-side");
        assert_eq!(session.events().last().unwrap().name, "mid");

        // Back to rest: nothing fired.
        session.reset();
        assert!((session.time() - 0.0).abs() < 1e-6);
        assert!(!session.events().any_fired());
        assert_eq!(session.events().lighting_id(), "studio");
        assert!(session.events().last().is_none());
    }

    #[test]
    fn play_tick_crosses_markers_once_and_loop_wrap_arms_again() {
        let (_sk, mut session) = arm_wave_session();
        session.play();
        // One large step that crosses mid but not peak.
        let newly = session.tick(0.50);
        assert!((session.time() - 0.50).abs() < 1e-5);
        assert_eq!(newly.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["mid"]);
        assert!(session.events().is_fired("mid"));
        assert!(!session.events().is_fired("peak"));

        let again = session.tick(0.05);
        assert!(again.is_empty(), "already-fired mid must not fire again");
        assert!(session.events().is_fired("mid"));

        let newly = session.tick(0.40);
        assert!((session.time() - 0.95).abs() < 1e-5);
        assert_eq!(newly.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["peak"]);
        assert!(session.events().is_fired("peak"));

        // Loop wrap: duration is 2.0 s; jump past the end back toward 0.
        let _ = session.tick(1.20);
        assert!(
            session.time() < 0.30,
            "looping arm_wave should wrap, t={}",
            session.time()
        );
        assert!(
            !session.events().any_fired(),
            "a wrap back before mid must arm every marker, fired={:?}",
            session.events().fired()
        );
        assert_eq!(session.events().lighting_id(), "studio");
    }

    #[test]
    fn event_lighting_has_three_distinct_setups() {
        let lights = event_lighting();
        assert_eq!(lights.setups.len(), 3);
        assert_eq!(lights.current_id(), "studio");
        let mut lights = lights;
        lights.select("warm-side").unwrap();
        let warm = lights.current().clone();
        lights.select("cool-peak").unwrap();
        let cool = lights.current().clone();
        lights.select("studio").unwrap();
        let studio = lights.current().clone();
        assert!(warm.key.color != studio.key.color);
        assert!(cool.key.color != studio.key.color);
        assert!(cool.key.color != warm.key.color);
        assert!(cool.key.position[0] > 0.0);
        assert!(warm.key.position[0] < 0.0);
    }
}
