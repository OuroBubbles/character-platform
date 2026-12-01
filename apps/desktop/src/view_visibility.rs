//! Stage 1 live part visibility: hide and show named character meshes
//! in the same live view window. Not a shader trick and not a delete.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_HEIGHT, P001_WIDTH,
};
use character_core::{PartVisibility, Skeleton, SkeletonPose};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};

pub struct VisibilityViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
    pub part: Option<String>,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct RestPose(SkeletonPose);

#[derive(Resource)]
struct Parts(PartVisibility);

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
    Hide(&'static str),
    ShowAll,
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
    hidden: Vec<String>,
    selected: String,
}

#[derive(Serialize)]
struct VisibilityReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    parts: Vec<PartDump>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

#[derive(Serialize)]
struct PartDump {
    id: String,
    display_name: String,
    aliases: Vec<String>,
    match_names: Vec<String>,
}

pub fn run(opts: VisibilityViewOptions) -> Result<()> {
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
    let mut parts = PartVisibility::from_primitives(&imported.mesh_primitives);
    anyhow::ensure!(
        parts.parts.len() >= 2,
        "need at least two named parts to toggle, found {}",
        parts.parts.len()
    );
    if let Some(q) = opts.part.as_deref() {
        parts
            .select(q)
            .map_err(|e| anyhow::anyhow!(e))?;
    } else if parts.select("hair").is_err() {
        parts.selected = 0;
    }
    eprintln!(
        "view-visibility: {} parts [{}], selected {}",
        parts.parts.len(),
        parts
            .parts
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        parts.current().map(|p| p.id.as_str()).unwrap_or("?")
    );

    let skeleton = imported.skeleton;
    let rest = SkeletonPose::rest(&skeleton);
    let ground_y = imported.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let vita = is_vita_asset(&asset_path);
    let (eye, look) = default_front(vita);
    let front = OrbitRig::from_eye_look(eye, look);
    let (_asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;

    let script = vec![
        CaptureOp::SetRigFront,
        CaptureOp::ShowAll,
        CaptureOp::Shot("00-all-visible.png"),
        CaptureOp::Hide("hair"),
        CaptureOp::Shot("01-hide-hair.png"),
        CaptureOp::Hide("clothing"),
        CaptureOp::Shot("02-hide-hair-and-clothing.png"),
        CaptureOp::ShowAll,
        CaptureOp::Shot("03-shown-again.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-visibility ([ ] cycle part, H hide/show, 0 show all, LMB orbit, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    add_preview_scene(&mut app, gltf_file, ground_y, bvec3(front.eye()), bvec3(front.look_at));
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(RestPose(rest))
        .insert_resource(Parts(parts))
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
                apply_part_visibility,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-visibility capture: injected Hide/ShowAll/Orbit through the same PartVisibility / OrbitRig as the live keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-visibility: [ ] cycle named part, H toggle hide/show, 0/R show all, LMB orbit, RMB pan, Esc quits."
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
    mut parts: ResMut<Parts>,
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
    if keys.just_pressed(KeyCode::BracketLeft) || keys.just_pressed(KeyCode::BracketRight) {
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        let cycled = parts.0.cycle(dir).map(|p| (p.id.clone(), p.display_name.clone()));
        if let Some((id, display)) = cycled {
            let hidden = parts.0.is_hidden_id(&id);
            eprintln!("view-visibility: selected {id} ({display}) hidden={hidden}");
        }
    }
    if keys.just_pressed(KeyCode::KeyH) {
        if let Some((p, hidden)) = parts.0.toggle_current() {
            eprintln!(
                "view-visibility: {} {}",
                p.id,
                if hidden { "hidden" } else { "shown" }
            );
        }
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        parts.0.show_all();
        rig.0 = front.0;
        eprintln!("view-visibility: show all");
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

fn apply_part_visibility(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    parts: Res<Parts>,
    names: Query<(Entity, &Name), With<Mesh3d>>,
    mut vis: Query<&mut Visibility>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    for (e, name) in names.iter() {
        let n = name.as_str();
        if !parts.0.manages_entity(n) {
            continue;
        }
        let Ok(mut v) = vis.get_mut(e) else {
            continue;
        };
        *v = if parts.0.hides_entity(n) {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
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
    mut parts: ResMut<Parts>,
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
        finalize(&out.0, &asset.0, &parts.0, &script);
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
                    CaptureOp::SetRigFront => {
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::ShowAll => {
                        parts.0.show_all();
                        eprintln!("view-visibility: show all");
                        script.index += 1;
                    }
                    CaptureOp::Hide(name) => {
                        match parts.0.hide(name) {
                            Ok(p) => eprintln!("view-visibility: hide {}", p.id),
                            Err(e) => eprintln!("view-visibility hide {name}: {e}"),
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
                hidden: parts.0.hidden.clone(),
                selected: parts
                    .0
                    .current()
                    .map(|p| p.id.clone())
                    .unwrap_or_default(),
            });
            eprintln!(
                "view-visibility shot {name} hidden=[{}]",
                parts.0.hidden.join(", ")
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

fn finalize(out: &Path, asset: &str, parts: &PartVisibility, script: &CaptureScript) {
    let report = VisibilityReport {
        command: "view-visibility".into(),
        asset: asset.into(),
        method: "Bevy-free PartVisibility built from imported mesh/node/material primitive names. hide/show/toggle/cycle/select are used by the live keys and by official injected Hide/ShowAll. Applying Visibility::Hidden / Visible on the named Mesh3d primitives; the asset is not deleted and this is not a shader trick.".into(),
        input: "Official stills are injected Hide/ShowAll through the same PartVisibility API as the live keys, not a human keypress (Xvfb). Without --capture: [ ] cycle part, H toggle, 0/R show all, LMB orbit, RMB pan.".into(),
        parts: parts
            .parts
            .iter()
            .map(|p| PartDump {
                id: p.id.clone(),
                display_name: p.display_name.clone(),
                aliases: p.aliases.clone(),
                match_names: p.match_names.clone(),
            })
            .collect(),
        shots: script.shots.clone(),
        notes: vec![
            "00 all parts visible. 01 hide named part hair (Hair001 primitives + Body HairBack). 02 also hide named part clothing (Body tops and shoes primitives). 03 show all again. 04/05/06 are comparisons. 00 and 03 use the same caption so restore can be judged for bit-identity.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("visibility-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    let all_label = "Vita rest, all parts visible";
    caption(&out.join("00-all-visible.png"), all_label);
    caption(
        &out.join("01-hide-hair.png"),
        "hidden: hair (Hair001 + HairBack)",
    );
    caption(
        &out.join("02-hide-hair-and-clothing.png"),
        "hidden: hair + clothing (tops and shoes)",
    );
    caption(&out.join("03-shown-again.png"), all_label);
    let _ = composite_side_by_side(
        &out.join("00-all-visible.png"),
        &out.join("01-hide-hair.png"),
        &out.join("04-compare-all-vs-hide-hair.png"),
        "all visible",
        "hair hidden",
    );
    let _ = composite_side_by_side(
        &out.join("01-hide-hair.png"),
        &out.join("02-hide-hair-and-clothing.png"),
        &out.join("05-compare-hide-hair-vs-hair-and-clothing.png"),
        "hair hidden",
        "hair + clothing hidden",
    );
    let _ = composite_side_by_side(
        &out.join("00-all-visible.png"),
        &out.join("03-shown-again.png"),
        &out.join("06-compare-all-vs-shown-again.png"),
        "all visible",
        "shown again",
    );
    eprintln!("view-visibility stills written under {}", out.display());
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
