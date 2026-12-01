//! Rapier adapter. All Rapier types stay inside this crate.

mod convert;
mod world;
mod simulation;
mod timing;
mod pointer_grab;

pub use simulation::{replay_from_events, replay_session, replay_session_with_soft, replay_session_with_softs, GrabCommand, Simulation};
pub use pointer_grab::{
    PointerEvent, PointerGrab, PointerPhase, ViewCamera, P001_CAMERA_EYE, P001_LOOK_AT,
    P001_VIEWPORT, DEFAULT_FOV_Y, DEFAULT_PICK_RADIUS, WRIST_BODIES,
};
pub use timing::{TimingLog, TimingSample};
pub use world::SimWorld;

/// Confirm that we never teleport a simulated body to a grab target.
pub const GRAB_METHOD: &str = "spring-joint-to-kinematic-target";
