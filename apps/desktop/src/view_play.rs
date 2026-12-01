//! Stage 1 live clip playback: kinematic sampling of an authored core clip
//! in the live view window. Not the physics `anim` / `interactive` window.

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
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};

pub struct PlayViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub clip: String,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct Player(ClipPlayer);

#[derive(Resource)]
struct Rig(OrbitRig);

#[derive(Resource, Clone, Copy)]
struct FrontRig(OrbitRig);

#[derive(Resource)]
struct Pointer {
    orbit_down: bool,
    pan_down: bool,
}

#[derive(Resource)]
struct OutDir(PathBuf);

#[derive(Resource)]
struct CaptureEnabled(bool);

#[derive(Resource)]
struct AssetLabel(String);

#[derive(Clone, Copy)]
enum CaptureOp {
    Stop,
    Play,
    Pause,
    SeekMark(&'static str),
    /// Advance the same `ClipPlayer::tick` the live window uses until `time`.
    PlayUntil(f32),
    SetRigFront,
    Orbit { dyaw: f32, dpitch: f32 },
    Shot(&'static str),
}

#[derive(Resource)]
struct CaptureScript {
    ops: Vec<CaptureOp>,
    index: usize,
    wait: u32,
    phase: CapturePhase,
    shots: Vec<CapturedShot>,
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
    playing: bool,
    eye: [f32; 3],
    look_at: [f32; 3],
    hand_l_y: f32,
}

#[derive(Serialize)]
struct PlayReport {
    command: String,
    asset: String,
    clip: String,
    duration: f32,
    method: String,
    input: String,
    hand_rest_y: f32,
    hand_mid_y: f32,
    hand_peak_y: f32,
    hand_peak_dy_m: f32,
    mid_time: f32,
    peak_time: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: PlayViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-play: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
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
    let rest_pose = SkeletonPose::rest(&skeleton);
    let hand_rest_y = rest_pose.worlds[hand.id.index()].translation.y;
    player.seek_mark("mid");
    let hand_mid_y = player.sample(&skeleton).worlds[hand.id.index()].translation.y;
    player.seek_mark("peak");
    let hand_peak_y = player.sample(&skeleton).worlds[hand.id.index()].translation.y;
    player.stop();
    eprintln!(
        "view-play: clip '{}' {:.2}s, left hand y rest {:.3} mid@{:.2}s {:.3} peak@{:.2}s {:.3} (peak dy {:.1} cm)",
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
    let orbit_yaw = if vita {
        -55.0_f32.to_radians()
    } else {
        55.0_f32.to_radians()
    };

    // Official script uses the same ClipPlayer play/tick/seek_mark/pause
    // functions as the live keys. Mid and peak are reached by ticking the
    // player, not by writing a pose straight into the still renderer.
    let script = vec![
        CaptureOp::Stop,
        CaptureOp::SetRigFront,
        CaptureOp::Shot("00-rest-front.png"),
        CaptureOp::Play,
        CaptureOp::PlayUntil(ARM_WAVE_MID),
        CaptureOp::Pause,
        CaptureOp::Shot("01-mid-front.png"),
        CaptureOp::Play,
        CaptureOp::PlayUntil(ARM_WAVE_PEAK),
        CaptureOp::Pause,
        CaptureOp::Shot("02-peak-front.png"),
        CaptureOp::Orbit {
            dyaw: orbit_yaw,
            dpitch: 0.0,
        },
        CaptureOp::Shot("03-peak-orbit.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-play (Space play/pause, 0 rest, 1 mid, 2 peak, arrows scrub, LMB orbit, Esc quit)",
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
        .insert_resource(FrontRig(front_rig))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.to_string_lossy().into()))
        .insert_resource(HandStats {
            rest_y: hand_rest_y,
            mid_y: hand_mid_y,
            peak_y: hand_peak_y,
        })
        .insert_resource(ClipName(opts.clip.clone()))
        .insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
        })
        .add_systems(
            Update,
            (
                tick_player,
                handle_mouse,
                handle_keys,
                apply_pose_and_camera,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-play capture: injected Stop/Play/tick/Pause/seek_mark/Orbit through the same ClipPlayer and OrbitRig as the live keys (not a human drag). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-play: Space play/pause, 0 rest, 1 mid ({:.2}s), 2 peak ({:.2}s), left/right scrub 0.05s, LMB orbit, RMB pan, Esc quits.",
            ARM_WAVE_MID, ARM_WAVE_PEAK
        );
    }
    app.run();
    Ok(())
}

#[derive(Resource, Clone, Copy)]
struct HandStats {
    rest_y: f32,
    mid_y: f32,
    peak_y: f32,
}

#[derive(Resource, Clone)]
struct ClipName(String);

fn tick_player(time: Res<Time>, capture: Res<CaptureEnabled>, mut player: ResMut<Player>) {
    // Official capture advances the playhead itself via ClipPlayer::tick so
    // mid/peak land on the authored marks. Live mode uses wall-clock dt.
    if capture.0 {
        return;
    }
    player.0.tick(time.delta_secs());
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

fn handle_keys(
    capture: Res<CaptureEnabled>,
    keys: Res<ButtonInput<KeyCode>>,
    mut player: ResMut<Player>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::Space) {
        player.0.toggle();
        eprintln!(
            "view-play: {} at t={:.3}s",
            if player.0.playing { "play" } else { "pause" },
            player.0.time
        );
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        player.0.stop();
        rig.0 = front.0;
        eprintln!("view-play: seek rest");
    }
    if keys.just_pressed(KeyCode::Digit1) {
        player.0.seek_mark("mid");
        player.0.pause();
        eprintln!("view-play: seek mid t={:.3}s", player.0.time);
    }
    if keys.just_pressed(KeyCode::Digit2) || keys.just_pressed(KeyCode::KeyP) {
        player.0.seek_mark("peak");
        player.0.pause();
        eprintln!("view-play: seek peak t={:.3}s", player.0.time);
    }
    if keys.just_pressed(KeyCode::ArrowLeft) || keys.just_pressed(KeyCode::Comma) {
        let t = player.0.time - 0.05;
        player.0.seek(t);
        player.0.pause();
    }
    if keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::Period) {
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
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let pose = player.0.sample(&skeleton.0);
    apply_skeleton_pose(&skeleton.0, &pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    front: Res<FrontRig>,
    asset: Res<AssetLabel>,
    clip_name: Res<ClipName>,
    hands: Res<HandStats>,
    skeleton: Res<SharedSkeleton>,
    mut script: ResMut<CaptureScript>,
    mut player: ResMut<Player>,
    mut rig: ResMut<Rig>,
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
        finalize(&out.0, &asset.0, &clip_name.0, &hands, &player.0, &script);
        exit.write(AppExit::Success);
        return;
    }
    if script.index >= script.ops.len() {
        script.phase = CapturePhase::DoneWait;
        script.wait = 12;
        return;
    }
    match script.phase {
        CapturePhase::Apply => {
            while script.index < script.ops.len() {
                match script.ops[script.index] {
                    CaptureOp::Stop => {
                        player.0.stop();
                        script.index += 1;
                    }
                    CaptureOp::Play => {
                        player.0.play();
                        script.index += 1;
                    }
                    CaptureOp::Pause => {
                        player.0.pause();
                        script.index += 1;
                    }
                    CaptureOp::SeekMark(mark) => {
                        let _ = player.0.seek_mark(mark);
                        script.index += 1;
                    }
                    CaptureOp::PlayUntil(t) => {
                        // Fixed-step tick of the same player API, 1/120 s, so
                        // mid/peak land on the authored marks regardless of
                        // wall-clock hiccups under software GL.
                        let dt = 1.0 / 120.0;
                        let mut guard = 0;
                        player.0.play();
                        while player.0.time + 1e-4 < t && guard < 10_000 {
                            let before = player.0.time;
                            player.0.tick(dt);
                            guard += 1;
                            if player.0.clip.looping && player.0.time + 1e-4 < before && before > t * 0.5
                            {
                                // wrapped past the target
                                player.0.seek(t);
                                break;
                            }
                        }
                        player.0.seek(t);
                        player.0.pause();
                        eprintln!("view-play: play-until t={t:.3}s ({} ticks)", guard);
                        script.index += 1;
                    }
                    CaptureOp::SetRigFront => {
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::Orbit { dyaw, dpitch } => {
                        rig.0.orbit(dyaw, dpitch);
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() { 18 } else { 8 };
        }
        CapturePhase::Wait => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.phase = CapturePhase::Shoot;
        }
        CapturePhase::Shoot => {
            let CaptureOp::Shot(name) = script.ops[script.index] else {
                script.index += 1;
                script.phase = CapturePhase::Apply;
                return;
            };
            let path = out.0.join(name);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path));
            let eye = rig.0.eye();
            let pose = player.0.sample(&skeleton.0);
            let hand_y = skeleton
                .0
                .find_by_name("hand_l")
                .map(|h| pose.worlds[h.id.index()].translation.y)
                .unwrap_or(0.0);
            script.shots.push(CapturedShot {
                name: name.to_string(),
                time: player.0.time,
                playing: player.0.playing,
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                hand_l_y: hand_y,
            });
            eprintln!(
                "view-play shot {name} t={:.3}s hand_l_y={hand_y:.3}",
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
            script.index += 1;
            script.phase = CapturePhase::Apply;
        }
        CapturePhase::DoneWait => {}
    }
}

fn finalize(
    out: &Path,
    asset: &str,
    clip: &str,
    hands: &HandStats,
    player: &ClipPlayer,
    script: &CaptureScript,
) {
    let report = PlayReport {
        command: "view-play".into(),
        asset: asset.into(),
        clip: clip.into(),
        duration: player.clip.duration,
        method: "Live Bevy window on the existing preview path. A Bevy-free core ClipPlayer play/pause/seek/tick/sample drives SkeletonPose from the authored arm_wave clip. No Rapier, no PD tracking, no L3. Mid and peak official stills are reached by ClipPlayer::play + tick (same tick the live window uses with wall-clock dt), then pause.".into(),
        input: "Official stills are injected Stop/Play/tick/Pause/Orbit through the same ClipPlayer and OrbitRig as the live keys, not a human drag (Xvfb). Without --capture: Space play/pause, 0/R rest, 1 mid, 2/P peak, arrows scrub, LMB orbit, RMB pan.".into(),
        hand_rest_y: hands.rest_y,
        hand_mid_y: hands.mid_y,
        hand_peak_y: hands.peak_y,
        hand_peak_dy_m: hands.peak_y - hands.rest_y,
        mid_time: ARM_WAVE_MID,
        peak_time: ARM_WAVE_PEAK,
        shots: script.shots.clone(),
        notes: vec![
            "00 rest (t=0). 01 mid-raise at the authored 0.45 s key, reached by ticking the player. 02 peak at the authored 0.90 s key, same family as P001 stills (hand up, elbow bent). 03 peak after orbit.".into(),
            "This is kinematic clip playback in the live view, not the physics anim command.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("play-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(&out.join("00-rest-front.png"), "rest  t=0.00s  (arm_wave, not playing)");
    caption(
        &out.join("01-mid-front.png"),
        &format!("arm_wave mid-raise  t={:.2}s  (play then pause)", ARM_WAVE_MID),
    );
    caption(
        &out.join("02-peak-front.png"),
        &format!("arm_wave peak  t={:.2}s  (play then pause)", ARM_WAVE_PEAK),
    );
    caption(
        &out.join("03-peak-orbit.png"),
        &format!("arm_wave peak  t={:.2}s, after orbit", ARM_WAVE_PEAK),
    );
    let _ = composite_side_by_side(
        &out.join("00-rest-front.png"),
        &out.join("01-mid-front.png"),
        &out.join("04-compare-rest-vs-mid.png"),
        "rest t=0",
        "mid-raise t=0.45s",
    );
    let _ = composite_side_by_side(
        &out.join("00-rest-front.png"),
        &out.join("02-peak-front.png"),
        &out.join("05-compare-rest-vs-peak.png"),
        "rest t=0",
        "peak t=0.90s",
    );
    eprintln!("view-play stills written under {}", out.display());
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

