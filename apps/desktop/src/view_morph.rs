//! Stage 1 live morph: set named morph / VRM expression weights already
//! present in the CC0 sample. No invented targets.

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
use character_core::{MorphController, Skeleton, SkeletonPose, Vec3 as CoreVec3};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, is_vita_asset, stage_render_asset,
    OrbitRig,
};

pub struct MorphViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
    pub morph: Option<String>,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct RestPose(SkeletonPose);

#[derive(Resource)]
struct Morphs(MorphController);

#[derive(Resource)]
struct Rig(OrbitRig);

#[derive(Resource, Clone, Copy)]
struct FaceRig(OrbitRig);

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
    SetFaceCam,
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
struct MorphReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    expressions: Vec<String>,
    target_count: usize,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

fn head_y(skeleton: &Skeleton, pose: &SkeletonPose) -> f32 {
    skeleton
        .find_by_name("head")
        .or_else(|| skeleton.find_by_name("J_Bip_C_Head"))
        .map(|b| pose.worlds[b.id.index()].translation.y)
        .unwrap_or(1.5)
}

fn face_rig(is_vita: bool, head_y: f32) -> OrbitRig {
    let look = CoreVec3::new(0.0, head_y + 0.02, if is_vita { 0.02 } else { 0.0 });
    let yaw = if is_vita {
        std::f32::consts::PI
    } else {
        0.0
    };
    let pitch: f32 = 0.04;
    let distance: f32 = 0.95;
    let cp = pitch.cos();
    let eye = look
        + CoreVec3::new(
            yaw.sin() * cp * distance,
            pitch.sin() * distance,
            yaw.cos() * cp * distance,
        );
    OrbitRig::from_eye_look(eye, look)
}

fn nonzero_weights(ctrl: &MorphController) -> Vec<(String, f32)> {
    let mut out = Vec::new();
    for t in &ctrl.catalog.targets {
        if let Some(w) = ctrl.weights.get(t.index) {
            if w.abs() > 1e-4 {
                out.push((t.name.clone(), *w));
            }
        }
    }
    out
}

