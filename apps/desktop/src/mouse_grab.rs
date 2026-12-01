//! Scripted stand-in for interactive mouse grab.
//!
//! Injects the same [`PointerEvent`] values the Bevy mouse system feeds into
//! [`PointerGrab`], then steps the same spring-joint simulation. Used to
//! capture stills on a headless box that has no person at the mouse.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{render_stills, RenderConfig, StillJob, P001_CAMERA_EYE, P001_LOOK_AT};
use character_controller::ActiveRagdollController;
use character_core::math::Vec3;
use character_core::pose::skeleton_pose_from_bodies;
use character_core::PoseBuffer;
use character_import_gltf::import_gltf;
use character_rapier_adapter::{
    replay_from_events, PointerEvent, PointerGrab, PointerPhase, Simulation, ViewCamera,
    P001_VIEWPORT, GRAB_METHOD,
};
use character_recording::{
    compare_poses, summarize_comparison, Recording, RecordingParams, ReplayCompare,
};
use serde::Serialize;

pub struct MouseRunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
}

#[derive(Serialize)]
struct PoseDump {
    label: String,
    time: f32,
    bodies: Vec<character_core::BodyState>,
}

#[derive(Serialize)]
struct RunReport {
    rustc: String,
    bevy: &'static str,
    rapier: &'static str,
    physics_hz: u32,
    solver_iterations: usize,
    steps: usize,
    mean_wall_ms: f64,
    max_wall_ms: f64,
    overruns: usize,
    kept_target_hz: bool,
    grab_method: &'static str,
    pointer_path: &'static str,
    blender_used: bool,
    preferred_wrist: &'static str,
    replay: Option<ReplayCompare>,
    notes: Vec<String>,
}

