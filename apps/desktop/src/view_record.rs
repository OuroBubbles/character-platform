//! Kinematic clip recording and PNG export from the live viewer.
//!
//! Stays on the accepted view-play / ClipPlayer path (Vita `arm_wave`, full
//! raise). Official stills inject Record/Stop/Play/Export through the same
//! functions as the live keys. This is product output, not physics/Rapier
//! recording, and not the official preview-capture tooling itself.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_HEIGHT, P001_WIDTH,
};
use character_core::{ClipPlayer, Skeleton, SkeletonPose, ARM_WAVE_MID, ARM_WAVE_PEAK};
use character_import_gltf::import_gltf;
use character_recording::{ClipRecording, CLIP_RECORDING_KIND, CLIP_RECORDING_SCHEMA_VERSION};
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};

/// Coarse sample times for the accepted first-slice recording (7 frames at 0.15 s).
const RECORD_SAMPLE_TIMES: &[f32] = &[0.00, 0.15, 0.30, 0.45, 0.60, 0.75, 0.90];

/// Every 2 ticks at 120 Hz = 60 fps. Inclusive 0.00..=0.90 s is 55 frames.
const DENSE_FPS: f32 = 60.0;
const DENSE_TICKS_PER_FRAME: u32 = 2;

/// Accepted first-slice uncaptioned mid/peak, for family confirmation only (never written).
const ACCEPTED_RECORD_MID: &str =
    "/workspace/character-platform-preview-p001-record/frames/03.png";
const ACCEPTED_RECORD_PEAK: &str =
    "/workspace/character-platform-preview-p001-record/frames/06.png";

pub struct RecordViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub clip: String,
    pub capture: bool,
    /// Denser export (60 fps / every 2 ticks) plus ffmpeg encode when available.
    pub dense: bool,
}

fn dense_sample_times() -> Vec<f32> {
    let n = (ARM_WAVE_PEAK * DENSE_FPS).round() as i32;
    (0..=n)
        .map(|i| {
            let t = i as f32 / DENSE_FPS;
            if (t - ARM_WAVE_MID).abs() < 1e-3 {
                ARM_WAVE_MID
            } else if (t - ARM_WAVE_PEAK).abs() < 1e-3 {
                ARM_WAVE_PEAK
            } else {
                t
            }
        })
        .collect()
}