pub fn run(opts: MorphViewOptions) -> Result<()> {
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
        "{} has no glTF morph targets or VRM expressions; this command does not invent morph data",
        asset_path.display()
    );
    let mut morphs = MorphController::from_catalog(imported.morphs.clone());
    anyhow::ensure!(
        morphs.entries.len() >= 1,
        "morph catalog produced no selectable named targets"
    );
    if let Some(q) = opts.morph.as_deref() {
        morphs.select(q).map_err(|e| anyhow::anyhow!(e))?;
    } else if morphs.select("Blink").is_err() {
        morphs.selected = 0;
    }
    eprintln!(
        "view-morph: {} selectable [{}], {} raw targets, selected {}",
        morphs.entries.len(),
        morphs
            .entries
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        morphs.catalog.targets.len(),
        morphs.current().map(|e| e.id.as_str()).unwrap_or("?")
    );

    let skeleton = imported.skeleton;
    let rest = SkeletonPose::rest(&skeleton);
    let hy = head_y(&skeleton, &rest);
    let vita = is_vita_asset(&asset_path);
    let face = face_rig(vita, hy);
    let ground_y = imported.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let (_asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;

    let script = vec![
        CaptureOp::SetFaceCam,
        CaptureOp::Reset,
        CaptureOp::Shot("00-rest.png"),
        CaptureOp::SetWeight("Blink", 1.0),
        CaptureOp::Shot("01-blink.png"),
        CaptureOp::SetWeight("Joy", 1.0),
        CaptureOp::Shot("02-joy.png"),
        CaptureOp::Reset,
        CaptureOp::Shot("03-reset.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-morph ([ ] cycle, -/= weight, 1 full, 0 reset, LMB orbit, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    add_preview_scene(
        &mut app,
        gltf_file,
        ground_y,
        bvec3(face.eye()),
        bvec3(face.look_at),
    );
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(RestPose(rest))
        .insert_resource(Morphs(morphs))
        .insert_resource(Rig(face))
        .insert_resource(FaceRig(face))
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
                apply_morph_weights,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-morph capture: injected SetWeight/Reset through the same MorphController as the live keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-morph: [ ] cycle named expression/target, -/= change weight 0.1, 1 set 1.0, 0/R reset all, LMB orbit, Esc quits."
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
    mut morphs: ResMut<Morphs>,
    mut rig: ResMut<Rig>,
    face: Res<FaceRig>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::BracketLeft) || keys.just_pressed(KeyCode::BracketRight) {
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        let cycled = morphs.0.cycle(dir).map(|e| e.id.clone());
        if let Some(id) = cycled {
            let w = morphs.0.current_weight();
            eprintln!("view-morph: selected {id} weight={w:.2}");
        }
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
        if let Err(e) = morphs.0.add_weight(-0.1) {
            eprintln!("view-morph: {e}");
        } else {
            eprintln!(
                "view-morph: {} = {:.2}",
                morphs.0.current().map(|e| e.id.as_str()).unwrap_or("?"),
                morphs.0.current_weight()
            );
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
        if let Err(e) = morphs.0.add_weight(0.1) {
            eprintln!("view-morph: {e}");
        } else {
            eprintln!(
                "view-morph: {} = {:.2}",
                morphs.0.current().map(|e| e.id.as_str()).unwrap_or("?"),
                morphs.0.current_weight()
            );
        }
    }
    if keys.just_pressed(KeyCode::Digit1) {
        if let Err(e) = morphs.0.set_weight(1.0) {
            eprintln!("view-morph: {e}");
        } else {
            eprintln!(
                "view-morph: {} = 1.00",
                morphs.0.current().map(|e| e.id.as_str()).unwrap_or("?")
            );
        }
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        morphs.0.reset();
        rig.0 = face.0;
        eprintln!("view-morph: reset all weights");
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

fn apply_morph_weights(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    morphs: Res<Morphs>,
    mut parents: Query<&mut MorphWeights>,
    mut prims: Query<&mut MeshMorphWeights>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let src = &morphs.0.weights;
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
    face: Res<FaceRig>,
    mut script: ResMut<CaptureScript>,
    mut morphs: ResMut<Morphs>,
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
        finalize(&out.0, &asset.0, &morphs.0, &script);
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
                    CaptureOp::SetFaceCam => {
                        rig.0 = face.0;
                        script.index += 1;
                    }
                    CaptureOp::Reset => {
                        morphs.0.reset();
                        eprintln!("view-morph: reset");
                        script.index += 1;
                    }
                    CaptureOp::SetWeight(name, w) => {
                        match morphs.0.set_named(name, w) {
                            Ok(e) => eprintln!("view-morph: set {} = {w}", e.id),
                            Err(e) => eprintln!("view-morph set {name}: {e}"),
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
                selected: morphs
                    .0
                    .current()
                    .map(|e| e.id.clone())
                    .unwrap_or_default(),
                weight: morphs.0.current_weight(),
                nonzero: nonzero_weights(&morphs.0),
            });
            eprintln!(
                "view-morph shot {name} {}={:.2} nonzero={}",
                morphs.0.current().map(|e| e.id.as_str()).unwrap_or("-"),
                morphs.0.current_weight(),
                nonzero_weights(&morphs.0).len()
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

fn finalize(out: &Path, asset: &str, morphs: &MorphController, script: &CaptureScript) {
    let report = MorphReport {
        command: "view-morph".into(),
        asset: asset.into(),
        method: "Bevy-free MorphController over imported glTF morph target names and VRM blendShapeGroups. set_named / set_weight / reset / cycle / select are used by the live keys and by official injected SetWeight/Reset. Weights are written to Bevy MorphWeights / MeshMorphWeights already loaded from the sample; no morph data is invented.".into(),
        input: "Official stills are injected SetWeight/Reset through the same MorphController as the live keys, not a human keypress (Xvfb). Without --capture: [ ] cycle, -/= weight, 1 full, 0/R reset, LMB orbit.".into(),
        expressions: morphs
            .catalog
            .expressions
            .iter()
            .filter(|e| !e.binds.is_empty())
            .map(|e| e.name.clone())
            .collect(),
        target_count: morphs.catalog.targets.len(),
        shots: script.shots.clone(),
        notes: vec![
            "Vita.vrm Face.baked has 41 named glTF morph targets and 14 bound VRM expressions (Blink, Joy, visemes, …). MPFB2-Adult.glb has none. Official stills use Vita Blink and Joy at weight 1.0, then reset.".into(),
            "00 rest (all weights 0). 01 Blink = 1. 02 Joy = 1 (solo). 03 reset. 00 and 03 share a caption so restore can be judged for bit-identity.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("morph-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    let rest_label = "Vita rest, morph weights 0";
    caption(&out.join("00-rest.png"), rest_label);
    caption(
        &out.join("01-blink.png"),
        "Blink = 1.0  (Fcl_EYE_Close)",
    );
    caption(&out.join("02-joy.png"), "Joy = 1.0  (Fcl_ALL_Joy)");
    caption(&out.join("03-reset.png"), rest_label);
    let _ = composite_side_by_side(
        &out.join("00-rest.png"),
        &out.join("01-blink.png"),
        &out.join("04-compare-rest-vs-blink.png"),
        "rest",
        "Blink = 1.0",
    );
    let _ = composite_side_by_side(
        &out.join("00-rest.png"),
        &out.join("02-joy.png"),
        &out.join("05-compare-rest-vs-joy.png"),
        "rest",
        "Joy = 1.0",
    );
    let _ = composite_side_by_side(
        &out.join("00-rest.png"),
        &out.join("03-reset.png"),
        &out.join("06-compare-rest-vs-reset.png"),
        "rest",
        "reset",
    );
    eprintln!("view-morph stills written under {}", out.display());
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
