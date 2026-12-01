//! Stage 1 live lighting tooling: switch named light setups and adjust
//! intensity in the existing preview window. This is not a lookdev pass
//! and does not rewrite sample textures.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_HEIGHT, P001_WIDTH,
};
use character_core::{
    imported_material_names, LightSetup, SceneLighting, Skeleton, SkeletonPose,
};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};
use crate::view_switch::default_mpfb2_path;

pub struct LightsViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct RestPose(SkeletonPose);

#[derive(Resource)]
struct Lights(SceneLighting);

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
    SetRigFront,
    SetPreset(&'static str),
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
    setup: String,
    intensity: f32,
    illuminance: f32,
}

#[derive(Serialize)]
struct LightsReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    setups: Vec<LightSetup>,
    intensity: f32,
    materials: Vec<MaterialList>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

#[derive(Clone, Serialize)]
struct MaterialList {
    character: String,
    source: String,
    materials: Vec<String>,
}

pub fn run(opts: LightsViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts
        .asset
        .canonicalize()
        .unwrap_or_else(|_| opts.asset.clone());
    anyhow::ensure!(
        asset_path.exists(),
        "asset missing: {}",
        asset_path.display()
    );

    let imported = import_gltf(&asset_path)
        .with_context(|| format!("import {}", asset_path.display()))?;
    let materials = imported_material_names(&imported.mesh_primitives);
    eprintln!(
        "view-lights: {} imported materials (inspection only, textures not rewritten): [{}]",
        materials.len(),
        materials.join(", ")
    );

    // Also inspect MPFB2 materials as text when the official Vita window is open.
    let mut material_lists = vec![MaterialList {
        character: imported.identity.name.clone(),
        source: asset_path.display().to_string(),
        materials: materials.clone(),
    }];
    let mpfb2_path = default_mpfb2_path();
    if mpfb2_path.exists()
        && mpfb2_path.canonicalize().ok().as_ref() != asset_path.canonicalize().ok().as_ref()
    {
        if let Ok(mpfb2) = import_gltf(&mpfb2_path) {
            let names = imported_material_names(&mpfb2.mesh_primitives);
            eprintln!(
                "view-lights: MPFB2 materials (inspection only): [{}]",
                names.join(", ")
            );
            material_lists.push(MaterialList {
                character: mpfb2.identity.name,
                source: mpfb2_path.display().to_string(),
                materials: names,
            });
        }
    }
    let _ = std::fs::write(
        opts.out.join("materials.json"),
        serde_json::to_string_pretty(&material_lists).unwrap_or_else(|_| "[]".into()),
    );

    let lighting = SceneLighting::studio_and_warm_side();
    let skeleton = imported.skeleton;
    let rest = SkeletonPose::rest(&skeleton);
    let ground_y = imported.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let vita = is_vita_asset(&asset_path);
    let (eye, look) = default_front(vita);
    let front = OrbitRig::from_eye_look(eye, look);
    let (_asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;

    let script = vec![
        CaptureOp::SetRigFront,
        CaptureOp::SetPreset("studio"),
        CaptureOp::Shot("00-studio-front.png"),
        CaptureOp::SetPreset("warm-side"),
        CaptureOp::Shot("01-warm-side-front.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-lights ([ ] cycle setup, 1 studio, 2 warm-side, -/= intensity, F front, LMB orbit, Esc quit)",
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
        .insert_resource(Lights(lighting))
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
        .insert_resource(MaterialLists(material_lists))
        .add_systems(
            Update,
            (
                handle_mouse,
                handle_keys,
                apply_pose_and_camera,
                apply_scene_lighting,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-lights capture: injected SetPreset through the same SceneLighting functions as the live 1/2/[ ] keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-lights: [ ] or Tab cycle named setups (studio, warm-side). 1 studio, 2 warm-side. -/= (or ,/.) change intensity, 0/R reset intensity. F front camera, LMB orbit, RMB pan, Esc quits."
        );
    }
    app.run();
    Ok(())
}

#[derive(Resource)]
struct MaterialLists(Vec<MaterialList>);

fn apply_scene_lighting(
    lights: Res<Lights>,
    mut ambient: ResMut<AmbientLight>,
    mut keys: Query<(&mut DirectionalLight, &mut Transform)>,
) {
    let setup = lights.0.current();
    let c = setup.ambient.color;
    ambient.color = Color::srgb(c[0], c[1], c[2]);
    ambient.brightness = lights.0.effective_ambient();
    let kc = setup.key.color;
    let pos = bvec3(setup.key.position_vec());
    let look = bvec3(setup.key.look_at_vec());
    let illum = lights.0.effective_illuminance();
    for (mut light, mut tf) in &mut keys {
        light.color = Color::srgb(kc[0], kc[1], kc[2]);
        light.illuminance = illum;
        *tf = Transform::from_translation(pos).looking_at(look, Vec3::Y);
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
    cam: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    apply_skeleton_pose(&skeleton.0, &rest.0, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam, &mut xforms);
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
    if buttons.just_pressed(MouseButton::Left) {
        pointer.orbit_down = true;
    }
    if buttons.just_released(MouseButton::Left) {
        pointer.orbit_down = false;
    }
    if buttons.just_pressed(MouseButton::Right) {
        pointer.pan_down = true;
    }
    if buttons.just_released(MouseButton::Right) {
        pointer.pan_down = false;
    }
    let mut delta = Vec2::ZERO;
    for ev in motion.read() {
        delta += ev.delta;
    }
    if pointer.orbit_down {
        rig.0.orbit(-delta.x * 0.005, -delta.y * 0.005);
    }
    if pointer.pan_down {
        rig.0.pan(delta.x * 0.002, delta.y * 0.002);
    }
    for ev in wheel.read() {
        rig.0.dolly(-ev.y * 0.15);
    }
}

fn handle_keys(
    capture: Res<CaptureEnabled>,
    keys: Res<ButtonInput<KeyCode>>,
    mut lights: ResMut<Lights>,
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
    if keys.just_pressed(KeyCode::BracketLeft)
        || keys.just_pressed(KeyCode::BracketRight)
        || keys.just_pressed(KeyCode::Tab)
    {
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        let (id, name) = {
            let setup = lights.0.cycle(dir);
            (setup.id.clone(), setup.name.clone())
        };
        eprintln!(
            "view-lights: setup {id} ({name}) intensity={:.2} illuminance={:.0}",
            lights.0.intensity,
            lights.0.effective_illuminance()
        );
    }
    if keys.just_pressed(KeyCode::Digit1) {
        if let Err(e) = lights.0.select("studio") {
            eprintln!("view-lights: {e}");
        } else {
            eprintln!(
                "view-lights: setup studio intensity={:.2} illuminance={:.0}",
                lights.0.intensity,
                lights.0.effective_illuminance()
            );
        }
    }
    if keys.just_pressed(KeyCode::Digit2) {
        if let Err(e) = lights.0.select("warm-side") {
            eprintln!("view-lights: {e}");
        } else {
            eprintln!(
                "view-lights: setup warm-side intensity={:.2} illuminance={:.0}",
                lights.0.intensity,
                lights.0.effective_illuminance()
            );
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::Period) {
        let i = lights.0.add_intensity(0.15);
        eprintln!(
            "view-lights: intensity={i:.2} illuminance={:.0} setup={}",
            lights.0.effective_illuminance(),
            lights.0.current_id()
        );
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::Comma) {
        let i = lights.0.add_intensity(-0.15);
        eprintln!(
            "view-lights: intensity={i:.2} illuminance={:.0} setup={}",
            lights.0.effective_illuminance(),
            lights.0.current_id()
        );
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        lights.0.reset_intensity();
        eprintln!(
            "view-lights: intensity reset (1.00) illuminance={:.0} setup={}",
            lights.0.effective_illuminance(),
            lights.0.current_id()
        );
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
    }
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    front: Res<FrontRig>,
    mut script: ResMut<CaptureScript>,
    mut lights: ResMut<Lights>,
    mut rig: ResMut<Rig>,
    asset: Res<AssetLabel>,
    lists: Res<MaterialLists>,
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
        finalize(&out.0, &asset.0, &lights.0, &lists.0, &script);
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
                    CaptureOp::SetRigFront => {
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::SetPreset(name) => {
                        match lights.0.select(name).map(|s| (s.id.clone(), s.name.clone())) {
                            Ok((id, label)) => {
                                eprintln!(
                                    "view-lights: set preset {id} ({label}) illuminance={:.0}",
                                    lights.0.effective_illuminance()
                                );
                            }
                            Err(e) => {
                                eprintln!("view-lights: {e}");
                                exit.write(AppExit::from_code(2));
                                return;
                            }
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
            script.shots.push(CapturedShot {
                name: name.to_string(),
                setup: lights.0.current_id().to_string(),
                intensity: lights.0.intensity,
                illuminance: lights.0.effective_illuminance(),
            });
            eprintln!(
                "view-lights shot {name} setup={} illuminance={:.0}",
                lights.0.current_id(),
                lights.0.effective_illuminance()
            );
            script.phase = CapturePhase::After;
            script.wait = 14;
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
    lights: &SceneLighting,
    lists: &[MaterialList],
    script: &CaptureScript,
) {
    let report = LightsReport {
        command: "view-lights".into(),
        asset: asset.into(),
        method: "One live Bevy window on the accepted view-live / add_preview_scene path. A Bevy-free SceneLighting type holds named setups (studio = the accepted default key at 12_000 lux, warm-side = a warmer side key with dimmer fill) plus a live intensity scale. Official stills inject SetPreset through the same SceneLighting::select as the live 1/2/[ ] keys — not a human keypress (Xvfb). Sample textures are not rewritten; materials.json is inspection only. No Rapier, no PD, no L3.".into(),
        input: "Live without --capture: [ ] or Tab cycle setups, 1 studio, 2 warm-side, -/= change intensity, 0/R reset intensity, F front, LMB orbit, RMB pan. Official capture injects SetPreset through those same APIs.".into(),
        setups: lights.setups.clone(),
        intensity: lights.intensity,
        materials: lists.to_vec(),
        shots: script.shots.clone(),
        notes: vec![
            "00 Vita at rest, front, studio (default) lighting. 01 same pose, warm-side lighting. 02 is the side-by-side comparison.".into(),
            "Material names are listed in materials.json for Vita and MPFB2; this does not edit the samples.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("lights-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(
        &out.join("00-studio-front.png"),
        "studio (default)  white key, 12 000 lux, ambient 400",
    );
    caption(
        &out.join("01-warm-side-front.png"),
        "warm-side  amber key from camera-right, dimmer fill",
    );
    let _ = composite_side_by_side(
        &out.join("00-studio-front.png"),
        &out.join("01-warm-side-front.png"),
        &out.join("02-compare-studio-vs-warm-side.png"),
        "studio (default)",
        "warm-side",
    );
    eprintln!("view-lights stills written under {}", out.display());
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
