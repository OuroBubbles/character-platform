//! Stage 1 live slice: desktop orbit/pan viewer of a Bevy-free core pose.
//! Reuses the existing Bevy preview window path. Not the physics-grab window.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_CAMERA_EYE, P001_HEIGHT, P001_LOOK_AT, P001_WIDTH, VITA_CAMERA_EYE, VITA_LOOK_AT,
};
use character_core::{Skeleton, SkeletonPose, Vec3 as CoreVec3};
use character_import_gltf::import_gltf;
use serde::Serialize;

pub struct LiveViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub pose: Option<PathBuf>,
    pub capture: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct OrbitRig {
    pub look_at: CoreVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl OrbitRig {
    pub fn from_eye_look(eye: CoreVec3, look_at: CoreVec3) -> Self {
        let rel = eye - look_at;
        let distance = rel.length().max(0.05);
        let yaw = rel.x.atan2(rel.z);
        let pitch = (rel.y / distance).clamp(-0.999, 0.999).asin();
        Self {
            look_at,
            yaw,
            pitch,
            distance,
        }
    }

    pub fn eye(&self) -> CoreVec3 {
        let cp = self.pitch.cos();
        self.look_at
            + CoreVec3::new(
                self.yaw.sin() * cp * self.distance,
                self.pitch.sin() * self.distance,
                self.yaw.cos() * cp * self.distance,
            )
    }

    /// Same function the mouse-drag handler and the scripted capture path call.
    pub fn orbit(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw += dyaw;
        self.pitch = (self.pitch + dpitch).clamp(-1.2, 1.2);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let eye = self.eye();
        let forward = (self.look_at - eye).normalize_or(-CoreVec3::Z);
        let right = forward.cross(CoreVec3::Y).normalize_or(CoreVec3::X);
        let up = right.cross(forward).normalize_or(CoreVec3::Y);
        self.look_at += right * dx + up * dy;
    }

    pub fn dolly(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.4, 12.0);
    }
}

pub(crate) fn is_vita_asset(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("vrm"))
        .unwrap_or(false)
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase().contains("vita"))
            .unwrap_or(false)
}

pub(crate) fn default_front(vita: bool) -> (CoreVec3, CoreVec3) {
    if vita {
        (
            CoreVec3::new(0.0, 1.35, -2.40),
            CoreVec3::new(VITA_LOOK_AT.x, VITA_LOOK_AT.y, VITA_LOOK_AT.z),
        )
    } else {
        (
            CoreVec3::new(0.0, 1.25, 2.40),
            CoreVec3::new(P001_LOOK_AT.x, P001_LOOK_AT.y, P001_LOOK_AT.z),
        )
    }
}

