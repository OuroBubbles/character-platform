//! Prototype 001 L2 data flow: animation clip → PD motors → physics.
//!
//! Motors track the authored `arm_wave` (and `rest`) clip the whole time.
//! There is no animation-vs-physics blend at skinning; the renderer applies
//! the physics pose (and the existing head-followed face parts). A PointerGrab
//! spring joint is an extra constraint on top of the tracking motors.
//! The wrist rigid body is never teleported.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use character_bevy_adapter::{render_stills, RenderConfig, StillJob, P001_CAMERA_EYE, P001_LOOK_AT, VITA_CAMERA_EYE, VITA_LOOK_AT};
use character_controller::{targets_from_clip, ActiveRagdollController};
use character_core::math::Vec3;
use character_core::pose::skeleton_pose_from_bodies;
use character_core::{AnimationClip, PoseBuffer, Skeleton};
use character_import_gltf::import_gltf;
use character_rapier_adapter::{
    replay_session, PointerEvent, PointerGrab, PointerPhase, Simulation, ViewCamera, P001_VIEWPORT,
    GRAB_METHOD,
};
use character_recording::{
    compare_poses, summarize_comparison, RecordingParams, ReplayCompare,
};
use serde::Serialize;

pub struct AnimRunOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
    /// Vita faces −Z at rest; the default P001 eye is at +Z and sees her back.
    pub vita_front_camera: bool,
}

#[derive(Serialize)]
struct PoseDump {
    label: String,
    time: f32,
    bodies: Vec<character_core::BodyState>,
}

#[derive(Serialize)]
struct BoneDiff {
    name: String,
    position_error: f32,
    rotation_error_rad: f32,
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
    target_path: &'static str,
    blend: &'static str,
    blender_used: bool,
    wave_phase: f32,
    physics_vs_anim_wave: Vec<BoneDiff>,
    replay: Option<ReplayCompare>,
    notes: Vec<String>,
}

fn apply_clip(sim: &mut Simulation, skeleton: &Skeleton, clip: &AnimationClip, t: f32) {
    let dt = sim.dt();
    sim.set_targets(targets_from_clip(&sim.def, skeleton, clip, t, dt));
}

fn rot_err(a: character_core::math::Quat, b: character_core::math::Quat) -> f32 {
    let mut e = (a.inverse() * b).normalize();
    if e.w < 0.0 {
        e = -e;
    }
    2.0 * e.w.clamp(-1.0, 1.0).acos()
}

