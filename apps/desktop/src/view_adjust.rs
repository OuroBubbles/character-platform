//! Stage 1 live bone adjust: select a named core bone and rotate it in the
//! live view window. Not the physics-grab window, and not a reload of the
//! accepted upperarm_l pose JSON.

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
    adjustable_bones, max_world_translation_error, AdjustableBone, Skeleton, SkeletonPose,
    Vec3 as CoreVec3,
};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, composite_side_by_side, default_front, is_vita_asset, stage_render_asset,
    OrbitRig,
};

pub struct AdjustViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub bone: Option<String>,
    pub capture: bool,
}

/// Core-side picker + pose edit used by both the keyboard handler and the
/// official injected capture script.
pub struct PoseEditor {
    pub pose: SkeletonPose,
    pub rest: SkeletonPose,
    pub bones: Vec<AdjustableBone>,
    pub index: usize,
}

impl PoseEditor {
    pub fn new(skeleton: &Skeleton, start: Option<&str>) -> Result<Self> {
        let bones = adjustable_bones(skeleton);
        anyhow::ensure!(
            !bones.is_empty(),
            "skeleton has no adjustable humanoid bones"
        );
        let mut editor = Self {
            pose: SkeletonPose::rest(skeleton),
            rest: SkeletonPose::rest(skeleton),
            bones,
            index: 0,
        };
        if let Some(name) = start {
            anyhow::ensure!(
                editor.select(name),
                "bone '{name}' is not in the adjustable humanoid list"
            );
        }
        Ok(editor)
    }

    pub fn select(&mut self, name: &str) -> bool {
        if let Some(i) = self
            .bones
            .iter()
            .position(|b| b.name == name || b.source_name == name)
        {
            self.index = i;
            true
        } else {
            false
        }
    }

    pub fn cycle(&mut self, dir: i32) {
        let n = self.bones.len() as i32;
        if n == 0 {
            return;
        }
        self.index = ((self.index as i32 + dir).rem_euclid(n)) as usize;
    }

    pub fn current(&self) -> &AdjustableBone {
        &self.bones[self.index]
    }

    pub fn reset(&mut self) {
        self.pose = self.rest.clone();
    }