pub(crate) fn bvec3(v: CoreVec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn apply_rig_to_camera(rig: &OrbitRig, cam_e: &Query<Entity, With<Camera3d>>, xforms: &mut Query<&mut Transform>) {
    if let Ok(entity) = cam_e.single() {
        if let Ok(mut tf) = xforms.get_mut(entity) {
            *tf = Transform::from_translation(bvec3(rig.eye())).looking_at(bvec3(rig.look_at), Vec3::Y);
        }
    }
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource, Clone)]
struct Poses {
    rest: SkeletonPose,
    adjusted: SkeletonPose,
    pose_path: PathBuf,
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
enum ActivePose {
    Rest,
    Adjusted,
}

#[derive(Resource)]
struct Rig(OrbitRig);

#[derive(Resource)]
struct Pointer {
    orbit_down: bool,
    pan_down: bool,
}

#[derive(Clone, Copy)]
enum CaptureOp {
    SetPose(ActivePose),
    SetRigFront,
    Orbit { dyaw: f32, dpitch: f32 },
    Pan { dx: f32, dy: f32 },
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
    pose: String,
    eye: [f32; 3],
    look_at: [f32; 3],
    yaw_deg: f32,
    pitch_deg: f32,
    distance: f32,
}

#[derive(Resource)]
struct OutDir(PathBuf);

#[derive(Resource)]
struct CaptureEnabled(bool);

#[derive(Serialize)]
struct LiveReport {
    command: String,
    asset: String,
    pose_path: String,
    method: String,
    input: String,
    hand_rest_y: f32,
    hand_adjusted_y: f32,
    hand_dy_m: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

fn default_adjusted_pose_path() -> PathBuf {
    PathBuf::from("/workspace/character-platform-preview-p001-view/adjusted-pose.json")
}

pub fn run(opts: LiveViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-live: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
    let skeleton = asset.skeleton;
    let rest = SkeletonPose::rest(&skeleton);

    let pose_path = opts
        .pose
        .clone()
        .unwrap_or_else(default_adjusted_pose_path);
    anyhow::ensure!(
        pose_path.exists(),
        "adjusted pose JSON not found at {} (pass --pose)",
        pose_path.display()
    );
    let adjusted = SkeletonPose::load_json(&pose_path)?
        .recompute(&skeleton);
    // Keep a copy next to the live stills; do not write back into p001-view.
    let local_pose = opts.out.join("loaded-adjusted-pose.json");
    if pose_path.canonicalize().ok() != local_pose.canonicalize().ok() {
        adjusted.save_json(&local_pose)?;
    }
    rest.save_json(opts.out.join("rest-pose.json"))?;

    let hand = skeleton
        .find_by_name("hand_l")
        .context("character has no hand_l")?;
    let hand_rest = rest.worlds[hand.id.index()].translation;
    let hand_adj = adjusted.worlds[hand.id.index()].translation;
    eprintln!(
        "view-live: loaded {} ; left hand y rest {:.3} m, adjusted {:.3} m (dy {:.1} cm)",
        pose_path.display(),
        hand_rest.y,
        hand_adj.y,
        (hand_adj.y - hand_rest.y) * 100.0
    );
    if (hand_adj.y - hand_rest.y).abs() < 0.10 {
        anyhow::bail!(
            "loaded pose does not show a visible left-arm adjust (dy {:.3} m)",
            hand_adj.y - hand_rest.y
        );
    }

    let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
    let ground_y = asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let (front_eye, look) = default_front(vita);
    let front_rig = OrbitRig::from_eye_look(front_eye, look);
    // Seed the Bevy preview camera at the same front eye the live rig starts on.
    let start_eye = bvec3(front_eye);
    let start_look = bvec3(look);
    let _ = (P001_CAMERA_EYE, VITA_CAMERA_EYE);

    let orbit_yaw = if vita {
        // Toward the accepted Vita 3/4 (camera from +X, −Z).
        -55.0_f32.to_radians()
    } else {
        55.0_f32.to_radians()
    };
    let script = vec![
        CaptureOp::SetPose(ActivePose::Rest),
        CaptureOp::SetRigFront,
        CaptureOp::Shot("00-live-rest-front.png"),
        CaptureOp::Orbit {
            dyaw: orbit_yaw,
            dpitch: 0.0,
        },
        CaptureOp::Shot("01-live-rest-orbit.png"),
        CaptureOp::Pan { dx: 0.45, dy: 0.12 },
        CaptureOp::Shot("02-live-rest-orbit-pan.png"),
        CaptureOp::SetRigFront,
        CaptureOp::SetPose(ActivePose::Adjusted),
        CaptureOp::Shot("03-live-adjusted-front.png"),
        CaptureOp::Orbit {
            dyaw: orbit_yaw,
            dpitch: 0.0,
        },
        CaptureOp::Shot("04-live-adjusted-orbit.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view (LMB orbit, RMB pan, scroll zoom, R rest, A adjusted, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        asset_dir,
    ));
    add_preview_scene(&mut app, gltf_file, ground_y, start_eye, start_look);
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(Poses {
            rest,
            adjusted,
            pose_path: pose_path.clone(),
        })
        .insert_resource(ActivePose::Rest)
        .insert_resource(Rig(front_rig))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
        })
        .insert_resource(FrontRig(front_rig))
        .insert_resource(HandStats {
            rest_y: hand_rest.y,
            adjusted_y: hand_adj.y,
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
            "view-live capture: scripted orbit/pan uses the same OrbitRig functions as the mouse handler (injected camera path, not a human drag). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-live: real mouse. LMB drag orbits, RMB/MMB drag pans, scroll zooms, R rest, A adjusted pose, Esc/Q quits."
        );
    }
    app.run();
    Ok(())
}

#[derive(Resource, Clone, Copy)]
struct FrontRig(OrbitRig);