fn sample_times_for(dense: bool) -> Vec<f32> {
    if dense {
        dense_sample_times()
    } else {
        RECORD_SAMPLE_TIMES.to_vec()
    }
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct Player(ClipPlayer);

#[derive(Resource)]
struct Rig(OrbitRig);

#[derive(Resource)]
struct Pointer {
    orbit_down: bool,
    pan_down: bool,
}

#[derive(Resource)]
struct CaptureEnabled(bool);

#[derive(Resource, Clone, Copy)]
struct HandStats {
    rest_y: f32,
    mid_y: f32,
    peak_y: f32,
}

/// Bundled paths and labels so capture/key systems stay under Bevy's 16-param limit.
#[derive(Resource)]
struct RecordCtx {
    out: PathBuf,
    rec_path: PathBuf,
    asset: String,
    clip: String,
    character: String,
    front: OrbitRig,
    hand_index: usize,
    hands: HandStats,
    dense: bool,
    sample_times: Vec<f32>,
    encode_fps: f32,
}

/// When `Some`, the window displays this pose (restored from a recording
/// sample) instead of sampling the live ClipPlayer.
#[derive(Resource)]
struct DisplayedPose(Option<SkeletonPose>);

#[derive(Resource)]
struct Recorder {
    active: bool,
    recording: ClipRecording,
}

#[derive(Resource)]
struct Playback {
    playing: bool,
    index: usize,
    wait: f32,
}

#[derive(Resource)]
struct ExportJob {
    pending: Vec<(usize, PathBuf)>,
    wait: u32,
    shooting: bool,
}


#[derive(Clone, Copy)]
enum CaptureOp {
    Stop,
    Play,
    Pause,
    SetRigFront,
    RecordStart,
    /// Tick the live ClipPlayer to `time`, sampling the recording along the way.
    PlayUntil(f32),
    RecordStop,
    LoadRecording,
    ApplySample(&'static str),
    ExportFrame(&'static str),
    Shot(&'static str),
    /// Export every stored sample as numbered uncaptioned PNGs (same path as the E key).
    ExportAll,
    /// Encode the exported sequence with an already-installed ffmpeg (same path as the V key).
    EncodeVideo,
}

#[derive(Resource)]
struct CaptureScript {
    ops: Vec<CaptureOp>,
    index: usize,
    wait: u32,
    phase: CapturePhase,
    shots: Vec<CapturedShot>,
    live_peak_hand_y: Option<f32>,
    playback_peak_hand_y: Option<f32>,
    export_index: usize,
    video: Option<VideoInfo>,
    dense: bool,
}

#[derive(Clone, Serialize)]
struct VideoInfo {
    path: String,
    encoder: String,
    codec: String,
    fps: f32,
    duration_s: f32,
    width: u32,
    height: u32,
    size_bytes: u64,
    frame_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CapturePhase {
    Apply,
    Wait,
    Shoot,
    After,
    DoneWait,
}

#[derive(Clone, Serialize)]
struct CapturedShot {
    name: String,
    time: f32,
    source: String,
    hand_l_y: f32,
    eye: [f32; 3],
}

#[derive(Serialize)]
struct RecordReport {
    command: String,
    asset: String,
    clip: String,
    method: String,
    input: String,
    recording_file: String,
    recording_kind: String,
    recording_schema_version: u32,
    start: f32,
    end: f32,
    sample_times: Vec<f32>,
    exported_frames: Vec<String>,
    hand_rest_y: f32,
    hand_mid_y: f32,
    hand_peak_y: f32,
    hand_peak_dy_m: f32,
    mid_time: f32,
    peak_time: f32,
    live_peak_hand_y: Option<f32>,
    playback_peak_hand_y: Option<f32>,
    live_vs_playback_peak_bit_identical: Option<bool>,
    export_fps: f32,
    export_frame_count: usize,
    mid_export_frame: Option<String>,
    peak_export_frame: Option<String>,
    mid_vs_accepted_bit_identical: Option<bool>,
    peak_vs_accepted_bit_identical: Option<bool>,
    video: Option<VideoInfo>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: RecordViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    std::fs::create_dir_all(opts.out.join("frames"))?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-record: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
    let character_id = if vita { "vita" } else { "mpfb2" };
    let clip = asset
        .animation(&opts.clip)
        .cloned()
        .with_context(|| format!("no clip named '{}' on {}", opts.clip, asset_path.display()))?;
    let skeleton = asset.skeleton;
    let duration = clip.duration;
    let mut player = ClipPlayer::new(clip);
    player.stop();

    let hand = skeleton
        .find_by_name("hand_l")
        .context("character has no hand_l")?;
    let hand_index = hand.id.index();
    let rest_pose = SkeletonPose::rest(&skeleton);
    let hand_rest_y = rest_pose.worlds[hand_index].translation.y;
    player.seek_mark("mid");
    let hand_mid_y = player.sample(&skeleton).worlds[hand_index].translation.y;
    player.seek_mark("peak");
    let hand_peak_y = player.sample(&skeleton).worlds[hand_index].translation.y;
    player.stop();
    eprintln!(
        "view-record: clip '{}' {:.2}s, left hand y rest {:.3} mid@{:.2}s {:.3} peak@{:.2}s {:.3} (peak dy {:.1} cm)",
        opts.clip,
        duration,
        hand_rest_y,
        ARM_WAVE_MID,
        hand_mid_y,
        ARM_WAVE_PEAK,
        hand_peak_y,
        (hand_peak_y - hand_rest_y) * 100.0
    );
    if hand_peak_y - hand_rest_y < 0.15 {
        anyhow::bail!(
            "authored {} peak does not raise the left hand enough (dy {:.3} m); refusing a half-raise",
            opts.clip,
            hand_peak_y - hand_rest_y
        );
    }

    let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
    let ground_y = asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let (front_eye, look) = default_front(vita);
    let front_rig = OrbitRig::from_eye_look(front_eye, look);
    let rec_path = opts.out.join("clip-recording.json");
    let times = sample_times_for(opts.dense);
    let encode_fps = if opts.dense { DENSE_FPS } else { 1.0 / 0.15 };
    let script = if opts.dense {
        vec![
            CaptureOp::Stop,
            CaptureOp::SetRigFront,
            CaptureOp::RecordStart,
            CaptureOp::Play,
            CaptureOp::PlayUntil(ARM_WAVE_PEAK),
            CaptureOp::Pause,
            CaptureOp::RecordStop,
            CaptureOp::Stop,
            CaptureOp::LoadRecording,
            CaptureOp::ExportAll,
            CaptureOp::EncodeVideo,
        ]
    } else {
        vec![
            CaptureOp::Stop,
            CaptureOp::SetRigFront,
            CaptureOp::RecordStart,
            CaptureOp::Play,
            CaptureOp::PlayUntil(ARM_WAVE_PEAK),
            CaptureOp::Pause,
            CaptureOp::Shot("live-peak-front.png"),
            CaptureOp::RecordStop,
            CaptureOp::Stop,
            CaptureOp::LoadRecording,
            CaptureOp::ApplySample("rest"),
            CaptureOp::ExportFrame("frames/00.png"),
            CaptureOp::Shot("00-rest-front.png"),
            CaptureOp::ApplySample("frame015"),
            CaptureOp::ExportFrame("frames/01.png"),
            CaptureOp::ApplySample("frame030"),
            CaptureOp::ExportFrame("frames/02.png"),
            CaptureOp::ApplySample("mid"),
            CaptureOp::ExportFrame("frames/03.png"),
            CaptureOp::Shot("01-mid-front.png"),
            CaptureOp::ApplySample("frame060"),
            CaptureOp::ExportFrame("frames/04.png"),
            CaptureOp::ApplySample("frame075"),
            CaptureOp::ExportFrame("frames/05.png"),
            CaptureOp::ApplySample("peak"),
            CaptureOp::ExportFrame("frames/06.png"),
            CaptureOp::Shot("02-peak-front.png"),
        ]
    };

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        if opts.dense {
            "character-platform — view-record-r2 (R record, T stop, P play, E export, V encode, Space clip, LMB orbit, Esc quit)"
        } else {
            "character-platform — view-record (R record, T stop, P play recording, E export, V encode, Space clip, LMB orbit, Esc quit)"
        },
        P001_WIDTH,
        P001_HEIGHT,
        asset_dir,
    ));
    add_preview_scene(
        &mut app,
        gltf_file,
        ground_y,
        bvec3(front_eye),
        bvec3(look),
    );
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(Player(player))
        .insert_resource(Rig(front_rig))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(RecordCtx {
            out: opts.out.clone(),
            rec_path: rec_path.clone(),
            asset: asset_path.to_string_lossy().into(),
            clip: opts.clip.clone(),
            character: character_id.into(),
            front: front_rig,
            hand_index,
            hands: HandStats {
                rest_y: hand_rest_y,
                mid_y: hand_mid_y,
                peak_y: hand_peak_y,
            },
            dense: opts.dense,
            sample_times: times,
            encode_fps,
        })
        .insert_resource(DisplayedPose(None))
        .insert_resource(Recorder {
            active: false,
            recording: ClipRecording::new(
                character_id,
                asset_path.to_string_lossy().as_ref(),
                &opts.clip,
                0.0,
                ARM_WAVE_PEAK,
            ),
        })
        .insert_resource(Playback {
            playing: false,
            index: 0,
            wait: 0.0,
        })
        .insert_resource(ExportJob {
            pending: Vec::new(),
            wait: 0,
            shooting: false,
        })
        .insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
            live_peak_hand_y: None,
            playback_peak_hand_y: None,
            export_index: 0,
            video: None,
            dense: opts.dense,
        })
        .add_systems(
            Update,
            (
                tick_player,
                tick_playback,
                drive_live_export,
                handle_mouse,
                handle_keys,
                apply_pose_and_camera,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-record capture: injected Record/Stop/Play/Export{} through the same functions as the live keys (not a human keypress). stills under {}",
            if opts.dense { "/Encode" } else { "" },
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-record: R starts a recording, T (or R again) stops and writes {}, P plays it back from stored poses, E exports a PNG sequence under frames/, V encodes a video with ffmpeg if installed. Space plays the live clip, 0 rest, 1 mid, 2 peak. LMB orbit, RMB pan, Esc quits.",
            rec_path.display()
        );
    }
    app.run();
    Ok(())
}

fn sample_label(time: f32) -> String {
    if (time - 0.0).abs() < 1e-3 {
        "rest".into()
    } else if (time - ARM_WAVE_MID).abs() < 1e-3 {
        "mid".into()
    } else if (time - ARM_WAVE_PEAK).abs() < 1e-3 {
        "peak".into()
    } else {
        format!("frame{:03}", (time * 100.0).round() as i32)
    }
}

fn hand_y(skeleton: &Skeleton, pose: &SkeletonPose, hand_index: usize) -> f32 {
    pose.worlds
        .get(hand_index)
        .map(|t| t.translation.y)
        .or_else(|| {
            skeleton
                .find_by_name("hand_l")
                .and_then(|h| pose.worlds.get(h.id.index()))
                .map(|t| t.translation.y)
        })
        .unwrap_or(0.0)
}

fn push_current_sample(
    rec: &mut ClipRecording,
    player: &ClipPlayer,
    skeleton: &Skeleton,
    hand_index: usize,
    label: Option<&str>,
) {
    let pose = player.sample(skeleton);
    let y = hand_y(skeleton, &pose, hand_index);
    let label = label
        .map(|s| s.to_string())
        .unwrap_or_else(|| sample_label(player.time));
    rec.push_sample(player.time, label, pose, Some(y));
}

fn record_tick_until(
    player: &mut ClipPlayer,
    rec: &mut ClipRecording,
    skeleton: &Skeleton,
    hand_index: usize,
    times: &[f32],
    target: f32,
) {
    let dt = 1.0 / 120.0;
    let mut guard = 0;
    let mut grid: Vec<f32> = times
        .iter()
        .copied()
        .filter(|t| *t <= target + 1e-4)
        .collect();
    // Keep any earlier samples; only fill times we don't have yet.
    grid.retain(|t| rec.sample_at(*t).is_none());
    player.play();
    while player.time + 1e-4 < target && guard < 10_000 {
        player.tick(dt);
        guard += 1;
        let mut i = 0;
        while i < grid.len() {
            if player.time + 1e-4 >= grid[i] {
                let mark = grid[i];
                player.seek(mark);
                push_current_sample(rec, player, skeleton, hand_index, None);
                grid.remove(i);
                player.play();
            } else {
                i += 1;
            }
        }
    }
    player.seek(target);
    player.pause();
    push_current_sample(rec, player, skeleton, hand_index, None);
    eprintln!(
        "view-record: play-until t={target:.3}s ({} ticks, {} samples)",
        guard,
        rec.samples.len()
    );
}

fn apply_named_sample(
    rec: &ClipRecording,
    name: &str,
    player: &mut ClipPlayer,
    skeleton: &Skeleton,
    displayed: &mut Option<SkeletonPose>,
) -> Result<(), String> {
    let sample = rec
        .sample_named(name)
        .ok_or_else(|| format!("recording has no sample labeled '{name}'"))?;
    ClipRecording::restore_player(player, sample);
    *displayed = Some(ClipRecording::restored_pose(sample, skeleton));
    Ok(())
}

fn tick_player(
    time: Res<Time>,
    capture: Res<CaptureEnabled>,
    mut player: ResMut<Player>,
    mut recorder: ResMut<Recorder>,
    mut displayed: ResMut<DisplayedPose>,
    skeleton: Res<SharedSkeleton>,
    ctx: Res<RecordCtx>,
    playback: Res<Playback>,
    export: Res<ExportJob>,
) {
    if capture.0 || playback.playing || !export.pending.is_empty() || export.shooting {
        return;
    }
    if !player.0.playing {
        return;
    }
    displayed.0 = None;
    let before = player.0.time;
    player.0.tick(time.delta_secs());
    if recorder.active {
        // Live recording: sample on the official grid when the playhead crosses it.
        for t in ctx.sample_times.iter().copied() {
            if before < t - 1e-4 && player.0.time + 1e-4 >= t {
                let now = player.0.time;
                player.0.seek(t);
                push_current_sample(
                    &mut recorder.recording,
                    &player.0,
                    &skeleton.0,
                    ctx.hand_index,
                    None,
                );
                player.0.seek(now);
                player.0.play();
            }
        }
    }
}

fn tick_playback(
    time: Res<Time>,
    capture: Res<CaptureEnabled>,
    mut playback: ResMut<Playback>,
    recorder: Res<Recorder>,
    mut player: ResMut<Player>,
    mut displayed: ResMut<DisplayedPose>,
    skeleton: Res<SharedSkeleton>,
    ctx: Res<RecordCtx>,
) {
    if capture.0 || !playback.playing {
        return;
    }
    playback.wait -= time.delta_secs();
    if playback.wait > 0.0 {
        return;
    }
    if playback.index >= recorder.recording.samples.len() {
        playback.playing = false;
        eprintln!("view-record: playback finished");
        return;
    }
    let sample = &recorder.recording.samples[playback.index];
    ClipRecording::restore_player(&mut player.0, sample);
    displayed.0 = Some(ClipRecording::restored_pose(sample, &skeleton.0));
    eprintln!(
        "view-record: playback sample {} t={:.3}s label={}",
        playback.index, sample.time, sample.label
    );
    playback.index += 1;
    playback.wait = if ctx.dense { 1.0 / DENSE_FPS } else { 0.15 };
}

fn drive_live_export(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    mut export: ResMut<ExportJob>,
    recorder: Res<Recorder>,
    mut player: ResMut<Player>,
    mut displayed: ResMut<DisplayedPose>,
    skeleton: Res<SharedSkeleton>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
) {
    if capture.0 || !ready.0 || !acc.ready {
        return;
    }
    if export.pending.is_empty() && !export.shooting {
        return;
    }
    if export.wait > 0 {
        export.wait -= 1;
        return;
    }
    if export.shooting {
        export.shooting = false;
        return;
    }
    let Some((idx, path)) = export.pending.first().cloned() else {
        return;
    };
    let Some(sample) = recorder.recording.samples.get(idx) else {
        export.pending.remove(0);
        return;
    };
    ClipRecording::restore_player(&mut player.0, sample);
    displayed.0 = Some(ClipRecording::restored_pose(sample, &skeleton.0));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path.clone()));
    eprintln!(
        "view-record: export {} t={:.3}s {}",
        path.display(),
        sample.time,
        sample.label
    );
    export.pending.remove(0);
    export.shooting = true;
    export.wait = 10;
}