    /// Rotate the currently selected bone in world space. Children follow FK.
    pub fn rotate_selected(
        &mut self,
        skeleton: &Skeleton,
        axis: CoreVec3,
        angle_rad: f32,
    ) -> Result<()> {
        let name = self.current().name.clone();
        self.pose = self
            .pose
            .rotate_bone_world(skeleton, &name, axis, angle_rad)
            .with_context(|| format!("rotate_bone_world failed for {name}"))?;
        Ok(())
    }
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct Editor(PoseEditor);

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
struct RotateAxis(CoreVec3);

#[derive(Resource)]
struct OutDir(PathBuf);

#[derive(Resource)]
struct CaptureEnabled(bool);

#[derive(Clone, Copy)]
enum CaptureOp {
    Reset,
    Select(&'static str),
    Rotate { axis: CoreVec3, angle_rad: f32 },
    SetRigFront,
    Orbit { dyaw: f32, dpitch: f32 },
    Save,
    Load,
    Shot(&'static str),
}

#[derive(Resource)]
struct CaptureScript {
    ops: Vec<CaptureOp>,
    index: usize,
    wait: u32,
    phase: CapturePhase,
    shots: Vec<CapturedShot>,
    saved_path: PathBuf,
    reload_err: Option<f32>,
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
    pose_label: String,
    bone: String,
    bone_source: String,
    eye: [f32; 3],
    look_at: [f32; 3],
}

#[derive(Serialize)]
struct AdjustReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    bones_used: Vec<String>,
    saved_pose: String,
    reload_max_world_error_m: Option<f32>,
    head_yaw_deg: f32,
    hand_r_rest_y: f32,
    hand_r_adjusted_y: f32,
    hand_r_dy_m: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: AdjustViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-adjust: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
    let skeleton = asset.skeleton;
    let mut editor = PoseEditor::new(&skeleton, opts.bone.as_deref())?;

    let hierarchy = skeleton.hierarchy_dump();
    let mut listing = String::from("# Adjustable humanoid bones (core picker list)\n");
    for (i, b) in editor.bones.iter().enumerate() {
        listing.push_str(&format!(
            "{:2}  {:<14}  source {}\n",
            i, b.name, b.source_name
        ));
    }
    listing.push_str("\n# Full skeleton hierarchy (source names, [role] when aliased)\n");
    listing.push_str(&hierarchy);
    listing.push('\n');
    std::fs::write(opts.out.join("bone-hierarchy.txt"), &listing)?;

    let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
    let ground_y = asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let (front_eye, look) = default_front(vita);
    let front_rig = OrbitRig::from_eye_look(front_eye, look);
    let orbit_yaw = if vita {
        -55.0_f32.to_radians()
    } else {
        55.0_f32.to_radians()
    };

    // Official script: two different named bones (head yaw, then upperarm_r
    // drop), then a combined pose that is saved and reloaded. Not the
    // accepted upperarm_l JSON.
    let script = vec![
        CaptureOp::Reset,
        CaptureOp::SetRigFront,
        CaptureOp::Shot("00-rest-front.png"),
        CaptureOp::Select("head"),
        CaptureOp::Rotate {
            axis: CoreVec3::Y,
            angle_rad: 50.0_f32.to_radians(),
        },
        CaptureOp::Shot("01-head-yaw-front.png"),
        CaptureOp::Orbit {
            dyaw: orbit_yaw,
            dpitch: 0.0,
        },
        CaptureOp::Shot("02-head-yaw-orbit.png"),
        CaptureOp::Reset,
        CaptureOp::SetRigFront,
        CaptureOp::Select("upperarm_r"),
        CaptureOp::Rotate {
            axis: CoreVec3::Z,
            angle_rad: -80.0_f32.to_radians(),
        },
        CaptureOp::Shot("03-upperarm-r-front.png"),
        CaptureOp::Reset,
        CaptureOp::Select("head"),
        CaptureOp::Rotate {
            axis: CoreVec3::Y,
            angle_rad: 50.0_f32.to_radians(),
        },
        CaptureOp::Select("upperarm_r"),
        CaptureOp::Rotate {
            axis: CoreVec3::Z,
            angle_rad: -80.0_f32.to_radians(),
        },
        CaptureOp::Save,
        CaptureOp::Shot("04-combined-front.png"),
        CaptureOp::Orbit {
            dyaw: orbit_yaw,
            dpitch: 0.0,
        },
        CaptureOp::Shot("05-combined-orbit.png"),
        CaptureOp::SetRigFront,
        CaptureOp::Load,
        CaptureOp::Shot("06-reloaded-front.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-adjust ([ ] cycle bone, -/= rotate, X/Y/Z axis, R rest, S save, L load, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        asset_dir,
    ));
    add_preview_scene(
        &mut app,
        gltf_file,
        ground_y,
        crate::view_live::bvec3(front_eye),
        crate::view_live::bvec3(look),
    );
    // bvec3 is pub(crate) — use it via the module. Need to export if not already.
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(Editor(editor))
        .insert_resource(Rig(front_rig))
        .insert_resource(FrontRig(front_rig))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(RotateAxis(CoreVec3::Y))
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.to_string_lossy().into()))
        .insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
            saved_path: opts.out.join("adjusted-pose.json"),
            reload_err: None,
        })
        .add_systems(
            Update,
            (
                handle_mouse,
                handle_keys,
                apply_pose_and_camera,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-adjust capture: injected Select/Rotate/Orbit/Save/Load through the same PoseEditor and OrbitRig as the live keys/mouse (not a human drag). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-adjust: [ ] cycle bone, -/= rotate 10°, X/Y/Z set axis, R reset pose, S save, L load, LMB orbit, RMB pan, Esc quits."
        );
        eprintln!(
            "  selected: {} ({})",
            /* placeholder, printed after run starts via first apply */ "see window / stderr as you cycle",
            ""
        );
    }
    app.run();
    Ok(())
}