#[derive(Resource, Clone, Copy)]
struct HandStats {
    rest_y: f32,
    adjusted_y: f32,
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
        // Bevy motion: +x is right, +y is down.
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
    mut pose: ResMut<ActivePose>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) || keys.just_pressed(KeyCode::KeyQ) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::KeyR) {
        *pose = ActivePose::Rest;
        rig.0 = front.0;
    }
    if keys.just_pressed(KeyCode::KeyA) {
        *pose = ActivePose::Adjusted;
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    poses: Res<Poses>,
    active: Res<ActivePose>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let pose = match *active {
        ActivePose::Rest => &poses.rest,
        ActivePose::Adjusted => &poses.adjusted,
    };
    apply_skeleton_pose(&skeleton.0, pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    front: Res<FrontRig>,
    poses: Res<Poses>,
    hands: Res<HandStats>,
    mut script: ResMut<CaptureScript>,
    mut active: ResMut<ActivePose>,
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
        write_report_and_composites(&out.0, &poses, &hands, &script.shots);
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
            loop {
                match script.ops[script.index] {
                    CaptureOp::SetPose(p) => {
                        *active = p;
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
                    CaptureOp::Pan { dx, dy } => {
                        rig.0.pan(dx, dy);
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
                if script.index >= script.ops.len() {
                    break;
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
            script.shots.push(CapturedShot {
                name: name.to_string(),
                pose: match *active {
                    ActivePose::Rest => "rest".into(),
                    ActivePose::Adjusted => "adjusted".into(),
                },
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                yaw_deg: rig.0.yaw.to_degrees(),
                pitch_deg: rig.0.pitch.to_degrees(),
                distance: rig.0.distance,
            });
            eprintln!("view-live shot {name} pose={:?} eye={eye:?}", *active);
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

fn write_report_and_composites(
    out: &Path,
    poses: &Poses,
    hands: &HandStats,
    shots: &[CapturedShot],
) {
    let report = LiveReport {
        command: "view-live".into(),
        asset: "Vita / --asset".into(),
        pose_path: poses.pose_path.to_string_lossy().into(),
        method: "Live Bevy window on the existing preview_default_plugins / add_preview_scene path. The mesh is driven by a Bevy-free core SkeletonPose (rest, or the accepted adjusted JSON recomputed from locals). No Rapier, no L3 cloth/hair/bust, no kinematic lock. Camera is an OrbitRig; mouse drag and the official capture script both call OrbitRig::orbit / pan.".into(),
        input: "Official stills are from a scripted capture in the live window: injected camera motion through the same OrbitRig functions as the mouse handler, not a human dragging the mouse (Xvfb). The view --live / view-live window (without --capture) accepts real mouse orbit/pan.".into(),
        hand_rest_y: hands.rest_y,
        hand_adjusted_y: hands.adjusted_y,
        hand_dy_m: hands.adjusted_y - hands.rest_y,
        shots: shots.to_vec(),
        notes: vec![
            "This is a live viewer slice, not a ragdoll demo and not a redo of the accepted p001-view still-capture pipeline.".into(),
            "00/01/02 are rest; 03/04 are the accepted adjusted pose (dropped left arm) from the same live window.".into(),
            "00 vs 01 shows the orbit. 01 vs 02 shows the pan (character shifts in frame). 00 vs 03 and 01 vs 04 show the pose change at two camera angles.".into(),
        ],
    };
    // Fill asset path more accurately if we can from pose? leave as is; runner already logged it.
    let _ = std::fs::write(
        out.join("live-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    let _ = composite_side_by_side(
        &out.join("00-live-rest-front.png"),
        &out.join("01-live-rest-orbit.png"),
        &out.join("05-compare-rest-front-vs-orbit.png"),
        "live rest, front",
        "live rest, after orbit",
    );
    let _ = composite_side_by_side(
        &out.join("01-live-rest-orbit.png"),
        &out.join("02-live-rest-orbit-pan.png"),
        &out.join("06-compare-rest-orbit-vs-pan.png"),
        "live rest, after orbit",
        "live rest, after pan",
    );
    let _ = composite_side_by_side(
        &out.join("00-live-rest-front.png"),
        &out.join("03-live-adjusted-front.png"),
        &out.join("07-compare-rest-vs-adjusted-front.png"),
        "live rest, front",
        "live adjusted, front",
    );
    let _ = composite_side_by_side(
        &out.join("01-live-rest-orbit.png"),
        &out.join("04-live-adjusted-orbit.png"),
        &out.join("08-compare-rest-vs-adjusted-orbit.png"),
        "live rest, after orbit",
        "live adjusted, after orbit",
    );
    eprintln!("view-live stills written under {}", out.display());
}

pub(crate) fn stage_render_asset(asset_path: &Path, out: &Path) -> Result<(PathBuf, String)> {
    std::fs::create_dir_all(out)?;
    let ext = asset_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("vrm") {
        let dest = out.join("_scene.glb");
        std::fs::copy(asset_path, &dest)
            .with_context(|| format!("stage {} -> {}", asset_path.display(), dest.display()))?;
        return Ok((out.to_path_buf(), "_scene.glb".into()));
    }
    let asset_dir = asset_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let gltf_file = asset_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    Ok((asset_dir, gltf_file))
}

pub(crate) fn composite_side_by_side(
    left: &Path,
    right: &Path,
    out: &Path,
    left_label: &str,
    right_label: &str,
) -> Result<()> {
    const SCRIPT: &str = r#"
import sys
from PIL import Image, ImageDraw, ImageFont
left_path, right_path, out, left_label, right_label = sys.argv[1:6]
left = Image.open(left_path).convert("RGB")
right = Image.open(right_path).convert("RGB")
h = max(left.height, right.height)
w = left.width + right.width
canvas = Image.new("RGB", (w, h + 36), (28, 30, 36))
canvas.paste(left, (0, 36))
canvas.paste(right, (left.width, 36))
draw = ImageDraw.Draw(canvas)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 18)
except Exception:
    font = ImageFont.load_default()
draw.text((16, 8), left_label, fill=(235, 235, 235), font=font)
draw.text((left.width + 16, 8), right_label, fill=(235, 235, 235), font=font)
canvas.save(out)
"#;
    let status = std::process::Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(left)
        .arg(right)
        .arg(out)
        .arg(left_label)
        .arg(right_label)
        .status()
        .context("python composite")?;
    if !status.success() {
        anyhow::bail!("side-by-side composite failed for {}", out.display());
    }
    Ok(())
}
