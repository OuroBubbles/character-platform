use std::time::Instant;

use character_core::math::Vec3;
use character_core::physics::PhysicsDefinition;
use character_core::SoftRegionDef;
use character_core::pose::PoseBuffer;
use character_controller::{
    rest_targets, ActiveRagdollController, ControlTargets,
};
use character_recording::{
    ControlTargetRecord, GrabConstraintState, InteractionEvent, InteractionEventKind, Recording,
    RecordingFrame, RecordingParams,
};

use crate::timing::{TimingLog, TimingSample};
use crate::world::SimWorld;

/// User (or scripted) grab. Implemented as a spring joint to a kinematic target.
/// The grabbed rigid body is never teleported.
#[derive(Clone, Debug)]
pub struct GrabCommand {
    pub body: String,
    pub local_anchor: Vec3,
    pub target_world: Vec3,
    pub stiffness: f32,
    pub damping: f32,
}

impl Default for GrabCommand {
    fn default() -> Self {
        Self {
            body: "hand_l".into(),
            local_anchor: Vec3::ZERO,
            target_world: Vec3::ZERO,
            stiffness: 600.0,
            damping: 40.0,
        }
    }
}

pub struct Simulation {
    pub def: PhysicsDefinition,
    pub world: SimWorld,
    pub controller: ActiveRagdollController,
    pub targets: ControlTargets,
    pub grab: Option<GrabCommand>,
    pub recording: Option<Recording>,
    pub step_index: u64,
    pub time: f32,
    pub prev_pose: PoseBuffer,
    pub curr_pose: PoseBuffer,
    pub timings: TimingLog,
    last_grab_active: bool,
    pub inertias: std::collections::HashMap<String, f32>,
    pub probe_target: Option<Vec3>,
    last_probe_active: bool,
    pub soft_regions: Vec<SoftRegionDef>,
}

impl Simulation {
    pub fn new(def: PhysicsDefinition, controller: ActiveRagdollController) -> Self {
        let world = SimWorld::from_definition(&def);
        let pose = world.snapshot();
        let inertias = world.body_mean_inertias();
        let targets = rest_targets(&def);
        let mut timings = TimingLog {
            solver_iterations: world.solver_iterations,
            target_hz: def.timestep_hz,
            ..TimingLog::default()
        };
        timings.solver_iterations = world.solver_iterations;
        Self {
            def,
            world,
            controller,
            targets,
            grab: None,
            recording: None,
            step_index: 0,
            time: 0.0,
            prev_pose: pose.clone(),
            curr_pose: pose,
            timings,
            last_grab_active: false,
            inertias,
            probe_target: None,
            last_probe_active: false,
            soft_regions: Vec::new(),
        }
    }

    /// Instantiates a Rapier lattice and the kinematic probe. May be called
    /// more than once; regions append. Does not alter rigid body handles used
    /// by the skeleton snapshot.
    pub fn attach_soft_region(&mut self, region: SoftRegionDef) {
        self.world.attach_soft_region(&region);
        self.timings.solver_iterations = self.world.solver_iterations;
        self.timings.soft_substeps = self.world.soft_substeps;
        self.soft_regions.push(region);
    }

    /// Drop the current soft lattice (if any) and attach `region` in the
    /// current rigid-body pose. Skeleton handles stay put; this is not a
    /// ragdoll reset and not a kinematic lock.
    pub fn replace_soft_region(&mut self, region: SoftRegionDef) {
        self.world.clear_soft_regions();
        self.soft_regions.clear();
        self.probe_target = None;
        self.last_probe_active = false;
        self.world.attach_soft_region_at_current_pose(&region);
        self.timings.solver_iterations = self.world.solver_iterations;
        self.timings.soft_substeps = self.world.soft_substeps;
        self.soft_regions.push(region);
    }

    /// Drive the kinematic probe. Soft particles follow through contact + springs.
    pub fn set_probe(&mut self, target: Option<Vec3>) {
        self.probe_target = target;
    }

    pub fn set_motors_enabled(&mut self, enabled: bool) {
        if self.controller.motors_enabled != enabled {
            if let Some(rec) = self.recording.as_mut() {
                rec.push_event(InteractionEvent {
                    step: self.step_index,
                    time: self.time,
                    kind: InteractionEventKind::MotorsEnabled { enabled },
                });
            }
        }
        self.controller.motors_enabled = enabled;
    }

