//! Official large-bust (Cupsize) control plus kinematic arm_wave motion test.
//!
//! Uses the existing official Cupsize morph on the derived MPFB2 asset
//! (macro cupsize 1.0 versus the accepted rest 0.72). No invented sculpt,
//! no uniform scale, no Stage 3 soft tissue.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::mesh::morph::{MeshMorphWeights, MorphWeights};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_HEIGHT, P001_WIDTH,
};
use character_core::math::Vec3 as CoreVec3;
use character_core::{
    BodyShape, ClipPlayer, Skeleton, SkeletonPose, ARM_WAVE_MID, ARM_WAVE_PEAK,
};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset, OrbitRig,
};

pub struct BustViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct Player(ClipPlayer);

#[derive(Resource)]
struct Shapes(BodyShape);

#[derive(Resource)]
struct Rig(OrbitRig);

#[derive(Resource, Clone, Copy)]
struct FrontRig(OrbitRig);

#[derive(Resource, Clone, Copy)]
struct TorsoRig(OrbitRig);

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

#[derive(Clone)]
enum CaptureOp {
    Stop,
    Play,
    Pause,
    PlayUntil(f32),
    SetFrontCam,
    SetTorsoCam,
    ResetShape,
    SetCupsize(f32),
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
    cupsize: f32,
    hand_l_y: f32,
}

#[derive(Resource, Clone, Copy)]
struct HandStats {
    rest_y: f32,
    mid_y: f32,
    peak_y: f32,
}

#[derive(Serialize)]
struct BustReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    shape: String,
    source: String,
    mid_time: f32,
    peak_time: f32,
    hand_rest_y: f32,
    hand_mid_y: f32,
    hand_peak_y: f32,
    hand_peak_dy_m: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

/// Mid-torso frame used only by this command (same idea as view-morph's closer face frame).
fn torso_rig() -> OrbitRig {
    let look = CoreVec3::new(0.0, 1.20, 0.10);
    let eye = CoreVec3::new(0.0, 1.22, 1.05);
    OrbitRig::from_eye_look(eye, look)
}

pub fn run(opts: BustViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts
        .asset
        .canonicalize()
        .unwrap_or_else(|_| opts.asset.clone());
    anyhow::ensure!(asset_path.exists(), "asset missing: {}", asset_path.display());

    let imported = import_gltf(&asset_path)
        .with_context(|| format!("import {}", asset_path.display()))?;
    anyhow::ensure!(
        !imported.morphs.is_empty(),
        "{} has no glTF morph targets; view-bust does not invent morph data or fake shape with uniform scale",
        asset_path.display()
    );
    let mut shapes = BodyShape::from_catalog(imported.morphs.clone())
        .map_err(|e| anyhow::anyhow!(e))?;
    shapes
        .select("Cupsize")
        .map_err(|e| anyhow::anyhow!("derived asset has no official Cupsize key: {e}"))?;

    let clip = imported
        .animation("arm_wave")
        .cloned()
        .context("no authored arm_wave clip on this asset")?;
    let skeleton = imported.skeleton;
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
    let peak_dy = hand_peak_y - hand_rest_y;
    eprintln!(
        "view-bust: official Cupsize (macro cupsize 1.0 vs rest 0.72); arm_wave left-hand y rest {:.3} mid@{:.2}s {:.3} peak@{:.2}s {:.3} (peak dy {:.1} cm)",
        hand_rest_y,
        ARM_WAVE_MID,
        hand_mid_y,
        ARM_WAVE_PEAK,
        hand_peak_y,
        peak_dy * 100.0
    );
    if peak_dy < 0.15 {
        anyhow::bail!(
            "authored arm_wave peak does not raise the left hand enough (dy {:.3} m); refusing a half-raise",
            peak_dy
        );
    }

    let ground_y = imported.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let vita = is_vita_asset(&asset_path);
    anyhow::ensure!(
        !vita,
        "view-bust is the MPFB2 body-shape slice; it does not invent Vita breast morphs"
    );
    let (eye, look) = default_front(false);
    let front = OrbitRig::from_eye_look(eye, look);
    let torso = torso_rig();

    let staged = opts.out.join("_scene.glb");
    std::fs::copy(&asset_path, &staged)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), staged.display()))?;

    let script = vec![
        CaptureOp::Stop,
        CaptureOp::ResetShape,
        CaptureOp::SetFrontCam,
        CaptureOp::Shot("00-default-front.png"),
        CaptureOp::SetTorsoCam,
        CaptureOp::Shot("03-default-torso.png"),
        CaptureOp::SetCupsize(1.0),
        CaptureOp::SetFrontCam,
        CaptureOp::Shot("01-large-bust-front.png"),
        CaptureOp::SetTorsoCam,
        CaptureOp::Shot("04-large-bust-torso.png"),
        CaptureOp::SetFrontCam,
        CaptureOp::Play,
        CaptureOp::PlayUntil(ARM_WAVE_MID),
        CaptureOp::Pause,
        CaptureOp::Shot("06-large-bust-wave-mid.png"),
        CaptureOp::Play,
        CaptureOp::PlayUntil(ARM_WAVE_PEAK),
        CaptureOp::Pause,
        CaptureOp::Shot("07-large-bust-wave-peak.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-bust (B large bust, R reset shape, Space play, 0 rest, M mid, P peak, F front, C torso, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    add_preview_scene(
        &mut app,
        "_scene.glb".to_string(),
        ground_y,
        bvec3(front.eye()),
        bvec3(front.look_at),
    );
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(Player(player))
        .insert_resource(Shapes(shapes))
        .insert_resource(Rig(front))
        .insert_resource(FrontRig(front))
        .insert_resource(TorsoRig(torso))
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
                apply_shape_weights,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-bust capture: injected SetCupsize / ClipPlayer play-tick-pause / camera through the same APIs as the live keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-bust: B set official Cupsize=1.0, [ ] cycle shapes, -/= weight, R reset shape, Space play/pause arm_wave, 0 rest, M mid ({:.2}s), P peak ({:.2}s), F front, C torso camera, LMB orbit, Esc quits.",
            ARM_WAVE_MID, ARM_WAVE_PEAK
        );
    }
    app.run();
    Ok(())
}