#[derive(Resource)]
struct AssetLabel(String);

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
    skeleton: Res<SharedSkeleton>,
    mut editor: ResMut<Editor>,
    mut axis: ResMut<RotateAxis>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    out: Res<OutDir>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        editor.0.cycle(-1);
        let b = editor.0.current();
        eprintln!("view-adjust: selected {} ({})", b.name, b.source_name);
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        editor.0.cycle(1);
        let b = editor.0.current();
        eprintln!("view-adjust: selected {} ({})", b.name, b.source_name);
    }
    if keys.just_pressed(KeyCode::KeyX) {
        axis.0 = CoreVec3::X;
        eprintln!("view-adjust: axis X");
    }
    if keys.just_pressed(KeyCode::KeyY) {
        axis.0 = CoreVec3::Y;
        eprintln!("view-adjust: axis Y");
    }
    if keys.just_pressed(KeyCode::KeyZ) {
        axis.0 = CoreVec3::Z;
        eprintln!("view-adjust: axis Z");
    }
    let step = 10.0_f32.to_radians();
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::Period) {
        if let Err(e) = editor.0.rotate_selected(&skeleton.0, axis.0, step) {
            eprintln!("view-adjust rotate: {e:#}");
        }
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::Comma) {
        if let Err(e) = editor.0.rotate_selected(&skeleton.0, axis.0, -step) {
            eprintln!("view-adjust rotate: {e:#}");
        }
    }
    if keys.just_pressed(KeyCode::KeyR) {
        editor.0.reset();
        rig.0 = front.0;
        eprintln!("view-adjust: pose reset to rest");
    }
    if keys.just_pressed(KeyCode::KeyS) {
        let path = out.0.join("adjusted-pose.json");
        if let Err(e) = editor.0.pose.save_json(&path) {
            eprintln!("view-adjust save: {e}");
        } else {
            eprintln!("view-adjust: saved {}", path.display());
        }
    }
    if keys.just_pressed(KeyCode::KeyL) {
        let path = out.0.join("adjusted-pose.json");
        match SkeletonPose::load_json(&path) {
            Ok(p) => {
                editor.0.pose = p.recompute(&skeleton.0);
                eprintln!("view-adjust: loaded {}", path.display());
            }
            Err(e) => eprintln!("view-adjust load: {e}"),
        }
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    editor: Res<Editor>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    apply_skeleton_pose(&skeleton.0, &editor.0.pose, &names, &mut xforms, &acc);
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
    skeleton: Res<SharedSkeleton>,
    mut script: ResMut<CaptureScript>,
    mut editor: ResMut<Editor>,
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
        finalize(&out.0, &asset.0, &skeleton.0, &editor, &script);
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
                    CaptureOp::Reset => {
                        editor.0.reset();
                        script.index += 1;
                    }
                    CaptureOp::Select(name) => {
                        if !editor.0.select(name) {
                            eprintln!("view-adjust: select '{name}' failed");
                        } else {
                            let b = editor.0.current();
                            eprintln!("view-adjust: selected {} ({})", b.name, b.source_name);
                        }
                        script.index += 1;
                    }
                    CaptureOp::Rotate { axis, angle_rad } => {
                        if let Err(e) = editor.0.rotate_selected(&skeleton.0, axis, angle_rad) {
                            eprintln!("view-adjust rotate: {e:#}");
                        }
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
                    CaptureOp::Save => {
                        if let Err(e) = editor.0.pose.save_json(&script.saved_path) {
                            eprintln!("view-adjust save: {e}");
                        } else {
                            eprintln!("view-adjust: saved {}", script.saved_path.display());
                        }
                        script.index += 1;
                    }
                    CaptureOp::Load => {
                        match SkeletonPose::load_json(&script.saved_path) {
                            Ok(p) => {
                                let loaded = p.recompute(&skeleton.0);
                                let err = max_world_translation_error(&editor.0.pose, &loaded);
                                script.reload_err = Some(err);
                                editor.0.pose = loaded;
                                eprintln!(
                                    "view-adjust: loaded {}, max world err {:.6} m",
                                    script.saved_path.display(),
                                    err
                                );
                            }
                            Err(e) => eprintln!("view-adjust load: {e}"),
                        }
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
            let b = editor.0.current();
            script.shots.push(CapturedShot {
                name: name.to_string(),
                pose_label: shot_label(name),
                bone: b.name.clone(),
                bone_source: b.source_name.clone(),
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
            });
            eprintln!("view-adjust shot {name} bone={} eye={eye:?}", b.name);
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

fn shot_label(name: &str) -> String {
    name.trim_end_matches(".png").to_string()
}

fn finalize(
    out: &Path,
    asset: &str,
    skeleton: &Skeleton,
    editor: &Editor,
    script: &CaptureScript,
) {
    // Metrics from the combined saved pose if present, else current.
    let combined = SkeletonPose::load_json(&script.saved_path)
        .map(|p| p.recompute(skeleton))
        .ok();
    let pose = combined.as_ref().unwrap_or(&editor.0.pose);
    let rest = &editor.0.rest;
    let mut head_yaw = 0.0f32;
    if let Some(head) = skeleton.find_by_name("head") {
        let q = rest.worlds[head.id.index()].rotation.inverse()
            * pose.worlds[head.id.index()].rotation;
        let (_axis, angle) = q.to_axis_angle();
        head_yaw = angle.to_degrees();
    }
    let (hand_rest_y, hand_adj_y) = skeleton
        .find_by_name("hand_r")
        .map(|h| {
            (
                rest.worlds[h.id.index()].translation.y,
                pose.worlds[h.id.index()].translation.y,
            )
        })
        .unwrap_or((0.0, 0.0));

    let report = AdjustReport {
        command: "view-adjust".into(),
        asset: asset.into(),
        method: "Live Bevy window on the existing preview path. A core PoseEditor selects any humanoid bone from adjustable_bones() and calls SkeletonPose::rotate_bone_world (Bevy-free). Children follow FK; the mesh is skinned from those locals. Official stills adjust head (world Y) and upperarm_r (world Z), then save/load the combined pose as existing SkeletonPose JSON. This is not a reload of the accepted upperarm_l JSON.".into(),
        input: "Official stills are injected Select/Rotate/Orbit/Save/Load through the same PoseEditor and OrbitRig as the live keyboard and mouse, not a human drag (Xvfb). Without --capture: [ ] cycles bones, -/= rotates 10°, X/Y/Z sets the axis, R resets, S/L save/load, LMB orbit, RMB pan.".into(),
        bones_used: vec![
            "head (J_Bip_C_Head, +50° world Y)".into(),
            "upperarm_r (J_Bip_R_UpperArm, -80° world Z)".into(),
        ],
        saved_pose: script.saved_path.to_string_lossy().into(),
        reload_max_world_error_m: script.reload_err,
        head_yaw_deg: head_yaw,
        hand_r_rest_y: hand_rest_y,
        hand_r_adjusted_y: hand_adj_y,
        hand_r_dy_m: hand_adj_y - hand_rest_y,
        shots: script.shots.clone(),
        notes: vec![
            "00 rest; 01/02 head yaw at front and after orbit; 03 upperarm_r only; 04/05 combined; 06 reload of the saved combined JSON.".into(),
            "bone-hierarchy.txt lists the core picker (every humanoid role present) and the full hierarchy.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("adjust-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );

    caption(
        &out.join("00-rest-front.png"),
        "rest  (no bone edit)",
    );
    caption(
        &out.join("01-head-yaw-front.png"),
        "selected head (J_Bip_C_Head)  +50° world Y",
    );
    caption(
        &out.join("02-head-yaw-orbit.png"),
        "selected head (J_Bip_C_Head)  +50° world Y, after orbit",
    );
    caption(
        &out.join("03-upperarm-r-front.png"),
        "selected upperarm_r (J_Bip_R_UpperArm)  -80° world Z",
    );
    caption(
        &out.join("04-combined-front.png"),
        "head yaw + upperarm_r drop  (saved SkeletonPose JSON)",
    );
    caption(
        &out.join("05-combined-orbit.png"),
        "head yaw + upperarm_r drop, after orbit",
    );
    caption(
        &out.join("06-reloaded-front.png"),
        "reloaded from adjusted-pose.json",
    );

    let _ = composite_side_by_side(
        &out.join("00-rest-front.png"),
        &out.join("01-head-yaw-front.png"),
        &out.join("07-compare-rest-vs-head.png"),
        "rest",
        "head +50° yaw",
    );
    let _ = composite_side_by_side(
        &out.join("00-rest-front.png"),
        &out.join("03-upperarm-r-front.png"),
        &out.join("08-compare-rest-vs-upperarm-r.png"),
        "rest",
        "upperarm_r dropped",
    );
    let _ = composite_side_by_side(
        &out.join("04-combined-front.png"),
        &out.join("06-reloaded-front.png"),
        &out.join("09-compare-combined-vs-reloaded.png"),
        "combined (saved)",
        "reloaded from JSON",
    );
    eprintln!("view-adjust stills written under {}", out.display());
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
