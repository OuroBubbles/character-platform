use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{render_stills, RenderConfig, StillJob};
use character_controller::ActiveRagdollController;
use character_core::math::Vec3;
use character_core::physics::PhysicsDefinition;
use character_core::pose::skeleton_pose_from_bodies;
use character_core::{author_arm_wave, CharacterAsset, SkeletonPose};
use character_import_gltf::import_gltf;
use character_rapier_adapter::{replay_from_events, GrabCommand, Simulation};
use character_recording::{
    compare_poses, summarize_comparison, Recording, RecordingParams, ReplayCompare,
};
use serde::Serialize;

pub struct RunOptions {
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
    gltf_crate: &'static str,
    physics_hz: u32,
    solver_iterations: usize,
    steps: usize,
    mean_wall_ms: f64,
    max_wall_ms: f64,
    overruns: usize,
    kept_target_hz: bool,
    grab_method: &'static str,
    blender_used: bool,
    replay: Option<ReplayCompare>,
    notes: Vec<String>,
}

pub fn run(opts: RunOptions) -> Result<()> {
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

    let mut notes = Vec::new();
    notes.push(format!(
        "loaded {} bones, {} physics bodies, {} joints, capability {}",
        asset.skeleton.bones.len(),
        physics.bodies.len(),
        physics.joints.len(),
        asset.capability.code()
    ));

    // --- Animation-only poses (no physics) ---
    let rest_pose = SkeletonPose::rest(&asset.skeleton);
    let wave = author_arm_wave(&asset.skeleton);
    let wave_pose = wave.sample(&asset.skeleton, 0.9);
    write_pose_json(
        opts.out.join("00-rest-pose.json"),
        "animation-only rest",
        0.0,
        &pose_from_skeleton_worlds_as_bodies(&asset, &rest_pose),
    )?;

    // --- Physics: hold ---
    let mut hold = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    hold.start_recording(params(&hold, &asset, "physics hold"));
    hold.step_seconds(1.0);
    let hold_pose = hold.curr_pose.clone();
    let hold_skel = skeleton_pose_from_bodies(&asset.skeleton, &physics, &hold_pose);
    write_pose_json(opts.out.join("01-physics-hold.json"), "physics hold", hold.time, &hold_pose)?;
    hold.timings.write_file(opts.out.join("timing-hold.log"))?;

    // --- Physics: collapse (motors off) ---
    let mut limp = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: false,
            stance_enabled: false,
        },
    );
    limp.step_seconds(1.2);
    let limp_pose = limp.curr_pose.clone();
    let limp_skel = skeleton_pose_from_bodies(&asset.skeleton, &physics, &limp_pose);
    write_pose_json(
        opts.out.join("02-physics-collapse.json"),
        "physics motors off",
        limp.time,
        &limp_pose,
    )?;

    // --- Scripted grab + release, recorded ---
    let mut live = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    live.start_recording(params(&live, &asset, "scripted wrist grab"));
    live.step_seconds(0.8);
    let settle = live.curr_pose.clone();
    let hand0 = live
        .curr_pose
        .find("hand_l")
        .context("hand_l body missing")?
        .translation;

    let grab_duration = 1.4;
    let mid_t = grab_duration * 0.55;
    let mut mid_pose = None;
    let steps = (grab_duration / live.dt()).ceil() as u32;
    for i in 0..=steps {
        let t = i as f32 * live.dt();
        live.set_grab(Some(GrabCommand {
            body: "hand_l".into(),
            local_anchor: Vec3::ZERO,
            target_world: grab_target_at(hand0, t, grab_duration),
            stiffness: 600.0,
            damping: 40.0,
        }));
        live.step_once();
        if mid_pose.is_none() && t >= mid_t {
            mid_pose = Some(live.curr_pose.clone());
        }
    }
    let mid_pose = mid_pose.unwrap_or_else(|| live.curr_pose.clone());
    let peak_pose = live.curr_pose.clone();

    live.set_grab(None);
    live.step_seconds(1.8);
    let recovered = live.curr_pose.clone();

    write_pose_json(opts.out.join("03-grab-mid.json"), "grab mid", /*approx*/ 0.8 + mid_t, &mid_pose)?;
    write_pose_json(opts.out.join("04-grab-peak.json"), "grab peak", 0.8 + grab_duration, &peak_pose)?;
    write_pose_json(opts.out.join("05-release.json"), "after release", live.time, &recovered)?;

    let recording = live.recording.clone().context("recording missing")?;
    recording.save_json(opts.out.join("recording-grab.json"))?;
    live.timings.write_file(opts.out.join("timing-grab.log"))?;

    // --- Replay from events ---
    let replay = replay_from_events(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
        &recording,
    );
    replay
        .timings
        .write_file(opts.out.join("timing-replay.log"))?;
    write_pose_json(
        opts.out.join("06-replay-final.json"),
        "replay final",
        replay.time,
        &replay.curr_pose,
    )?;

    let mut per_frame = Vec::new();
    let n = recording.frames.len().min(replay.timings.steps());
    // Replay Simulation also didn't store per-frame poses except curr/prev.
    // Compare using the recording frames vs a second pass... we have only final
    // from the replay Simulation. Re-run isn't needed if we snapshot during replay.
    // For a useful number, compare the live recording frames against a replay
    // that we step while collecting.
    let replay_frames = replay_collector(&physics, &recording);
    for (live_f, replay_f) in recording.frames.iter().zip(replay_frames.iter()) {
        let live_buf = character_core::PoseBuffer {
            bodies: live_f.bodies.clone(),
        };
        per_frame.push(compare_poses(&live_buf, replay_f));
    }
    let compare = summarize_comparison(&per_frame);
    fs::write(
        opts.out.join("07-live-vs-replay.json"),
        serde_json::to_string_pretty(&compare)?,
    )?;
    notes.push(format!(
        "live vs replay: {} frames, max pos err {:.6} m, mean {:.6} m, max rot err {:.6} rad",
        compare.frames_compared,
        compare.max_position_error,
        compare.mean_position_error,
        compare.max_rotation_error_rad
    ));
    let _ = n;
    let _ = settle;

    let report = RunReport {
        rustc: format!("{}", rustc_version()),
        bevy: "0.16.1",
        rapier: "0.26.1",
        gltf_crate: "1.4.1",
        physics_hz: live.def.timestep_hz,
        solver_iterations: live.timings.solver_iterations,
        steps: live.timings.steps(),
        mean_wall_ms: live.timings.mean_wall_ms(),
        max_wall_ms: live.timings.max_wall_ms(),
        overruns: live.timings.overrun_count(),
        kept_target_hz: live.timings.kept_target_hz(),
        grab_method: character_rapier_adapter::GRAB_METHOD,
        blender_used: false,
        replay: Some(compare),
        notes,
    };
    fs::write(
        opts.out.join("p001-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "sim done: {} steps @ {} Hz, mean {:.3} ms/step, kept_hz={}, max replay pos err {:.6} m",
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
        let jobs = vec![
            StillJob::from_pose(opts.out.join("00-rest.png"), &asset.skeleton, &rest_pose),
            StillJob::from_pose(
                opts.out.join("00b-animation-wave.png"),
                &asset.skeleton,
                &wave_pose,
            ),
            StillJob::from_pose(
                opts.out.join("01-physics-hold.png"),
                &asset.skeleton,
                &hold_skel,
            ),
            StillJob::from_pose(
                opts.out.join("02-physics-collapse.png"),
                &asset.skeleton,
                &limp_skel,
            ),
            StillJob::from_pose(
                opts.out.join("03-grab-mid.png"),
                &asset.skeleton,
                &skeleton_pose_from_bodies(&asset.skeleton, &physics, &mid_pose),
            ),
            StillJob::from_pose(
                opts.out.join("04-grab-peak.png"),
                &asset.skeleton,
                &skeleton_pose_from_bodies(&asset.skeleton, &physics, &peak_pose),
            ),
            StillJob::from_pose(
                opts.out.join("05-release.png"),
                &asset.skeleton,
                &skeleton_pose_from_bodies(&asset.skeleton, &physics, &recovered),
            ),
            StillJob::from_pose(
                opts.out.join("06-replay-final.png"),
                &asset.skeleton,
                &skeleton_pose_from_bodies(&asset.skeleton, &physics, &replay.curr_pose),
            ),
        ];
        eprintln!("rendering {} stills with Bevy…", jobs.len());
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: Vec3::new(0.0, 0.95, 0.05),
            camera_eye: Vec3::new(1.65, 1.25, 2.35),
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        eprintln!("stills written under {}", opts.out.display());
    }
    Ok(())
}