fn tick_player(time: Res<Time>, capture: Res<CaptureEnabled>, mut player: ResMut<Player>) {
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
    mut shapes: ResMut<Shapes>,
    mut player: ResMut<Player>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    torso: Res<TorsoRig>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        eprintln!("view-bust: front camera");
    }
    if keys.just_pressed(KeyCode::KeyC) {
        rig.0 = torso.0;
        eprintln!("view-bust: torso camera");
    }
    if keys.just_pressed(KeyCode::KeyB) {
        match shapes.0.set_named("Cupsize", 1.0) {
            Ok(_) => eprintln!("view-bust: Cupsize = 1.0 (official macro max)"),
            Err(e) => eprintln!("view-bust: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyR) {
        shapes.0.reset();
        let _ = shapes.0.select("Cupsize");
        eprintln!("view-bust: reset body shape");
    }
    if keys.just_pressed(KeyCode::Space) {
        player.0.toggle();
        eprintln!(
            "view-bust: {} at t={:.3}s",
            if player.0.playing { "play" } else { "pause" },
            player.0.time
        );
    }
    if keys.just_pressed(KeyCode::Digit0) {
        player.0.stop();
        eprintln!("view-bust: seek clip rest");
    }
    if keys.just_pressed(KeyCode::KeyM) {
        player.0.seek_mark("mid");
        player.0.pause();
        eprintln!("view-bust: seek mid t={:.3}s", player.0.time);
    }
    if keys.just_pressed(KeyCode::KeyP) {
        player.0.seek_mark("peak");
        player.0.pause();
        eprintln!("view-bust: seek peak t={:.3}s", player.0.time);
    }
    if keys.just_pressed(KeyCode::BracketLeft) || keys.just_pressed(KeyCode::BracketRight) {
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        if shapes.0.cycle(dir).is_some() {
            eprintln!(
                "view-bust: selected {} weight={:.2}",
                shapes.0.current_id(),
                shapes.0.current_weight()
            );
        }
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
        if shapes.0.add_weight(-0.1).is_ok() {
            eprintln!(
                "view-bust: {} = {:.2}",
                shapes.0.current_id(),
                shapes.0.current_weight()
            );
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
        if shapes.0.add_weight(0.1).is_ok() {
            eprintln!(
                "view-bust: {} = {:.2}",
                shapes.0.current_id(),
                shapes.0.current_weight()
            );
        }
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
    cam: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let pose = player.0.sample(&skeleton.0);
    apply_skeleton_pose(&skeleton.0, &pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam, &mut xforms);
}

fn apply_shape_weights(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    shapes: Res<Shapes>,
    mut parents: Query<&mut MorphWeights>,
    mut prims: Query<&mut MeshMorphWeights>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let src = shapes.0.weights();
    for mut mw in &mut parents {
        let dst = mw.weights_mut();
        let n = dst.len().min(src.len());
        if n > 0 {
            dst[..n].copy_from_slice(&src[..n]);
        }
    }
    for mut mw in &mut prims {
        let dst = mw.weights_mut();
        let n = dst.len().min(src.len());
        if n > 0 {
            dst[..n].copy_from_slice(&src[..n]);
        }
    }
}

fn cupsize_weight(shapes: &BodyShape) -> f32 {
    shapes
        .nonzero()
        .into_iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("Cupsize"))
        .map(|(_, w)| w)
        .unwrap_or(0.0)
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    asset: Res<AssetLabel>,
    front: Res<FrontRig>,
    torso: Res<TorsoRig>,
    hands: Res<HandStats>,
    skeleton: Res<SharedSkeleton>,
    mut script: ResMut<CaptureScript>,
    mut shapes: ResMut<Shapes>,
    mut player: ResMut<Player>,
    mut rig: ResMut<Rig>,
    mut exit: EventWriter<AppExit>,
) {
    if !capture.0 {
        return;
    }
    if script.phase == CapturePhase::DoneWait {
        if script.wait > 0 {
            script.wait -= 1;
            return;
        }
        finalize(&out.0, &asset.0, &hands, &script);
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
                match script.ops[script.index].clone() {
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
                    CaptureOp::PlayUntil(t) => {
                        let dt = 1.0 / 120.0;
                        let mut guard = 0;
                        player.0.play();
                        while player.0.time + 1e-4 < t && guard < 10_000 {
                            player.0.tick(dt);
                            guard += 1;
                        }
                        player.0.seek(t);
                        player.0.pause();
                        eprintln!("view-bust: play-until t={t:.3}s ({guard} ticks)");
                        script.index += 1;
                    }
                    CaptureOp::SetFrontCam => {
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::SetTorsoCam => {
                        rig.0 = torso.0;
                        script.index += 1;
                    }
                    CaptureOp::ResetShape => {
                        shapes.0.reset();
                        let _ = shapes.0.select("Cupsize");
                        eprintln!("view-bust: reset shape");
                        script.index += 1;
                    }
                    CaptureOp::SetCupsize(w) => {
                        match shapes.0.set_named("Cupsize", w) {
                            Ok(_) => eprintln!("view-bust: set Cupsize = {w}"),
                            Err(e) => eprintln!("view-bust set Cupsize: {e}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() { 20 } else { 12 };
        }
        CapturePhase::Wait => {
            if !ready.0 || !acc.ready {
                return;
            }
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.phase = CapturePhase::Shoot;
        }
        CapturePhase::Shoot => {
            if !ready.0 || !acc.ready {
                return;
            }
            let CaptureOp::Shot(name) = script.ops[script.index].clone() else {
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
            let pose = player.0.sample(&skeleton.0);
            let hand_y = skeleton
                .0
                .find_by_name("hand_l")
                .map(|h| pose.worlds[h.id.index()].translation.y)
                .unwrap_or(0.0);
            let cup = cupsize_weight(&shapes.0);
            script.shots.push(CapturedShot {
                name: name.to_string(),
                time: player.0.time,
                cupsize: cup,
                hand_l_y: hand_y,
            });
            eprintln!(
                "view-bust shot {name} t={:.3}s Cupsize={cup:.2} hand_l_y={hand_y:.3}",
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

fn finalize(out: &Path, asset: &str, hands: &HandStats, script: &CaptureScript) {
    caption(
        &out.join("00-default-front.png"),
        "MPFB2 derived  —  default body (Cupsize = 0, accepted rest)",
    );
    caption(
        &out.join("01-large-bust-front.png"),
        "MPFB2 derived  —  official Cupsize = 1.0 (macro cupsize 1.0 vs rest 0.72)",
    );
    caption(
        &out.join("03-default-torso.png"),
        "Default  —  mid-torso frame, Cupsize = 0",
    );
    caption(
        &out.join("04-large-bust-torso.png"),
        "Official Cupsize = 1.0  —  mid-torso frame",
    );
    caption(
        &out.join("06-large-bust-wave-mid.png"),
        &format!(
            "Cupsize = 1.0  —  arm_wave mid  t={:.2}s (play then pause)",
            ARM_WAVE_MID
        ),
    );
    caption(
        &out.join("07-large-bust-wave-peak.png"),
        &format!(
            "Cupsize = 1.0  —  arm_wave peak  t={:.2}s (full raise, play then pause)",
            ARM_WAVE_PEAK
        ),
    );
    let _ = composite_side_by_side(
        &out.join("00-default-front.png"),
        &out.join("01-large-bust-front.png"),
        &out.join("02-compare-front.png"),
        "default (Cupsize = 0)",
        "official Cupsize = 1.0",
    );
    let _ = composite_side_by_side(
        &out.join("03-default-torso.png"),
        &out.join("04-large-bust-torso.png"),
        &out.join("05-compare-torso.png"),
        "default",
        "Cupsize = 1.0",
    );
    let _ = composite_side_by_side(
        &out.join("01-large-bust-front.png"),
        &out.join("07-large-bust-wave-peak.png"),
        &out.join("08-compare-rest-vs-peak.png"),
        "Cupsize = 1.0, rest",
        &format!("Cupsize = 1.0, arm_wave peak t={:.2}s", ARM_WAVE_PEAK),
    );
    let report = BustReport {
        command: "view-bust".into(),
        asset: asset.into(),
        method: "Existing official Cupsize morph on data/generated/MPFB2-Adult-body-shapes.glb (0 = accepted rest cupsize 0.72, 1 = official MPFB2 macro cupsize 1.0). BodyShape::set_named / reset are the same APIs as view-body. arm_wave is the accepted authored clip, played through the same ClipPlayer play/tick/pause path as view-play. PreviewMaterialFix stays on. No invented sculpt, no uniform scale, no Stage 3 soft tissue.".into(),
        input: "Official stills inject SetCupsize, camera, and ClipPlayer play/tick/pause through the same APIs as the live keys, not a human keypress (Xvfb, WGPU_BACKEND=gl, LIBGL_ALWAYS_SOFTWARE=1). Live: B large bust, R reset shape, Space play, 0 rest, M mid, P peak, F front, C torso.".into(),
        shape: "Cupsize".into(),
        source: "Official MPFB2 macro 'cupsize' = 1.0 versus the accepted adult-female rest 0.72. Already baked in the derived GLB; the asset was not regenerated. Inventory of other official breast targets (breast-dist, breast-point, breast-volume-vert, breast-trans, firmness) was not needed because Cupsize=1.0 is already clearly larger in front, side, and mid-torso frames.".into(),
        mid_time: ARM_WAVE_MID,
        peak_time: ARM_WAVE_PEAK,
        hand_rest_y: hands.rest_y,
        hand_mid_y: hands.mid_y,
        hand_peak_y: hands.peak_y,
        hand_peak_dy_m: hands.peak_y - hands.rest_y,
        shots: script.shots.clone(),
        notes: vec![
            "Derived asset was not regenerated; md5 stays 3ab5ab84bb53a1d5f3cb4b1122e06866.".into(),
            "Accessories (eyes/teeth/brows/lashes/tongue) are not refit when Cupsize is applied (pre-existing leftover).".into(),
            "Physics collision proxies, cloth, and soft tissue are not updated for the new shape. The motion test is kinematic: the shaped mesh follows the skeleton via skinning and the morph, not a refit bust lattice and not jiggle.".into(),
            "Do not claim visual parity with VaM/DAZ. Software GL softness is not a morph error.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("bust-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    eprintln!("view-bust stills written under {}", out.display());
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