fn handle_mouse(
    capture: Res<CaptureEnabled>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut motion: EventReader<MouseMotion>,
    mut wheel: EventReader<MouseWheel>,
    mut pointer: ResMut<Pointer>,
    mut rig: ResMut<Rig>,
) {
    if capture.0 {
        motion.clear();
        wheel.clear();
        return;
    }
    pointer.orbit_down = buttons.pressed(MouseButton::Left)
        && !buttons.pressed(MouseButton::Right)
        && !buttons.pressed(MouseButton::Middle);
    pointer.pan_down = buttons.pressed(MouseButton::Right) || buttons.pressed(MouseButton::Middle);
    let mut dyaw = 0.0;
    let mut dpitch = 0.0;
    let mut pdx = 0.0;
    let mut pdy = 0.0;
    for ev in motion.read() {
        if pointer.orbit_down {
            dyaw -= ev.delta.x * 0.005;
            dpitch += ev.delta.y * 0.005;
        } else if pointer.pan_down {
            pdx -= ev.delta.x * 0.0025;
            pdy += ev.delta.y * 0.0025;
        }
    }
    if dyaw != 0.0 || dpitch != 0.0 {
        rig.0.orbit(dyaw, dpitch);
    }
    if pdx != 0.0 || pdy != 0.0 {
        rig.0.pan(pdx, pdy);
    }
    for ev in wheel.read() {
        let delta = match ev.unit {
            bevy::input::mouse::MouseScrollUnit::Line => ev.y,
            bevy::input::mouse::MouseScrollUnit::Pixel => ev.y / 80.0,
        };
        if delta != 0.0 {
            rig.0.dolly(1.0 - delta * 0.08);
        }
    }
}