    pub fn set_stance_enabled(&mut self, enabled: bool) {
        if self.controller.stance_enabled != enabled {
            if let Some(rec) = self.recording.as_mut() {
                rec.push_event(InteractionEvent {
                    step: self.step_index,
                    time: self.time,
                    kind: InteractionEventKind::StanceEnabled { enabled },
                });
            }
        }
        self.controller.stance_enabled = enabled;
    }

    pub fn soft_positions(&self) -> Vec<Vec3> {
        self.world.soft_positions()
    }

    pub fn soft_substeps(&self) -> u32 {
        self.world.soft_substeps
    }

    pub fn start_recording(&mut self, params: RecordingParams) {
        self.recording = Some(Recording::new(&self.def, params));
    }

    pub fn set_grab(&mut self, grab: Option<GrabCommand>) {
        self.grab = grab;
    }

    /// Feed the controller's animation / rest target for the next step.
    /// Render must not call this; only the sim / clip player does.
    pub fn set_targets(&mut self, targets: ControlTargets) {
        self.targets = targets;
    }

    /// Apply already-updated collision proxies from `self.def` onto the live
    /// Rapier world. Call after a Bevy-free mesh-fit refit wrote new capsule
    /// radii into `self.def`. Does not reset pose, gravity, or stance.
    pub fn apply_collision_proxies(&mut self) {
        self.world.apply_collision_proxies(&self.def);
        self.inertias = self.world.body_mean_inertias();
    }

    /// Spawn (or replace) a rigid scene prop. Not a character body, not a teleport of the wrist.
    pub fn spawn_prop(&mut self, prop: character_core::RigidProp) {
        self.world.spawn_prop(&prop);
    }

    pub fn prop_snapshot(&self) -> Vec<character_core::PropState> {
        self.world.prop_snapshot()
    }

    pub fn prop_pose(&self, name: &str) -> Option<(character_core::Vec3, character_core::Quat)> {
        self.world.prop_pose(name)
    }

    pub fn dt(&self) -> f32 {
        self.world.dt()
    }

    pub fn interpolated_pose(&self, alpha: f32) -> PoseBuffer {
        self.prev_pose.interpolate(&self.curr_pose, alpha)
    }

    pub fn step_once(&mut self) {
        let dt = self.world.dt();

        // Record events at the start of the step, before integration.
        if let Some(rec) = self.recording.as_mut() {
            let now_active = self.grab.is_some();
            if now_active && !self.last_grab_active {
                if let Some(g) = &self.grab {
                    rec.push_event(InteractionEvent {
                        step: self.step_index,
                        time: self.time,
                        kind: InteractionEventKind::GrabStart {
                            body: g.body.clone(),
                            local_anchor: g.local_anchor,
                            target_world: g.target_world,
                        },
                    });
                }
            } else if now_active {
                if let Some(g) = &self.grab {
                    rec.push_event(InteractionEvent {
                        step: self.step_index,
                        time: self.time,
                        kind: InteractionEventKind::GrabMove {
                            target_world: g.target_world,
                        },
                    });
                }
            } else if self.last_grab_active {
                rec.push_event(InteractionEvent {
                    step: self.step_index,
                    time: self.time,
                    kind: InteractionEventKind::GrabEnd,
                });
            }
        }
        self.last_grab_active = self.grab.is_some();

        if let Some(rec) = self.recording.as_mut() {
            let now_active = self.probe_target.is_some();
            if now_active && !self.last_probe_active {
                if let Some(t) = self.probe_target {
                    rec.push_event(InteractionEvent {
                        step: self.step_index,
                        time: self.time,
                        kind: InteractionEventKind::ProbeStart { target_world: t },
                    });
                }
            } else if now_active {
                if let Some(t) = self.probe_target {
                    rec.push_event(InteractionEvent {
                        step: self.step_index,
                        time: self.time,
                        kind: InteractionEventKind::ProbeMove { target_world: t },
                    });
                }
            } else if self.last_probe_active {
                rec.push_event(InteractionEvent {
                    step: self.step_index,
                    time: self.time,
                    kind: InteractionEventKind::ProbeEnd,
                });
            }
        }
        self.last_probe_active = self.probe_target.is_some();

        // Controller computes wrenches from the previous physics pose (render never writes state).
        let output = self.controller.step(
            &self.def,
            &self.curr_pose,
            &self.targets,
            &self.inertias,
        );
        self.world.apply_wrenches(&output);
        self.world.set_grab(self.grab.as_ref());
        self.world.set_probe_translation(self.probe_target);
        if !self.soft_regions.is_empty() {
            self.world.apply_soft_volume_forces_many(&self.soft_regions);
        }

        let wall = Instant::now();
        self.world.step();
        let wall = wall.elapsed();

        self.prev_pose = self.curr_pose.clone();
        self.curr_pose = self.world.snapshot();

        let sample = TimingSample {
            step: self.step_index,
            sim_time: self.time,
            dt,
            wall,
            solver_iterations: self.world.solver_iterations,
            overran: wall.as_secs_f32() > dt,
        };
        self.timings.push(sample);

        if let Some(rec) = self.recording.as_mut() {
            rec.push_frame(RecordingFrame {
                step: self.step_index,
                time: self.time,
                bodies: self.curr_pose.bodies.clone(),
                control_targets: self
                    .targets
                    .bodies
                    .iter()
                    .map(|t| ControlTargetRecord {
                        body: t.body.clone(),
                        rotation: t.rotation.to_array(),
                        translation: t.translation.map(|v| v.to_array()),
                        angvel: t.angvel.map(|v| v.to_array()),
                        angacc: t.angacc.map(|v| v.to_array()),
                    })
                    .collect(),
                grab: self.grab.as_ref().map(|g| GrabConstraintState {
                    body: g.body.clone(),
                    local_anchor: g.local_anchor.to_array(),
                    target_world: g.target_world.to_array(),
                    stiffness: g.stiffness,
                    damping: g.damping,
                }),
                soft_particles: self.world.soft_positions().iter().map(|p| p.to_array()).collect(),
                probe: self.world.probe_translation().map(|p| p.to_array()),
            });
        }

        self.time += dt;
        self.step_index += 1;
    }