pub fn run(opts: MouseRunOptions) -> Result<()> {
    fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().with_context(|| {
        format!("asset not found: {}", opts.asset.display())
    })?;
    eprintln!("importing {}", asset_path.display());
    let mut asset = import_gltf(&asset_path)?;
    if let Some(phys) = asset.physics.as_mut() {
        phys.timestep_hz = opts.hz;
    }
    let physics = asset
        .physics
        .clone()
        .context("imported character has no physics definition")?;

    let cam = ViewCamera::p001();
    let viewport = P001_VIEWPORT;
    let mut notes = vec![
        "pointer events injected through PointerGrab (same path as the Bevy mouse system)".into(),
        "drag is ray vs a camera-facing plane; the wrist body is never teleported".into(),
    ];

    let mut live = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    live.start_recording(RecordingParams {
        timestep_hz: live.def.timestep_hz,
        gravity: live.def.gravity.to_array(),
        motors_enabled: true,
        stance_enabled: true,
        character_source: asset_path.to_string_lossy().into_owned(),
        notes: "scripted-pointer wrist grab (same PointerGrab as the window)".into(),
    });

    // Idle / hold settle, same 0.8 s as the scripted p001 grab prelude.
    live.step_seconds(0.8);
    let idle = live.curr_pose.clone();
    let head0 = idle.find("head").unwrap().translation;
    write_pose(&opts.out.join("00-mouse-idle.json"), "mouse idle / hold", live.time, &idle)?;

    let hand0 = idle.find("hand_l").context("hand_l missing")?.translation;
    let screen0 = cam
        .project(hand0, viewport)
        .context("hand_l is not on screen; cannot pick")?;
    notes.push(format!(
        "picked hand_l at world ({:.3},{:.3},{:.3}) screen ({:.1},{:.1})",
        hand0.x, hand0.y, hand0.z, screen0.x, screen0.y
    ));

    let mut ptr = PointerGrab::default();
    let start_cmd = ptr
        .handle(
            PointerEvent {
                phase: PointerPhase::Press,
                screen: screen0,
                viewport,
            },
            &cam,
            &live.curr_pose,
        )
        .context("press on projected hand_l did not start a grab")?;
    anyhow::ensure!(ptr.grabbed_body() == Some("hand_l"), "expected left wrist grab");
    live.set_grab(Some(start_cmd));

    // Screen-space drag: world lift projected onto the camera-facing plane,
    // then projected back to pixels and fed as pointer moves.
    let desired = hand0 + Vec3::new(0.10, 0.36, 0.16);
    let plane_n = cam.forward();
    let peak_world = desired - plane_n * plane_n.dot(desired - hand0);
    let screen_peak = cam
        .project(peak_world, viewport)
        .context("peak target not on screen")?;
    notes.push(format!(
        "drag screen ({:.1},{:.1}) -> ({:.1},{:.1}); plane target ({:.3},{:.3},{:.3})",
        screen0.x, screen0.y, screen_peak.x, screen_peak.y,
        peak_world.x, peak_world.y, peak_world.z
    ));

    let grab_duration = 1.4;
    let mid_t = grab_duration * 0.55;
    let mut mid_pose = None;
    let steps = (grab_duration / live.dt()).ceil() as u32;
    let mut max_jump = 0.0f32;
    let mut last_hand = hand0;
    for i in 0..=steps {
        let t = i as f32 * live.dt();
        let u = {
            let x = (t / grab_duration).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let screen = screen0.lerp(screen_peak, u);
        if let Some(cmd) = ptr.handle(
            PointerEvent {
                phase: PointerPhase::Move,
                screen,
                viewport,
            },
            &cam,
            &live.curr_pose,
        ) {
            live.set_grab(Some(cmd));
        }
        live.step_once();
        let hand = live.curr_pose.find("hand_l").unwrap().translation;
        max_jump = max_jump.max((hand - last_hand).length());
        last_hand = hand;
        if mid_pose.is_none() && t >= mid_t {
            mid_pose = Some(live.curr_pose.clone());
        }
    }
    anyhow::ensure!(
        max_jump < 0.08,
        "wrist jumped {max_jump:.3} m in one step; pointer path must not teleport"
    );
    notes.push(format!("max per-step wrist jump {max_jump:.4} m (spring follow, not teleport)"));

    let mid_pose = mid_pose.unwrap_or_else(|| live.curr_pose.clone());
    let peak_pose = live.curr_pose.clone();
    write_pose(&opts.out.join("01-mouse-grab-mid.json"), "mouse grab mid", 0.8 + mid_t, &mid_pose)?;
    write_pose(
        &opts.out.join("02-mouse-grab-peak.json"),
        "mouse grab peak",
        0.8 + grab_duration,
        &peak_pose,
    )?;

    ptr.handle(
        PointerEvent {
            phase: PointerPhase::Release,
            screen: screen_peak,
            viewport,
        },
        &cam,
        &live.curr_pose,
    );
    live.set_grab(None);
    live.step_seconds(1.8);
    let released = live.curr_pose.clone();
    write_pose(&opts.out.join("03-mouse-release.json"), "mouse after release", live.time, &released)?;

    let head1 = released.find("head").unwrap().translation;
    notes.push(format!(
        "head after release dpos {:.4} m vs idle (should stay near hold quality)",
        (head1 - head0).length()
    ));

    let recording = live.recording.clone().context("recording missing")?;
    recording.save_json(opts.out.join("recording-mouse.json"))?;
    live.timings.write_file(opts.out.join("timing-mouse.log"))?;

    let replay = replay_from_events(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
        &recording,
    );
    replay.timings.write_file(opts.out.join("timing-mouse-replay.log"))?;
    write_pose(
        &opts.out.join("04-mouse-replay-final.json"),
        "mouse replay final",
        replay.time,
        &replay.curr_pose,
    )?;

    let replay_frames = replay_collector(&physics, &recording);
    let mut per_frame = Vec::new();
    for (live_f, replay_f) in recording.frames.iter().zip(replay_frames.iter()) {
        let live_buf = PoseBuffer {
            bodies: live_f.bodies.clone(),
        };
        per_frame.push(compare_poses(&live_buf, replay_f));
    }
    let compare = summarize_comparison(&per_frame);
    fs::write(
        opts.out.join("05-mouse-live-vs-replay.json"),
        serde_json::to_string_pretty(&compare)?,
    )?;
    notes.push(format!(
        "live vs replay: {} frames, max pos err {:.6} m, mean {:.6} m, max rot err {:.6} rad",
        compare.frames_compared,
        compare.max_position_error,
        compare.mean_position_error,
        compare.max_rotation_error_rad
    ));

    let report = RunReport {
        rustc: option_env!("CARGO_PKG_RUST_VERSION").unwrap_or("1.85").into(),
        bevy: "0.16.1",
        rapier: "0.26.1",
        physics_hz: live.def.timestep_hz,
        solver_iterations: live.timings.solver_iterations,
        steps: live.timings.steps(),
        mean_wall_ms: live.timings.mean_wall_ms(),
        max_wall_ms: live.timings.max_wall_ms(),
        overruns: live.timings.overrun_count(),
        kept_target_hz: live.timings.kept_target_hz(),
        grab_method: GRAB_METHOD,
        pointer_path: "PointerGrab press/move/release (injected screen events, same as window mouse)",
        blender_used: false,
        preferred_wrist: "hand_l",
        replay: Some(compare),
        notes,
    };
    fs::write(
        opts.out.join("mouse-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "mouse sim done: {} steps @ {} Hz, mean {:.3} ms/step, kept_hz={}, max replay pos err {:.6} m",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.kept_target_hz,
        report.replay.as_ref().map(|r| r.max_position_error).unwrap_or(0.0)
    );

    if opts.render {
        let asset_dir = asset_path.parent().unwrap().to_path_buf();
        let gltf_file = asset_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let skel = |pose: &PoseBuffer| skeleton_pose_from_bodies(&asset.skeleton, &physics, pose);
        let jobs = vec![
            StillJob::from_pose(opts.out.join("00-mouse-idle.png"), &asset.skeleton, &skel(&idle)),
            StillJob::from_pose(opts.out.join("01-mouse-grab-mid.png"), &asset.skeleton, &skel(&mid_pose)),
            StillJob::from_pose(opts.out.join("02-mouse-grab-peak.png"), &asset.skeleton, &skel(&peak_pose)),
            StillJob::from_pose(opts.out.join("03-mouse-release.png"), &asset.skeleton, &skel(&released)),
            StillJob::from_pose(
                opts.out.join("04-mouse-replay-final.png"),
                &asset.skeleton,
                &skel(&replay.curr_pose),
            ),
        ];
        eprintln!("rendering {} mouse stills with Bevy…", jobs.len());
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: P001_LOOK_AT,
            camera_eye: P001_CAMERA_EYE,
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        eprintln!("mouse stills written under {}", opts.out.display());
    }
    let _ = asset;
    Ok(())
}

fn write_pose(path: impl AsRef<Path>, label: &str, time: f32, pose: &PoseBuffer) -> Result<()> {
    let dump = PoseDump {
        label: label.into(),
        time,
        bodies: pose.bodies.clone(),
    };
    fs::write(path, serde_json::to_string_pretty(&dump)?)?;
    Ok(())
}

fn replay_collector(physics: &character_core::PhysicsDefinition, recording: &Recording) -> Vec<PoseBuffer> {
    use character_recording::InteractionEventKind;
    use character_rapier_adapter::GrabCommand;
    let mut sim = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: recording.header.params.motors_enabled,
            stance_enabled: recording.header.params.stance_enabled,
        },
    );
    let mut grab: Option<GrabCommand> = None;
    let mut event_i = 0;
    let mut frames = Vec::with_capacity(recording.frames.len());
    for _ in 0..recording.frames.len() {
        while event_i < recording.events.len() && recording.events[event_i].step == sim.step_index {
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
                InteractionEventKind::GrabEnd => grab = None,
                _ => {}
            }
            event_i += 1;
        }
        sim.set_grab(grab.clone());
        sim.step_once();
        frames.push(sim.curr_pose.clone());
    }
    frames
}