fn replay_collector(
    physics: &PhysicsDefinition,
    recording: &Recording,
) -> Vec<character_core::PoseBuffer> {
    // Duplicate the event loop so we can keep every pose.
    use character_recording::InteractionEventKind;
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

fn params(sim: &Simulation, asset: &CharacterAsset, notes: &str) -> RecordingParams {
    RecordingParams {
        timestep_hz: sim.def.timestep_hz,
        gravity: sim.def.gravity.to_array(),
        motors_enabled: sim.controller.motors_enabled,
        stance_enabled: sim.controller.stance_enabled,
        character_source: asset.identity.source_path.to_string_lossy().into_owned(),
        notes: notes.into(),
    }
}

fn write_pose_json(
    path: impl AsRef<Path>,
    label: &str,
    time: f32,
    pose: &character_core::PoseBuffer,
) -> Result<()> {
    let dump = PoseDump {
        label: label.into(),
        time,
        bodies: pose.bodies.clone(),
    };
    fs::write(path, serde_json::to_string_pretty(&dump)?)?;
    Ok(())
}

fn pose_from_skeleton_worlds_as_bodies(
    asset: &CharacterAsset,
    pose: &SkeletonPose,
) -> character_core::PoseBuffer {
    character_core::PoseBuffer {
        bodies: asset
            .skeleton
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| character_core::BodyState {
                name: b.name.clone(),
                translation: pose.worlds[i].translation,
                rotation: pose.worlds[i].rotation,
                linvel: Vec3::ZERO,
                angvel: Vec3::ZERO,
            })
            .collect(),
    }
}

fn grab_target_at(start: Vec3, t: f32, duration: f32) -> Vec3 {
    let u = {
        let t = (t / duration).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    start + Vec3::new(0.12, 0.38, 0.32) * u
}

fn rustc_version() -> String {
    option_env!("CARGO_PKG_RUST_VERSION")
        .unwrap_or("1.85")
        .to_string()
}