    pub fn step_seconds(&mut self, seconds: f32) {
        let target = self.time + seconds;
        while self.time < target - 1e-9 {
            self.step_once();
        }
    }
}


/// Replay a recording by re-simulating with the same parameters, control
/// targets, and grab events. Physics state is not copied from the recording
/// except at the shared rest start pose.
pub fn replay_from_events(
    def: PhysicsDefinition,
    controller: ActiveRagdollController,
    recording: &Recording,
) -> Simulation {
    replay_session(def, controller, recording).0
}

/// Same as [`replay_from_events`], also returning every post-step pose.
pub fn replay_session(
    def: PhysicsDefinition,
    mut controller: ActiveRagdollController,
    recording: &Recording,
) -> (Simulation, Vec<PoseBuffer>) {
    controller.motors_enabled = recording.header.params.motors_enabled;
    controller.stance_enabled = recording.header.params.stance_enabled;
    let mut sim = Simulation::new(def, controller);

    let n_frames = recording.frames.len();
    let mut grab: Option<GrabCommand> = None;
    let mut event_i = 0;
    let mut poses = Vec::with_capacity(n_frames);
    for _ in 0..n_frames {
        while event_i < recording.events.len()
            && recording.events[event_i].step == sim.step_index
        {
            match &recording.events[event_i].kind {
                InteractionEventKind::GrabStart {
                    body,
                    local_anchor,
                    target_world,
                } => {
                    let (stiffness, damping) = recording
                        .frames
                        .iter()
                        .find(|f| f.step == sim.step_index)
                        .and_then(|f| f.grab.as_ref())
                        .map(|g| (g.stiffness, g.damping))
                        .unwrap_or((600.0, 40.0));
                    grab = Some(GrabCommand {
                        body: body.clone(),
                        local_anchor: *local_anchor,
                        target_world: *target_world,
                        stiffness,
                        damping,
                    });
                }
                InteractionEventKind::GrabMove { target_world } => {
                    if let Some(g) = grab.as_mut() {
                        g.target_world = *target_world;
                    }
                }
                InteractionEventKind::GrabEnd => {
                    grab = None;
                }
                InteractionEventKind::ProbeStart { target_world }
                | InteractionEventKind::ProbeMove { target_world } => {
                    sim.set_probe(Some(*target_world));
                }
                InteractionEventKind::ProbeEnd => {
                    sim.set_probe(None);
                }
                InteractionEventKind::MotorsEnabled { enabled } => {
                    sim.controller.motors_enabled = *enabled;
                }
                InteractionEventKind::StanceEnabled { enabled } => {
                    sim.controller.stance_enabled = *enabled;
                }
            }
            event_i += 1;
        }
        // Restore the animation / rest targets that were fed on this live step.
        if let Some(frame) = recording.frames.iter().find(|f| f.step == sim.step_index) {
            if !frame.control_targets.is_empty() {
                sim.set_targets(targets_from_record(&frame.control_targets));
            }
        }
        sim.set_grab(grab.clone());
        sim.step_once();
        poses.push(sim.curr_pose.clone());
    }
    (sim, poses)
}