pub fn run(opts: AnimRunOptions) -> Result<()> {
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
    let rest_clip = asset
        .animation("rest")
        .cloned()
        .context("missing authored rest clip")?;
    let wave_clip = asset
        .animation("arm_wave")
        .cloned()
        .context("missing authored arm_wave clip")?;

    let mut notes = vec![
        "Animation Target → Character Controller → Joint PD Motors → Physics → Physics Pose → Skinning".into(),
        "motors track the clip the whole time with joint-space velocity/acceleration feedforward; grab is an extra spring-joint constraint; no skinning blend".into(),
        "wrist / hand rigid bodies are never teleported; no IK writing bone locals".into(),
    ];

    const WAVE_PHASE: f32 = 0.9;

    // --- Animation-only wave at the same phase as p001 00b ---
    let anim_wave = wave_clip.sample(&asset.skeleton, WAVE_PHASE);

    // --- Physics tracking rest (must still look like r2 hold) ---
    let mut hold = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    let hold_secs = 1.0;
    let hold_steps = (hold_secs / hold.dt()).ceil() as u32;
    for i in 0..=hold_steps {
        let dt = hold.dt();
        apply_clip(&mut hold, &asset.skeleton, &rest_clip, i as f32 * dt);
        hold.step_once();
    }
    let hold_pose = hold.curr_pose.clone();
    write_pose(&opts.out.join("01-physics-track-rest.json"), "physics tracking rest", hold.time, &hold_pose)?;
    hold.timings.write_file(opts.out.join("timing-track-rest.log"))?;

    // --- Physics tracking arm_wave up to the same phase ---
    let mut track = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    let wave_steps = (WAVE_PHASE / track.dt()).ceil() as u32;
    let mut last_hand = track.curr_pose.find("hand_l").unwrap().translation;
    let mut max_jump = 0.0f32;
    for i in 0..=wave_steps {
        let t = i as f32 * track.dt();
        apply_clip(&mut track, &asset.skeleton, &wave_clip, t);
        track.step_once();
        let h = track.curr_pose.find("hand_l").unwrap().translation;
        max_jump = max_jump.max((h - last_hand).length());
        last_hand = h;
    }
    let track_wave_pose = track.curr_pose.clone();
    write_pose(
        &opts.out.join("02-physics-track-wave.json"),
        "physics tracking arm_wave",
        track.time,
        &track_wave_pose,
    )?;
    track.timings.write_file(opts.out.join("timing-track-wave.log"))?;
    notes.push(format!(
        "physics wave at phase {WAVE_PHASE}: max per-step hand jump {max_jump:.4} m"
    ));

    // Pose diff vs animation-only at the same phase.
    let track_skel = skeleton_pose_from_bodies(&asset.skeleton, &physics, &track_wave_pose);
    let mut wave_diffs = Vec::new();
    for name in ["upperarm_l", "lowerarm_l", "hand_l", "head", "pelvis", "spine_03"] {
        let Some(bone) = asset.skeleton.find_by_name(name) else {
            continue;
        };
        let a = anim_wave.worlds[bone.id.index()];
        let p = track_skel.worlds[bone.id.index()];
        let dpos = (a.translation - p.translation).length();
        let drot = rot_err(a.rotation, p.rotation);
        wave_diffs.push(BoneDiff {
            name: name.into(),
            position_error: dpos,
            rotation_error_rad: drot,
        });
        notes.push(format!(
            "track vs anim-only {name}: dpos {:.4} m  drot {:.3}°",
            dpos,
            drot.to_degrees()
        ));
    }

    // --- Hold the peak target to measure settle time ---
    let anim_hand = anim_wave.worlds[asset.skeleton.find_by_name("hand_l").unwrap().id.index()].translation;
    let mut settle_s = None;
    let mut settled_pose = None;
    let hold_peak_dt = track.dt();
    let hold_peak_steps = (2.0 / hold_peak_dt).ceil() as u32;
    for j in 1..=hold_peak_steps {
        apply_clip(&mut track, &asset.skeleton, &wave_clip, WAVE_PHASE);
        track.step_once();
        let lag = (track.curr_pose.find("hand_l").unwrap().translation - anim_hand).length();
        if settle_s.is_none() && lag < 0.04 {
            settle_s = Some(j as f32 * hold_peak_dt);
            settled_pose = Some(track.curr_pose.clone());
        }
    }
    let held_peak_pose = settled_pose.unwrap_or_else(|| track.curr_pose.clone());
    let lag_2s = (track.curr_pose.find("hand_l").unwrap().translation - anim_hand).length();
    let held_lag = (held_peak_pose.find("hand_l").unwrap().translation - anim_hand).length();
    write_pose(
        &opts.out.join("02b-held-peak.json"),
        "held peak target (first lag < 4 cm, or the 2 s pose if already there at the phase snapshot)",
        track.time,
        &held_peak_pose,
    )?;
    notes.push(format!(
        "held-peak: time to hand lag < 4 cm = {}, lag at that still = {:.4} m, lag after 2 s = {:.4} m",
        settle_s.map(|s| format!("{s:.3} s")).unwrap_or_else(|| "not reached".into()),
        held_lag,
        lag_2s
    ));

    // --- Motors-off control while the wave targets are still fed ---
    let mut limp = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: false,
            stance_enabled: false,
        },
    );
    let limp_secs = 1.2;
    let limp_steps = (limp_secs / limp.dt()).ceil() as u32;
    for i in 0..=limp_steps {
        let dt = limp.dt();
        apply_clip(&mut limp, &asset.skeleton, &wave_clip, i as f32 * dt);
        limp.step_once();
    }
    let limp_pose = limp.curr_pose.clone();
    write_pose(
        &opts.out.join("03-motors-off-during-wave.json"),
        "motors off while wave targets are fed",
        limp.time,
        &limp_pose,
    )?;

    // --- Recorded session: rest settle, wave, pointer grab during the wave, release ---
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
        notes: "arm_wave tracking + PointerGrab during the clip".into(),
    });

    let settle = 0.4;
    let ssteps = (settle / live.dt()).ceil() as u32;
    for i in 0..=ssteps {
        let dt = live.dt();
        apply_clip(&mut live, &asset.skeleton, &rest_clip, i as f32 * dt);
        live.step_once();
    }
    let wave_origin = live.time;

    // Play the wave up to the grab start (arm already raised).
    let grab_at = 0.70;
    let pre = (grab_at / live.dt()).ceil() as u32;
    for i in 0..=pre {
        let dt = live.dt();
        apply_clip(&mut live, &asset.skeleton, &wave_clip, i as f32 * dt);
        live.step_once();
    }

    let cam = ViewCamera::p001();
    let viewport = P001_VIEWPORT;
    let mut ptr = PointerGrab::default();
    let hand0 = live.curr_pose.find("hand_l").context("hand_l missing")?.translation;
    let screen0 = cam
        .project(hand0, viewport)
        .context("hand_l not on screen at wave grab start")?;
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
        .context("press on waved hand_l did not start a grab")?;
    anyhow::ensure!(ptr.grabbed_body() == Some("hand_l"), "expected left wrist");
    live.set_grab(Some(start_cmd));
    notes.push(format!(
        "grab during wave at clip t={:.2}s, hand_l ({:.3},{:.3},{:.3}) screen ({:.1},{:.1})",
        live.time - wave_origin,
        hand0.x, hand0.y, hand0.z, screen0.x, screen0.y
    ));

    let desired = hand0 + Vec3::new(0.08, 0.22, 0.12);
    let plane_n = cam.forward();
    let peak_world = desired - plane_n * plane_n.dot(desired - hand0);
    let screen_peak = cam
        .project(peak_world, viewport)
        .context("wave-grab peak not on screen")?;

    let grab_duration = 0.90;
    let mid_t = grab_duration * 0.55;
    let mut mid_pose = None;
    let gsteps = (grab_duration / live.dt()).ceil() as u32;
    let mut grab_jump = 0.0f32;
    let mut last = hand0;
    for i in 0..=gsteps {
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
        let clip_t = (live.time - wave_origin).max(0.0);
        apply_clip(&mut live, &asset.skeleton, &wave_clip, clip_t);
        live.step_once();
        let h = live.curr_pose.find("hand_l").unwrap().translation;
        grab_jump = grab_jump.max((h - last).length());
        last = h;
        if mid_pose.is_none() && t >= mid_t {
            mid_pose = Some(live.curr_pose.clone());
        }
    }
    anyhow::ensure!(
        grab_jump < 0.08,
        "wrist jumped {grab_jump:.3} m in one step during the wave grab"
    );
    notes.push(format!(
        "wave-grab max per-step wrist jump {grab_jump:.4} m (spring follow, not teleport)"
    ));
    let mid_pose = mid_pose.unwrap_or_else(|| live.curr_pose.clone());
    let peak_pose = live.curr_pose.clone();
    write_pose(&opts.out.join("04-wave-grab-mid.json"), "grab mid during wave", live.time, &mid_pose)?;
    write_pose(&opts.out.join("05-wave-grab-peak.json"), "grab peak during wave", live.time, &peak_pose)?;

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

    let after = 1.2;
    let asteps = (after / live.dt()).ceil() as u32;
    for _ in 0..=asteps {
        let clip_t = (live.time - wave_origin).max(0.0);
        apply_clip(&mut live, &asset.skeleton, &wave_clip, clip_t);
        live.step_once();
    }
    let released = live.curr_pose.clone();
    write_pose(&opts.out.join("06-wave-release.json"), "after release, still tracking clip", live.time, &released)?;
    notes.push(format!(
        "after release clip t={:.2}s, head dpos vs track-wave {:.4} m",
        live.time - wave_origin,
        (released.find("head").unwrap().translation
            - track_wave_pose.find("head").unwrap().translation)
            .length()
    ));

    let recording = live.recording.clone().context("recording missing")?;
    recording.save_json(opts.out.join("recording-anim.json"))?;
    live.timings.write_file(opts.out.join("timing-anim.log"))?;

    let (replay, replay_frames) = replay_session(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
        &recording,
    );
    replay.timings.write_file(opts.out.join("timing-anim-replay.log"))?;
    write_pose(
        &opts.out.join("07-wave-replay-final.json"),
        "replay final",
        replay.time,
        &replay.curr_pose,
    )?;

    let mut per_frame = Vec::new();
    for (live_f, replay_f) in recording.frames.iter().zip(replay_frames.iter()) {
        let live_buf = PoseBuffer {
            bodies: live_f.bodies.clone(),
        };
        per_frame.push(compare_poses(&live_buf, replay_f));
    }
    let compare = summarize_comparison(&per_frame);
    fs::write(
        opts.out.join("08-live-vs-replay.json"),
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
        target_path: "targets_from_clip (pose + ω_des + α_des) → joint-space PD with velocity/acceleration feedforward",
        blend: "none — motors track the clip the whole time; skinning uses the physics pose only",
        blender_used: false,
        wave_phase: WAVE_PHASE,
        physics_vs_anim_wave: wave_diffs,
        replay: Some(compare),
        notes,
    };
    fs::write(
        opts.out.join("anim-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    eprintln!(
        "anim sim done: {} steps @ {} Hz, mean {:.3} ms/step, kept_hz={}, max replay pos err {:.6} m",
        report.steps,
        report.physics_hz,
        report.mean_wall_ms,
        report.kept_target_hz,
        report.replay.as_ref().map(|r| r.max_position_error).unwrap_or(0.0)
    );

    if opts.render {
        let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
        let skel = |pose: &PoseBuffer| skeleton_pose_from_bodies(&asset.skeleton, &physics, pose);
        let jobs = vec![
            StillJob::from_pose(opts.out.join("00-anim-only-wave.png"), &asset.skeleton, &anim_wave),
            StillJob::from_pose(opts.out.join("01-physics-track-rest.png"), &asset.skeleton, &skel(&hold_pose)),
            StillJob::from_pose(opts.out.join("02-physics-track-wave.png"), &asset.skeleton, &skel(&track_wave_pose)),
            StillJob::from_pose(opts.out.join("02b-held-peak.png"), &asset.skeleton, &skel(&held_peak_pose)),
            StillJob::from_pose(opts.out.join("03-motors-off-during-wave.png"), &asset.skeleton, &skel(&limp_pose)),
            StillJob::from_pose(opts.out.join("04-wave-grab-mid.png"), &asset.skeleton, &skel(&mid_pose)),
            StillJob::from_pose(opts.out.join("05-wave-grab-peak.png"), &asset.skeleton, &skel(&peak_pose)),
            StillJob::from_pose(opts.out.join("06-wave-release.png"), &asset.skeleton, &skel(&released)),
            StillJob::from_pose(opts.out.join("07-wave-replay-final.png"), &asset.skeleton, &skel(&replay.curr_pose)),
        ];
        eprintln!("rendering {} anim stills with Bevy…", jobs.len());
        render_stills(RenderConfig {
            asset_dir,
            gltf_file,
            width: 1280,
            height: 720,
            ground_y: physics.ground_y,
            look_at: if opts.vita_front_camera { VITA_LOOK_AT } else { P001_LOOK_AT },
            camera_eye: if opts.vita_front_camera { VITA_CAMERA_EYE } else { P001_CAMERA_EYE },
            jobs,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        eprintln!("anim stills written under {}", opts.out.display());
    }
    Ok(())
}

/// Bevy's glTF loader accepts `.glb` / `.gltf`, not `.vrm`. VRM 0.x is a GLB
/// container; copy it next to the stills as `_scene.glb` so the preview can
/// load it without touching the samples folder or vam-lite originals.
fn stage_render_asset(asset_path: &Path, out: &Path) -> Result<(PathBuf, String)> {
    let ext = asset_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "glb" || ext == "gltf" {
        let dir = asset_path.parent().unwrap().to_path_buf();
        let name = asset_path.file_name().unwrap().to_string_lossy().into_owned();
        return Ok((dir, name));
    }
    fs::create_dir_all(out)?;
    let dest = out.join("_scene.glb");
    fs::copy(asset_path, &dest)
        .with_context(|| format!("copy {} -> {}", asset_path.display(), dest.display()))?;
    Ok((out.to_path_buf(), "_scene.glb".into()))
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