fn stop_and_save(
    recorder: &mut Recorder,
    player: &ClipPlayer,
    skeleton: &Skeleton,
    hand_index: usize,
    path: &Path,
) -> Result<()> {
    if recorder.recording.samples.is_empty() {
        push_current_sample(
            &mut recorder.recording,
            player,
            skeleton,
            hand_index,
            Some("rest"),
        );
    }
    recorder.active = false;
    recorder
        .recording
        .save_json(path)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!(
        "view-record: wrote kind={} schema={} clip={} samples={} {}→{}s → {}",
        recorder.recording.kind,
        recorder.recording.schema_version,
        recorder.recording.clip_name,
        recorder.recording.samples.len(),
        recorder.recording.start,
        recorder.recording.end,
        path.display()
    );
    Ok(())
}

fn handle_keys(
    capture: Res<CaptureEnabled>,
    keys: Res<ButtonInput<KeyCode>>,
    mut player: ResMut<Player>,
    mut rig: ResMut<Rig>,
    ctx: Res<RecordCtx>,
    mut recorder: ResMut<Recorder>,
    mut playback: ResMut<Playback>,
    mut export: ResMut<ExportJob>,
    mut displayed: ResMut<DisplayedPose>,
    skeleton: Res<SharedSkeleton>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::KeyR) {
        if recorder.active {
            if let Err(e) = stop_and_save(
                &mut recorder,
                &player.0,
                &skeleton.0,
                ctx.hand_index,
                &ctx.rec_path,
            ) {
                eprintln!("view-record stop: {e:#}");
            }
        } else {
            recorder.recording = ClipRecording::new(
                ctx.character.clone(),
                ctx.asset.clone(),
                ctx.clip.clone(),
                player.0.time,
                player.0.clip.duration,
            );
            recorder.active = true;
            playback.playing = false;
            displayed.0 = None;
            push_current_sample(
                &mut recorder.recording,
                &player.0,
                &skeleton.0,
                ctx.hand_index,
                None,
            );
            eprintln!("view-record: recording started at t={:.3}s", player.0.time);
        }
    }
    if keys.just_pressed(KeyCode::KeyT) {
        if recorder.active || !recorder.recording.samples.is_empty() {
            if let Err(e) = stop_and_save(
                &mut recorder,
                &player.0,
                &skeleton.0,
                ctx.hand_index,
                &ctx.rec_path,
            ) {
                eprintln!("view-record stop: {e:#}");
            }
        }
    }
    if keys.just_pressed(KeyCode::KeyP) {
        if recorder.recording.samples.is_empty() && ctx.rec_path.exists() {
            match ClipRecording::load_json(&ctx.rec_path) {
                Ok(loaded) => recorder.recording = loaded,
                Err(e) => eprintln!("view-record load: {e}"),
            }
        }
        if recorder.recording.samples.is_empty() {
            eprintln!("view-record: nothing to play back (record and stop first)");
        } else {
            playback.playing = true;
            playback.index = 0;
            playback.wait = 0.0;
            player.0.pause();
            eprintln!(
                "view-record: playing back {} samples from stored poses",
                recorder.recording.samples.len()
            );
        }
    }
    if keys.just_pressed(KeyCode::KeyE) {
        if recorder.recording.samples.is_empty() && ctx.rec_path.exists() {
            match ClipRecording::load_json(&ctx.rec_path) {
                Ok(loaded) => recorder.recording = loaded,
                Err(e) => eprintln!("view-record load: {e}"),
            }
        }
        if recorder.recording.samples.is_empty() {
            eprintln!("view-record: nothing to export");
        } else {
            let frames = ctx.out.join("frames");
            let _ = std::fs::create_dir_all(&frames);
            export.pending = recorder
                .recording
                .samples
                .iter()
                .enumerate()
                .map(|(i, _)| (i, frames.join(format!("{i:02}.png"))))
                .collect();
            export.wait = 2;
            export.shooting = false;
            playback.playing = false;
            eprintln!(
                "view-record: exporting {} frames under {}",
                export.pending.len(),
                frames.display()
            );
        }
    }
    if keys.just_pressed(KeyCode::KeyV) {
        let frames = ctx.out.join("frames");
        let dest = ctx.out.join("arm_wave.mp4");
        match encode_video(&frames, &dest, ctx.encode_fps) {
            Ok(info) => eprintln!(
                "view-record: encoded {} ({:.3}s @ {:.3} fps, {} bytes, codec {})",
                info.path, info.duration_s, info.fps, info.size_bytes, info.codec
            ),
            Err(e) => eprintln!("view-record encode: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyL) {
        match ClipRecording::load_json(&ctx.rec_path) {
            Ok(loaded) => {
                recorder.recording = loaded;
                recorder.active = false;
                eprintln!(
                    "view-record: loaded {} samples from {}",
                    recorder.recording.samples.len(),
                    ctx.rec_path.display()
                );
            }
            Err(e) => eprintln!("view-record load: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        playback.playing = false;
        displayed.0 = None;
        player.0.toggle();
        eprintln!(
            "view-record: clip {} at t={:.3}s",
            if player.0.playing { "play" } else { "pause" },
            player.0.time
        );
    }
    if keys.just_pressed(KeyCode::Digit0) {
        playback.playing = false;
        displayed.0 = None;
        player.0.stop();
        rig.0 = ctx.front;
        eprintln!("view-record: seek rest");
    }
    if keys.just_pressed(KeyCode::Digit1) {
        playback.playing = false;
        displayed.0 = None;
        player.0.seek_mark("mid");
        player.0.pause();
        eprintln!("view-record: seek mid t={:.3}s", player.0.time);
    }
    if keys.just_pressed(KeyCode::Digit2) {
        playback.playing = false;
        displayed.0 = None;
        player.0.seek_mark("peak");
        player.0.pause();
        eprintln!("view-record: seek peak t={:.3}s", player.0.time);
    }
    if keys.just_pressed(KeyCode::ArrowLeft) || keys.just_pressed(KeyCode::Comma) {
        playback.playing = false;
        displayed.0 = None;
        let t = player.0.time - 0.05;
        player.0.seek(t);
        player.0.pause();
    }
    if keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::Period) {
        playback.playing = false;
        displayed.0 = None;
        let t = player.0.time + 0.05;
        player.0.seek(t);
        player.0.pause();
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    player: Res<Player>,
    displayed: Res<DisplayedPose>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let owned;
    let pose = if let Some(p) = displayed.0.as_ref() {
        p
    } else {
        owned = player.0.sample(&skeleton.0);
        &owned
    };
    apply_skeleton_pose(&skeleton.0, pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    ctx: Res<RecordCtx>,
    skeleton: Res<SharedSkeleton>,
    mut script: ResMut<CaptureScript>,
    mut player: ResMut<Player>,
    mut rig: ResMut<Rig>,
    mut recorder: ResMut<Recorder>,
    mut displayed: ResMut<DisplayedPose>,
    mut exit: EventWriter<AppExit>,
) {
    if !capture.0 {
        return;
    }
    if !ready.0 || !acc.ready {
        return;
    }
    if script.phase == CapturePhase::DoneWait {
        if script.wait > 0 {
            script.wait -= 1;
            return;
        }
        finalize(
            &ctx.out,
            &ctx.asset,
            &ctx.clip,
            &ctx.rec_path,
            &ctx.hands,
            &recorder,
            &script,
        );
        exit.write(AppExit::Success);
        return;
    }
    if script.index >= script.ops.len() {
        script.phase = CapturePhase::DoneWait;
        script.wait = 14;
        return;
    }
    match script.phase {
        CapturePhase::Apply => {
            while script.index < script.ops.len() {
                match &script.ops[script.index] {
                    CaptureOp::Stop => {
                        player.0.stop();
                        displayed.0 = None;
                        script.index += 1;
                    }
                    CaptureOp::Play => {
                        displayed.0 = None;
                        player.0.play();
                        script.index += 1;
                    }
                    CaptureOp::Pause => {
                        player.0.pause();
                        script.index += 1;
                    }
                    CaptureOp::SetRigFront => {
                        rig.0 = ctx.front;
                        script.index += 1;
                    }
                    CaptureOp::RecordStart => {
                        recorder.recording = ClipRecording::new(
                            ctx.character.clone(),
                            ctx.asset.clone(),
                            ctx.clip.clone(),
                            0.0,
                            ARM_WAVE_PEAK,
                        );
                        recorder.active = true;
                        displayed.0 = None;
                        player.0.stop();
                        push_current_sample(
                            &mut recorder.recording,
                            &player.0,
                            &skeleton.0,
                            ctx.hand_index,
                            Some("rest"),
                        );
                        eprintln!("view-record: record start at rest");
                        script.index += 1;
                    }
                    CaptureOp::PlayUntil(t) => {
                        let target = *t;
                        record_tick_until(
                            &mut player.0,
                            &mut recorder.recording,
                            &skeleton.0,
                            ctx.hand_index,
                            &ctx.sample_times,
                            target,
                        );
                        displayed.0 = None;
                        script.index += 1;
                    }
                    CaptureOp::RecordStop => {
                        if let Err(e) = stop_and_save(
                            &mut recorder,
                            &player.0,
                            &skeleton.0,
                            ctx.hand_index,
                            &ctx.rec_path,
                        ) {
                            eprintln!("view-record save: {e:#}");
                            exit.write(AppExit::from_code(2));
                            return;
                        }
                        script.index += 1;
                    }
                    CaptureOp::LoadRecording => {
                        match ClipRecording::load_json(&ctx.rec_path) {
                            Ok(loaded) => {
                                recorder.recording = loaded;
                                recorder.active = false;
                                eprintln!(
                                    "view-record: loaded kind={} schema={} {} samples from {}",
                                    recorder.recording.kind,
                                    recorder.recording.schema_version,
                                    recorder.recording.samples.len(),
                                    ctx.rec_path.display()
                                );
                                script.index += 1;
                            }
                            Err(e) => {
                                eprintln!("view-record load failed: {e}");
                                exit.write(AppExit::from_code(2));
                                return;
                            }
                        }
                    }
                    CaptureOp::ApplySample(name) => {
                        match apply_named_sample(
                            &recorder.recording,
                            name,
                            &mut player.0,
                            &skeleton.0,
                            &mut displayed.0,
                        ) {
                            Ok(()) => {
                                eprintln!(
                                    "view-record: apply sample '{name}' t={:.3}s (restore pose, not a tick from 0)",
                                    player.0.time
                                );
                                script.index += 1;
                            }
                            Err(e) => {
                                eprintln!("view-record: {e}");
                                exit.write(AppExit::from_code(2));
                                return;
                            }
                        }
                    }
                    CaptureOp::ExportAll => {
                        if script.export_index >= recorder.recording.samples.len() {
                            script.index += 1;
                            continue;
                        }
                        let sample = &recorder.recording.samples[script.export_index];
                        ClipRecording::restore_player(&mut player.0, sample);
                        displayed.0 = Some(ClipRecording::restored_pose(sample, &skeleton.0));
                        eprintln!(
                            "view-record: export-all {}/{} t={:.3}s {} (restore pose, not a tick from 0)",
                            script.export_index + 1,
                            recorder.recording.samples.len(),
                            sample.time,
                            sample.label
                        );
                        break;
                    }
                    CaptureOp::EncodeVideo => {
                        let frames = ctx.out.join("frames");
                        let dest = ctx.out.join("arm_wave.mp4");
                        match encode_video(&frames, &dest, ctx.encode_fps) {
                            Ok(info) => {
                                eprintln!(
                                    "view-record: encoded {} ({:.3}s @ {:.3} fps, {} bytes, codec {})",
                                    info.path, info.duration_s, info.fps, info.size_bytes, info.codec
                                );
                                script.video = Some(info);
                            }
                            Err(e) => {
                                eprintln!("view-record encode: {e}");
                            }
                        }
                        script.index += 1;
                    }
                    CaptureOp::ExportFrame(_) | CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() && script.export_index == 0 {
                18
            } else {
                8
            };
        }
        CapturePhase::Wait => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.phase = CapturePhase::Shoot;
        }
        CapturePhase::Shoot => {
            let path_buf;
            let (path, source, official) = match script.ops[script.index] {
                CaptureOp::ExportFrame(rel) => {
                    path_buf = ctx.out.join(rel);
                    (path_buf, "export", false)
                }
                CaptureOp::ExportAll => {
                    path_buf = ctx.out.join(format!("frames/{:02}.png", script.export_index));
                    (path_buf, "export", false)
                }
                CaptureOp::Shot(name) => (ctx.out.join(name), shot_source(name), true),
                _ => {
                    script.index += 1;
                    script.phase = CapturePhase::Apply;
                    return;
                }
            };
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path.clone()));
            let eye = rig.0.eye();
            let pose = displayed
                .0
                .clone()
                .unwrap_or_else(|| player.0.sample(&skeleton.0));
            let y = hand_y(&skeleton.0, &pose, ctx.hand_index);
            if official {
                script.shots.push(CapturedShot {
                    name: path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("shot")
                        .to_string(),
                    time: player.0.time,
                    source: source.into(),
                    hand_l_y: y,
                    eye: [eye.x, eye.y, eye.z],
                });
            }
            if source == "live" {
                script.live_peak_hand_y = Some(y);
            }
            if source == "playback" && path.file_name().and_then(|s| s.to_str()) == Some("02-peak-front.png")
            {
                script.playback_peak_hand_y = Some(y);
            }
            eprintln!(
                "view-record shot {} t={:.3}s hand_l_y={y:.3} source={source}",
                path.display(),
                player.0.time
            );
            script.phase = CapturePhase::After;
            script.wait = 12;
        }
        CapturePhase::After => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            if matches!(script.ops.get(script.index), Some(CaptureOp::ExportAll)) {
                script.export_index += 1;
                script.phase = CapturePhase::Apply;
                return;
            }
            script.index += 1;
            script.phase = CapturePhase::Apply;
        }
        CapturePhase::DoneWait => {}
    }
}

fn shot_source(name: &str) -> &'static str {
    if name.starts_with("live-") {
        "live"
    } else if name.starts_with("frames/") {
        "export"
    } else {
        "playback"
    }
}

fn finalize(
    out: &Path,
    asset: &str,
    clip: &str,
    rec_path: &Path,
    hands: &HandStats,
    recorder: &Recorder,
    script: &CaptureScript,
) {
    let rec = &recorder.recording;
    let exported: Vec<String> = (0..rec.samples.len())
        .map(|i| format!("frames/{i:02}.png"))
        .filter(|p| out.join(p).exists())
        .collect();
    let export_fps = if script.dense { DENSE_FPS } else { 1.0 / 0.15 };

    let mid_idx = rec.samples.iter().position(|s| {
        s.label.eq_ignore_ascii_case("mid") || (s.time - ARM_WAVE_MID).abs() < 1e-3
    });
    let peak_idx = rec.samples.iter().position(|s| {
        s.label.eq_ignore_ascii_case("peak") || (s.time - ARM_WAVE_PEAK).abs() < 1e-3
    });
    let rest_idx = rec.samples.iter().position(|s| {
        s.label.eq_ignore_ascii_case("rest") || (s.time - 0.0).abs() < 1e-3
    });
    let mid_frame = mid_idx.map(|i| format!("frames/{i:02}.png"));
    let peak_frame = peak_idx.map(|i| format!("frames/{i:02}.png"));
    let rest_frame = rest_idx.map(|i| format!("frames/{i:02}.png"));

    let mid_vs_accepted = mid_frame
        .as_ref()
        .and_then(|rel| files_identical(&out.join(rel), Path::new(ACCEPTED_RECORD_MID)));
    let peak_vs_accepted = peak_frame
        .as_ref()
        .and_then(|rel| files_identical(&out.join(rel), Path::new(ACCEPTED_RECORD_PEAK)));

    let live_raw = out.join("live-peak-front.png");
    let playback_raw = out.join("02-peak-front.png");
    let export_peak = peak_frame
        .as_ref()
        .map(|rel| out.join(rel))
        .unwrap_or_else(|| out.join("frames/06.png"));
    let live_vs_playback = if script.dense {
        None
    } else {
        files_identical(&live_raw, &playback_raw)
    };
    let _live_vs_export = if live_raw.exists() {
        files_identical(&live_raw, &export_peak)
    } else {
        None
    };

    if script.dense {
        if let Some(rel) = rest_frame.as_ref() {
            let _ = std::fs::copy(out.join(rel), out.join("00-rest-front.png"));
        }
        if let Some(rel) = mid_frame.as_ref() {
            let _ = std::fs::copy(out.join(rel), out.join("01-mid-front.png"));
        }
        if let Some(rel) = peak_frame.as_ref() {
            let _ = std::fs::copy(out.join(rel), out.join("02-peak-front.png"));
        }
        caption(
            &out.join("00-rest-front.png"),
            "dense export  rest  t=0.00s  (from stored pose, uncaptioned source in frames/)",
        );
        caption(
            &out.join("01-mid-front.png"),
            &format!(
                "dense export  mid-raise  t={:.2}s  (from stored pose)",
                ARM_WAVE_MID
            ),
        );
        caption(
            &out.join("02-peak-front.png"),
            &format!(
                "dense export  peak  t={:.2}s  (from stored pose)",
                ARM_WAVE_PEAK
            ),
        );
        let _ = composite_side_by_side(
            &out.join("00-rest-front.png"),
            &out.join("02-peak-front.png"),
            &out.join("03-compare-rest-vs-peak.png"),
            "dense export rest t=0",
            "dense export peak t=0.90s",
        );
        if let Some(rel) = peak_frame.as_ref() {
            let _ = composite_side_by_side(
                &out.join(rel),
                Path::new(ACCEPTED_RECORD_PEAK),
                &out.join("04-compare-peak-vs-accepted.png"),
                "r2 dense export peak",
                "accepted record frames/06.png",
            );
        }
        let mut step_paths: Vec<PathBuf> = Vec::new();
        let mut step_labels: Vec<String> = Vec::new();
        let n = rec.samples.len();
        let mut idxs: Vec<usize> = Vec::new();
        if let Some(i) = rest_idx {
            idxs.push(i);
        }
        for want in [6usize, 10, 20, 27, 40, 48] {
            if want < n && !idxs.contains(&want) {
                idxs.push(want);
            }
        }
        if let Some(i) = mid_idx {
            if !idxs.contains(&i) {
                idxs.push(i);
            }
        }
        if let Some(i) = peak_idx {
            if !idxs.contains(&i) {
                idxs.push(i);
            }
        }
        idxs.sort();
        for i in idxs {
            let rel = format!("frames/{i:02}.png");
            let path = out.join(&rel);
            if path.exists() {
                let t = rec.samples[i].time;
                step_labels.push(format!("{rel} t={t:.2}s"));
                step_paths.push(path);
            }
        }
        if !step_paths.is_empty() {
            let _ = contact_sheet(
                &step_paths,
                &step_labels,
                &out.join("05-export-steps.png"),
            );
        }
    } else {
        caption(
            &out.join("00-rest-front.png"),
            "recording playback  rest  t=0.00s  (stored pose, not a tick from 0)",
        );
        caption(
            &out.join("01-mid-front.png"),
            &format!(
                "recording playback  mid-raise  t={:.2}s  (stored pose)",
                ARM_WAVE_MID
            ),
        );
        caption(
            &out.join("02-peak-front.png"),
            &format!(
                "recording playback  peak  t={:.2}s  (stored pose)",
                ARM_WAVE_PEAK
            ),
        );
        if live_raw.exists() {
            caption(
                &live_raw,
                &format!(
                    "live tick  peak  t={:.2}s  (ClipPlayer::tick)",
                    ARM_WAVE_PEAK
                ),
            );
        }
        let _ = composite_side_by_side(
            &out.join("00-rest-front.png"),
            &out.join("02-peak-front.png"),
            &out.join("03-compare-rest-vs-peak.png"),
            "playback rest t=0",
            "playback peak t=0.90s",
        );
        let _ = composite_side_by_side(
            &live_raw,
            &out.join("02-peak-front.png"),
            &out.join("04-compare-live-vs-playback-peak.png"),
            "live tick peak",
            "played back from recording",
        );
    }

    let command = if script.dense {
        "view-record-r2".to_string()
    } else {
        "view-record".to_string()
    };
    let method = if script.dense {
        "Live Bevy window on the accepted view-record / ClipPlayer path. A dense ClipRecording (kind \"clip\", schema 1) samples the 0.00–0.90 s arm_wave raise every 2 ticks at 120 Hz (60 fps, 55 frames inclusive). Official capture ticks the live ClipPlayer, writes clip-recording.json, plays back with restore_player + stored pose, exports uncaptioned 1280×720 PNGs, then shells out to an already-installed ffmpeg for H.264 yuv420p mp4. No new Rust media dependency. No Rapier, no PD, no L3.".into()
    } else {
        "Live Bevy window on the accepted view-play / ClipPlayer path. A Bevy-free ClipRecording (kind \"clip\", schema 1) in character-recording stores clip name, start/end, and sampled pose times with the SkeletonPose at each sample. Official capture ticks the live ClipPlayer (same tick as the Space key) to record rest/mid/peak and in-between frames, writes clip-recording.json, then plays back by ClipRecording::restore_player + restored_pose — not by reticking from a blank player. Exported PNG frames are uncaptioned product output under frames/. No Rapier, no PD, no L3.".into()
    };
    let input = if script.dense {
        "Live without --capture: R starts a recording, T or R again stops and writes the file, P plays it back from stored poses, E exports a PNG sequence, V encodes with ffmpeg if installed, L loads the file, Space plays the live clip, 0 rest, 1 mid, 2 peak. Official capture injects Record/Stop/Play/Export/Encode through those same APIs, not a human keypress.".into()
    } else {
        "Live without --capture: R starts a recording, T or R again stops and writes the file, P plays it back from stored poses, E exports a PNG sequence, L loads the file, Space plays the live clip, 0 rest, 1 mid, 2 peak. Official capture injects Record/Stop/Play/Export through those same APIs, not a human keypress.".into()
    };

    let video_note = script
        .video
        .as_ref()
        .map(|v| {
            format!(
                "{} {:.3}s @ {:.3} fps, {} bytes",
                v.path, v.duration_s, v.fps, v.size_bytes
            )
        })
        .unwrap_or_else(|| "no encoder was available, or encode failed".into());
    let mut notes = vec![
        if script.dense {
            format!(
                "Dense uncaptioned export is {} frames at {:.0} fps (every {} ticks at 120 Hz) under frames/. Official 00/01/02 are captioned copies of rest/mid/peak from that export. 03 rest vs peak. 04 r2 peak vs accepted first-slice frames/06.png (bit-identical={:?}). 05 is a contact sheet of sampled export frames. mid vs accepted frames/03.png bit-identical={:?}. Video: {}.",
                exported.len(),
                export_fps,
                DENSE_TICKS_PER_FRAME,
                peak_vs_accepted,
                mid_vs_accepted,
                video_note
            )
        } else {
            format!(
                "00/01/02 are from playing back the saved recording (restore stored pose at stored time). Exported frames/00–06.png are uncaptioned product output. 03 rest vs peak. 04 live tick peak vs played-back peak (raw bit-identical={:?}; vs export peak bit-identical={:?}).",
                live_vs_playback, _live_vs_export
            )
        },
        format!(
            "kind={} schema={} (CLIP_RECORDING_KIND={CLIP_RECORDING_KIND}, CLIP_RECORDING_SCHEMA_VERSION={CLIP_RECORDING_SCHEMA_VERSION}). This is not the physics Recording format.",
            rec.kind, rec.schema_version
        ),
    ];
    if script.dense && script.video.is_none() {
        notes.push(
            "No video was written: ffmpeg (or an already-installed equivalent) was missing or encode failed. The denser PNG sequence is the product output.".into(),
        );
    }

    let report = RecordReport {
        command,
        asset: asset.into(),
        clip: clip.into(),
        method,
        input,
        recording_file: rec_path.display().to_string(),
        recording_kind: rec.kind.clone(),
        recording_schema_version: rec.schema_version,
        start: rec.start,
        end: rec.end,
        sample_times: rec.samples.iter().map(|s| s.time).collect(),
        exported_frames: exported.clone(),
        hand_rest_y: hands.rest_y,
        hand_mid_y: hands.mid_y,
        hand_peak_y: hands.peak_y,
        hand_peak_dy_m: hands.peak_y - hands.rest_y,
        mid_time: ARM_WAVE_MID,
        peak_time: ARM_WAVE_PEAK,
        live_peak_hand_y: script.live_peak_hand_y,
        playback_peak_hand_y: script.playback_peak_hand_y,
        live_vs_playback_peak_bit_identical: live_vs_playback,
        export_fps,
        export_frame_count: exported.len(),
        mid_export_frame: mid_frame,
        peak_export_frame: peak_frame,
        mid_vs_accepted_bit_identical: mid_vs_accepted,
        peak_vs_accepted_bit_identical: peak_vs_accepted,
        video: script.video.clone(),
        shots: script.shots.clone(),
        notes,
    };
    let _ = std::fs::write(
        out.join("record-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    eprintln!(
        "view-record stills written under {} (dense={}, mid_vs_accepted={:?}, peak_vs_accepted={:?}, video={})",
        out.display(),
        script.dense,
        mid_vs_accepted,
        peak_vs_accepted,
        script.video.as_ref().map(|v| v.path.as_str()).unwrap_or("none")
    );
}

fn files_identical(a: &Path, b: &Path) -> Option<bool> {
    let (Ok(x), Ok(y)) = (std::fs::read(a), std::fs::read(b)) else {
        return None;
    };
    Some(x == y)
}

fn caption(path: &Path, text: &str) {
    if !path.exists() {
        return;
    }
    const SCRIPT: &str = r#"
import sys
from PIL import Image, ImageDraw, ImageFont
path, text = sys.argv[1], sys.argv[2]
im = Image.open(path).convert("RGB")
bar = 32
canvas = Image.new("RGB", (im.width, im.height + bar), (28, 30, 36))
canvas.paste(im, (0, bar))
draw = ImageDraw.Draw(canvas)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 16)
except Exception:
    font = ImageFont.load_default()
draw.text((12, 7), text, fill=(235, 235, 235), font=font)
canvas.save(path)
"#;
    let _ = std::process::Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(path)
        .arg(text)
        .status();
}

fn find_encoder() -> Option<PathBuf> {
    for name in ["ffmpeg", "avconv"] {
        if let Ok(out) = std::process::Command::new("which").arg(name).output() {
            if out.status.success() {
                let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !p.is_empty() {
                    return Some(PathBuf::from(p));
                }
            }
        }
    }
    None
}

fn encode_video(frames_dir: &Path, dest: &Path, fps: f32) -> Result<VideoInfo, String> {
    let encoder = find_encoder().ok_or_else(|| {
        "no encoder was available (ffmpeg / avconv not on PATH); wrote the PNG sequence only"
            .to_string()
    })?;
    let pattern = frames_dir.join("%02d.png");
    if !frames_dir.join("00.png").exists() {
        return Err(format!("no exported frames under {}", frames_dir.display()));
    }
    let count = (0..1000)
        .take_while(|i| frames_dir.join(format!("{i:02}.png")).exists())
        .count();
    if count == 0 {
        return Err("no numbered PNG frames to encode".into());
    }
    let status = std::process::Command::new(&encoder)
        .args([
            "-y",
            "-framerate",
            &format!("{fps:.6}"),
            "-i",
            &pattern.to_string_lossy(),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
            "-movflags",
            "+faststart",
            "-an",
        ])
        .arg(dest)
        .output()
        .map_err(|e| format!("failed to spawn {}: {e}", encoder.display()))?;
    if !status.status.success() {
        let err = String::from_utf8_lossy(&status.stderr);
        let tail: String = err.chars().rev().take(800).collect::<String>().chars().rev().collect();
        return Err(format!(
            "ffmpeg failed (status {:?}): {}",
            status.status.code(),
            tail
        ));
    }
    if !dest.exists() {
        return Err(format!("{} was not written", dest.display()));
    }
    // Reject a renamed PNG or other non-mp4 container.
    let header = std::fs::read(dest).map_err(|e| e.to_string())?;
    if header.len() < 12 || &header[4..8] != b"ftyp" {
        return Err(format!(
            "{} does not look like an mp4 (missing ftyp box); refusing to report a broken container",
            dest.display()
        ));
    }
    let size_bytes = dest.metadata().map(|m| m.len()).unwrap_or(0);
    let (width, height, probed_fps, duration, nb) = probe_video(dest);
    Ok(VideoInfo {
        path: dest.display().to_string(),
        encoder: encoder.display().to_string(),
        codec: "libx264 / yuv420p".into(),
        fps: probed_fps.unwrap_or(fps),
        duration_s: duration.unwrap_or(count as f32 / fps),
        width: width.unwrap_or(1280),
        height: height.unwrap_or(720),
        size_bytes,
        frame_count: nb.unwrap_or(count),
    })
}

fn probe_video(path: &Path) -> (Option<u32>, Option<u32>, Option<f32>, Option<f32>, Option<usize>) {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,r_frame_rate,nb_frames,duration",
            "-show_entries",
            "format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .output();
    let Ok(out) = out else {
        return (None, None, None, None, None);
    };
    if !out.status.success() {
        return (None, None, None, None, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    let stream = v
        .get("streams")
        .and_then(|s| s.as_array())
        .and_then(|a| a.first());
    let width = stream
        .and_then(|s| s.get("width"))
        .and_then(|x| x.as_u64())
        .map(|x| x as u32);
    let height = stream
        .and_then(|s| s.get("height"))
        .and_then(|x| x.as_u64())
        .map(|x| x as u32);
    let fps = stream
        .and_then(|s| s.get("r_frame_rate"))
        .and_then(|x| x.as_str())
        .and_then(parse_rate);
    let nb = stream
        .and_then(|s| s.get("nb_frames"))
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse().ok());
    let duration = stream
        .and_then(|s| s.get("duration"))
        .and_then(|x| x.as_str())
        .and_then(|s| s.parse().ok())
        .or_else(|| {
            v.get("format")
                .and_then(|f| f.get("duration"))
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse().ok())
        });
    (width, height, fps, duration, nb)
}

fn parse_rate(s: &str) -> Option<f32> {
    if let Some((a, b)) = s.split_once('/') {
        let n: f32 = a.parse().ok()?;
        let d: f32 = b.parse().ok()?;
        if d.abs() > 1e-6 {
            return Some(n / d);
        }
    }
    s.parse().ok()
}

fn contact_sheet(paths: &[PathBuf], labels: &[String], dest: &Path) -> Result<(), String> {
    const SCRIPT: &str = r#"
import sys, json
from PIL import Image, ImageDraw, ImageFont
dest = sys.argv[1]
items = json.loads(sys.argv[2])
imgs = []
for it in items:
    im = Image.open(it["path"]).convert("RGB")
    imgs.append((im, it["label"]))
if not imgs:
    raise SystemExit("no images")
cell_w = 320
cell_h = int(imgs[0][0].height * cell_w / imgs[0][0].width)
bar = 22
cols = min(4, len(imgs))
rows = (len(imgs) + cols - 1) // cols
canvas = Image.new("RGB", (cols * cell_w, rows * (cell_h + bar)), (28, 30, 36))
draw = ImageDraw.Draw(canvas)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 13)
except Exception:
    font = ImageFont.load_default()
for i, (im, label) in enumerate(imgs):
    r, c = divmod(i, cols)
    thumb = im.resize((cell_w, cell_h), Image.Resampling.LANCZOS)
    x, y = c * cell_w, r * (cell_h + bar)
    canvas.paste(thumb, (x, y + bar))
    draw.text((x + 8, y + 4), label, fill=(235, 235, 235), font=font)
canvas.save(dest)
"#;
    let items: Vec<serde_json::Value> = paths
        .iter()
        .zip(labels.iter())
        .map(|(p, l)| serde_json::json!({"path": p, "label": l}))
        .collect();
    let payload = serde_json::to_string(&items).map_err(|e| e.to_string())?;
    let status = std::process::Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(dest)
        .arg(payload)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() && dest.exists() {
        Ok(())
    } else {
        Err(format!("contact sheet failed ({status})"))
    }
}