fn targets_from_record(records: &[character_recording::ControlTargetRecord]) -> ControlTargets {
    use character_controller::PoseTarget;
    use character_core::math::Quat;
    ControlTargets {
        bodies: records
            .iter()
            .map(|r| PoseTarget {
                body: r.body.clone(),
                rotation: Quat::from_array(r.rotation),
                translation: r.translation.map(Vec3::from_array),
                angvel: r.angvel.map(Vec3::from_array),
                angacc: r.angacc.map(Vec3::from_array),
            })
            .collect(),
    }
}


/// Replay a session that includes a soft region and a kinematic probe.
/// The region must be attached before any step, just like the live run.
pub fn replay_session_with_soft(
    def: PhysicsDefinition,
    controller: ActiveRagdollController,
    recording: &Recording,
    region: SoftRegionDef,
) -> (Simulation, Vec<PoseBuffer>, Vec<Vec<Vec3>>) {
    replay_session_with_softs(def, controller, recording, vec![region])
}

/// Replay a session with one or more soft regions attached in the same order
/// as the live run, before any step.
pub fn replay_session_with_softs(
    def: PhysicsDefinition,
    controller: ActiveRagdollController,
    recording: &Recording,
    regions: Vec<SoftRegionDef>,
) -> (Simulation, Vec<PoseBuffer>, Vec<Vec<Vec3>>) {
    let (mut sim, _) = {
        let mut controller = controller;
        controller.motors_enabled = recording.header.params.motors_enabled;
        controller.stance_enabled = recording.header.params.stance_enabled;
        let mut sim = Simulation::new(def, controller);
        for region in regions {
            sim.attach_soft_region(region);
        }
        (sim, ())
    };
    // Re-run using the same event pump as `replay_session`, but we already
    // constructed the sim; trampoline by calling the body of replay_session
    // is awkward, so walk events here the same way.
    let n_frames = recording.frames.len();
    let mut grab: Option<GrabCommand> = None;
    let mut event_i = 0;
    let mut poses = Vec::with_capacity(n_frames);
    let mut soft = Vec::with_capacity(n_frames);
    for _ in 0..n_frames {
        while event_i < recording.events.len()
            && recording.events[event_i].step == sim.step_index
        {
            match &recording.events[event_i].kind {
                InteractionEventKind::GrabStart {
                    body,
                    local_anchor,
                    target_world,
                } => {
                    let (stiffness, damping) = recording
                        .frames
                        .iter()
                        .find(|f| f.step == sim.step_index)
                        .and_then(|f| f.grab.as_ref())
                        .map(|g| (g.stiffness, g.damping))
                        .unwrap_or((600.0, 40.0));
                    grab = Some(GrabCommand {
                        body: body.clone(),
                        local_anchor: *local_anchor,
                        target_world: *target_world,
                        stiffness,
                        damping,
                    });
                }
                InteractionEventKind::GrabMove { target_world } => {
                    if let Some(g) = grab.as_mut() {
                        g.target_world = *target_world;
                    }
                }
                InteractionEventKind::GrabEnd => {
                    grab = None;
                }
                InteractionEventKind::ProbeStart { target_world }
                | InteractionEventKind::ProbeMove { target_world } => {
                    sim.set_probe(Some(*target_world));
                }
                InteractionEventKind::ProbeEnd => {
                    sim.set_probe(None);
                }
                InteractionEventKind::MotorsEnabled { enabled } => {
                    sim.controller.motors_enabled = *enabled;
                }
                InteractionEventKind::StanceEnabled { enabled } => {
                    sim.controller.stance_enabled = *enabled;
                }
            }
            event_i += 1;
        }
        if let Some(frame) = recording.frames.iter().find(|f| f.step == sim.step_index) {
            if !frame.control_targets.is_empty() {
                sim.set_targets(targets_from_record(&frame.control_targets));
            }
        }
        sim.set_grab(grab.clone());
        sim.step_once();
        poses.push(sim.curr_pose.clone());
        soft.push(sim.soft_positions());
    }
    (sim, poses, soft)
}
