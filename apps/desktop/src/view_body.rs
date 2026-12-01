//! Stage 1 live body-shape sliders over official shapekeys on the derived
//! MPFB2 asset. No invented targets, no uniform whole-body scale.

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
use character_core::{BodyShape, Skeleton, SkeletonPose};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset, OrbitRig,
};

pub struct BodyViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
    pub shape: Option<String>,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct RestPose(SkeletonPose);

#[derive(Resource)]
struct Shapes(BodyShape);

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

#[derive(Clone)]
enum CaptureOp {
    SetFrontCam,
    Reset,
    SetWeight(&'static str, f32),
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
    selected: String,
    weight: f32,
    nonzero: Vec<(String, f32)>,
}

#[derive(Serialize)]
struct BodyReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    shapes: Vec<String>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: BodyViewOptions) -> Result<()> {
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
        "{} has no glTF morph targets; view-body does not invent morph data or fake shape with uniform scale",
        asset_path.display()
    );
    let mut shapes = BodyShape::from_catalog(imported.morphs.clone())
        .map_err(|e| anyhow::anyhow!(e))?;
    if let Some(q) = opts.shape.as_deref() {
        shapes.select(q).map_err(|e| anyhow::anyhow!(e))?;
    } else if shapes.select("TorsoWidth").is_err() {
        shapes.morphs.selected = 0;
    }
    eprintln!(
        "view-body: {} body-shape sliders [{}], selected {}",
        shapes.entries().len(),
        shapes
            .entries()
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        shapes.current_id()
    );

    let skeleton = imported.skeleton;
    let rest = SkeletonPose::rest(&skeleton);
    let ground_y = imported.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let vita = is_vita_asset(&asset_path);
    let (eye, look) = default_front(vita);
    let front = OrbitRig::from_eye_look(eye, look);
    // Bevy AssetPlugin is rooted at `out`. Copy the derived GLB there (same
    // pattern as VRM -> _scene.glb) so we do not point the asset server at
    // data/generated/ and do not edit the source file.
    let staged = opts.out.join("_scene.glb");
    std::fs::copy(&asset_path, &staged)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), staged.display()))?;
    let gltf_file = "_scene.glb".to_string();

    let script = vec![
        CaptureOp::SetFrontCam,
        CaptureOp::Reset,
        CaptureOp::Shot("00-default-front.png"),
        CaptureOp::SetWeight("TorsoWidth", 1.0),
        CaptureOp::Shot("01-torso-width-front.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-body ([ ] cycle shape, -/= weight, 1 full, 0/R reset, F front, LMB orbit, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    add_preview_scene(
        &mut app,
        gltf_file,
        ground_y,
        bvec3(front.eye()),
        bvec3(front.look_at),
    );
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(RestPose(rest))
        .insert_resource(Shapes(shapes))
        .insert_resource(Rig(front))
        .insert_resource(FrontRig(front))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.to_string_lossy().into()))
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
            "view-body capture: injected SetWeight/Reset through the same BodyShape APIs as the live keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-body: [ ] cycle named body-shape, -/= change weight 0.1, 1 set 1.0, 0/R reset all, F front camera, LMB orbit, Esc quits."
        );
    }
    app.run();
    Ok(())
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
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        eprintln!("view-body: front camera");
    }
    if keys.just_pressed(KeyCode::BracketLeft) || keys.just_pressed(KeyCode::BracketRight) {
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        let cycled = shapes.0.cycle(dir).map(|e| e.id.clone());
        if let Some(id) = cycled {
            let w = shapes.0.current_weight();
            eprintln!("view-body: selected {id} weight={w:.2}");
        }
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
        match shapes.0.add_weight(-0.1) {
            Ok(_) => {
                let id = shapes.0.current_id().to_string();
                let w = shapes.0.current_weight();
                eprintln!("view-body: {id} = {w:.2}");
            }
            Err(e) => eprintln!("view-body: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
        match shapes.0.add_weight(0.1) {
            Ok(_) => {
                let id = shapes.0.current_id().to_string();
                let w = shapes.0.current_weight();
                eprintln!("view-body: {id} = {w:.2}");
            }
            Err(e) => eprintln!("view-body: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit1) {
        match shapes.0.set_weight(1.0) {
            Ok(_) => {
                let id = shapes.0.current_id().to_string();
                eprintln!("view-body: {id} = 1.00");
            }
            Err(e) => eprintln!("view-body: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        shapes.0.reset();
        rig.0 = front.0;
        eprintln!("view-body: reset all weights");
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    rest: Res<RestPose>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    apply_skeleton_pose(&skeleton.0, &rest.0, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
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

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    asset: Res<AssetLabel>,
    front: Res<FrontRig>,
    mut script: ResMut<CaptureScript>,
    mut shapes: ResMut<Shapes>,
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
        finalize(&out.0, &asset.0, &shapes.0, &script);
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
                    CaptureOp::SetFrontCam => {
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::Reset => {
                        shapes.0.reset();
                        eprintln!("view-body: reset");
                        script.index += 1;
                    }
                    CaptureOp::SetWeight(name, w) => {
                        match shapes.0.set_named(name, w) {
                            Ok(e) => {
                                let id = e.id.clone();
                                eprintln!("view-body: set {id} = {w}");
                            }
                            Err(e) => eprintln!("view-body set {name}: {e}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() { 18 } else { 10 };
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
            script.shots.push(CapturedShot {
                name: name.to_string(),
                selected: shapes.0.current_id().to_string(),
                weight: shapes.0.current_weight(),
                nonzero: shapes.0.nonzero(),
            });
            eprintln!(
                "view-body shot {name} {}={:.2} nonzero={}",
                shapes.0.current_id(),
                shapes.0.current_weight(),
                shapes.0.nonzero().len()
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

fn finalize(out: &Path, asset: &str, shapes: &BodyShape, script: &CaptureScript) {
    let report = BodyReport {
        command: "view-body".into(),
        asset: asset.into(),
        method: "Bevy-free BodyShape over official glTF morph target names from the derived MPFB2-Adult-body-shapes.glb (Weight, Cupsize, TorsoWidth, Hips, Stomach). set_named / set_weight / reset / cycle / select are used by the live keys and by official injected SetWeight/Reset. Weights are written to Bevy MorphWeights / MeshMorphWeights already loaded from the derived asset; no morph data is invented and no uniform scale is applied.".into(),
        input: "Official stills are injected SetWeight/Reset through the same BodyShape APIs as the live keys, not a human keypress (Xvfb). Without --capture: [ ] cycle, -/= weight, 1 full, 0/R reset, F front, LMB orbit.".into(),
        shapes: shapes.entries().iter().map(|e| e.id.clone()).collect(),
        shots: script.shots.clone(),
        notes: vec![
            "Derived asset from the external one-way Blender/MPFB2 pipeline (data/generated/MPFB2-Adult-body-shapes.glb). Accepted samples MPFB2-Adult.glb and Vita.vrm were not edited.".into(),
            "Official demonstration is TorsoWidth = 1.0 (official MakeHuman/MPFB2 target torso-scale-horiz-incr) versus default rest. Front T-pose.".into(),
            "Physics collision proxies, cloth, and soft tissue are not updated for the new shape (Stage 3 leftover). Accessories are not refit per shape.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("body-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(
        &out.join("00-default-front.png"),
        "MPFB2 derived  —  default body shape (all weights 0)",
    );
    caption(
        &out.join("01-torso-width-front.png"),
        "TorsoWidth = 1.0  (official torso-scale-horiz-incr)",
    );
    let _ = composite_side_by_side(
        &out.join("00-default-front.png"),
        &out.join("01-torso-width-front.png"),
        &out.join("02-compare-default-vs-torso-width.png"),
        "default",
        "TorsoWidth = 1.0",
    );
    eprintln!("view-body stills written under {}", out.display());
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
