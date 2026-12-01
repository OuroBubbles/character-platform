//! Click-to-pick a bone in the live adjust window.
//!
//! Stays on the existing Bevy preview / view-adjust path. Picking goes through
//! the Bevy-free `pick_bone` ray/hit API (skinned-mesh triangles, with a bone
//! volume fallback). Official stills inject a screen click that is unprojected
//! through the same camera path as a live Ctrl+LMB, then that world ray is
//! passed to `pick_bone`. This is not `PoseEditor::select("name")` alone, and
//! it is not the physics grab window.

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
    bone_aim_point, pick_bone, PickMesh, PickRay, Skeleton, Vec3 as CoreVec3,
};
use character_import_gltf::{extract_pick_meshes, import_gltf};
use serde::Serialize;

use crate::view_adjust::PoseEditor;
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};

pub struct PickViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct PickMeshes(Vec<PickMesh>);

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

#[derive(Resource)]
struct AssetLabel(String);

#[derive(Resource)]
struct CueState {
    visible: bool,
    entity: Option<Entity>,
}

#[derive(Component)]
struct PickGizmo;

#[derive(Clone, Serialize)]
struct PickRecord {
    expected: String,
    bone: String,
    bone_source: String,
    method: String,
    hit_joint: String,
    t: f32,
    point: [f32; 3],
    screen: [f32; 2],
    used_viewport_unproject: bool,
}

#[derive(Clone, Copy)]
enum CaptureOp {
    Reset,
    SetRigFront,
    HideCue,
    ShowCue,
    /// Aim at the mid-point of this bone, unproject through the live camera,
    /// and run `pick_bone` on that ray.
    PickAim(&'static str),
    Rotate { axis: CoreVec3, angle_rad: f32 },
    Shot(&'static str),
}

#[derive(Resource)]
struct CaptureScript {
    ops: Vec<CaptureOp>,
    index: usize,
    wait: u32,
    phase: CapturePhase,
    shots: Vec<CapturedShot>,
    picks: Vec<PickRecord>,
    pick_retries: u32,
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
    cue_visible: bool,
    eye: [f32; 3],
}

#[derive(Serialize)]
struct PickReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    bones_picked: Vec<String>,
    picks: Vec<PickRecord>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: PickViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-pick: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let meshes = extract_pick_meshes(&asset_path).with_context(|| "extract_pick_meshes")?;
    eprintln!(
        "view-pick: {} pickable primitives (Face/Body; hair skipped)",
        meshes.len()
    );
    let vita = is_vita_asset(&asset_path);
    let skeleton = asset.skeleton;
    let editor = PoseEditor::new(&skeleton, None)?;

    let listing = {
        let mut s = String::from("# Click-to-pick bones (core pick_bone + PoseEditor)\n");
        s.push_str("# Live: Ctrl+LMB casts a pointer ray through the skinned mesh.\n");
        s.push_str("# Unmodified LMB still orbits. [ ] cycles as a keyboard fallback.\n\n");
        for (i, b) in editor.bones.iter().enumerate() {
            s.push_str(&format!(
                "{:2}  {:<14}  source {}\n",
                i, b.name, b.source_name
            ));
        }
        s.push('\n');
        s
    };
    std::fs::write(opts.out.join("bone-hierarchy.txt"), &listing)?;

    let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
    let ground_y = asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let (front_eye, look) = default_front(vita);
    let front_rig = OrbitRig::from_eye_look(front_eye, look);

    let script = vec![
        CaptureOp::Reset,
        CaptureOp::SetRigFront,
        CaptureOp::HideCue,
        CaptureOp::Shot("00-rest-front.png"),
        CaptureOp::PickAim("head"),
        CaptureOp::ShowCue,
        CaptureOp::Shot("01-picked-head.png"),
        CaptureOp::PickAim("upperarm_r"),
        CaptureOp::ShowCue,
        CaptureOp::Shot("02-picked-upperarm-r.png"),
        CaptureOp::Rotate {
            axis: CoreVec3::Z,
            angle_rad: -80.0_f32.to_radians(),
        },
        CaptureOp::Shot("03-adjusted-upperarm-r.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-pick (Ctrl+LMB pick bone, [ ] cycle, -/= rotate, LMB orbit, Esc quit)",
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
        .insert_resource(PickMeshes(meshes))
        .insert_resource(Editor(editor))
        .insert_resource(Rig(front_rig))
        .insert_resource(FrontRig(front_rig))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(RotateAxis(CoreVec3::Z))
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.to_string_lossy().into()))
        .insert_resource(CueState {
            visible: false,
            entity: None,
        })
        .insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
            picks: Vec::new(),
            pick_retries: 0,
        })
        .add_systems(
            Update,
            (
                spawn_gizmo,
                handle_mouse,
                handle_keys,
                apply_pose_and_camera,
                update_gizmo,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-pick capture: official stills inject a screen click through Camera::viewport_to_world, then pick_bone (mesh/volume ray hit). Not a human click (Xvfb), and not PoseEditor::select alone. stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-pick: Ctrl+LMB picks a bone (ray against the skinned mesh). Unmodified LMB orbits, RMB pans. [ ] cycles as a fallback, -/= rotates 10°, X/Y/Z sets the axis, R resets, Esc quits."
        );
    }
    app.run();
    Ok(())
}

fn spawn_gizmo(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cue: ResMut<CueState>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
) {
    if cue.entity.is_some() || !ready.0 || !acc.ready {
        return;
    }
    let entity = commands
        .spawn((
            Mesh3d(meshes.add(Sphere::new(0.075))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(1.0, 0.85, 0.08),
                emissive: LinearRgba::rgb(5.0, 3.6, 0.2),
                unlit: true,
                perceptual_roughness: 1.0,
                metallic: 0.0,
                ..default()
            })),
            Transform::from_translation(Vec3::new(0.0, -10.0, 0.0)),
            Visibility::Hidden,
            PickGizmo,
        ))
        .id();
    cue.entity = Some(entity);
}

fn world_ray_from_screen(
    camera: &Camera,
    cam_tf: &GlobalTransform,
    screen: Vec2,
) -> Option<PickRay> {
    let ray = camera.viewport_to_world(cam_tf, screen).ok()?;
    let dir = ray.direction;
    Some(PickRay::new(
        CoreVec3::new(ray.origin.x, ray.origin.y, ray.origin.z),
        CoreVec3::new(dir.x, dir.y, dir.z),
    ))
}

fn apply_hit(editor: &mut PoseEditor, hit: &character_core::BoneHit) -> bool {
    editor.select(hit.name())
}

fn handle_mouse(
    capture: Res<CaptureEnabled>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut motion: EventReader<MouseMotion>,
    mut wheel: EventReader<MouseWheel>,
    mut pointer: ResMut<Pointer>,
    mut rig: ResMut<Rig>,
    windows: Query<&Window>,
    cam_q: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    skeleton: Res<SharedSkeleton>,
    meshes: Res<PickMeshes>,
    mut editor: ResMut<Editor>,
    mut cue: ResMut<CueState>,
) {
    if capture.0 {
        motion.clear();
        wheel.clear();
        return;
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    if buttons.just_pressed(MouseButton::Left) && ctrl {
        if let (Ok(window), Ok((camera, cam_tf))) = (windows.single(), cam_q.single()) {
            if let Some(screen) = window.cursor_position() {
                if let Some(ray) = world_ray_from_screen(camera, cam_tf, screen) {
                    if let Some(hit) =
                        pick_bone(&ray, &skeleton.0, &editor.0.pose, &meshes.0, Some(&editor.0.bones))
                    {
                        if apply_hit(&mut editor.0, &hit) {
                            cue.visible = true;
                            eprintln!(
                                "view-pick: Ctrl+LMB hit {} ({}) via {} joint {} t={:.3}",
                                hit.name(),
                                hit.bone.source_name,
                                hit.method,
                                hit.hit_joint,
                                hit.t
                            );
                        }
                    } else {
                        eprintln!("view-pick: Ctrl+LMB ray missed");
                    }
                }
            }
        }
    }
    pointer.orbit_down = buttons.pressed(MouseButton::Left)
        && !ctrl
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
    mut cue: ResMut<CueState>,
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
        cue.visible = true;
        let b = editor.0.current();
        eprintln!("view-pick: cycle {} ({})", b.name, b.source_name);
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        editor.0.cycle(1);
        cue.visible = true;
        let b = editor.0.current();
        eprintln!("view-pick: cycle {} ({})", b.name, b.source_name);
    }
    if keys.just_pressed(KeyCode::KeyX) {
        axis.0 = CoreVec3::X;
        eprintln!("view-pick: axis X");
    }
    if keys.just_pressed(KeyCode::KeyY) {
        axis.0 = CoreVec3::Y;
        eprintln!("view-pick: axis Y");
    }
    if keys.just_pressed(KeyCode::KeyZ) {
        axis.0 = CoreVec3::Z;
        eprintln!("view-pick: axis Z");
    }
    let step = 10.0_f32.to_radians();
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::Period) {
        if let Err(e) = editor.0.rotate_selected(&skeleton.0, axis.0, step) {
            eprintln!("view-pick rotate: {e:#}");
        }
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::Comma) {
        if let Err(e) = editor.0.rotate_selected(&skeleton.0, axis.0, -step) {
            eprintln!("view-pick rotate: {e:#}");
        }
    }
    if keys.just_pressed(KeyCode::KeyR) {
        editor.0.reset();
        rig.0 = front.0;
        cue.visible = false;
        eprintln!("view-pick: pose reset to rest");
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

fn update_gizmo(
    cue: Res<CueState>,
    skeleton: Res<SharedSkeleton>,
    editor: Res<Editor>,
    rig: Res<Rig>,
    mut q: Query<(&mut Transform, &mut Visibility), With<PickGizmo>>,
) {
    let Ok((mut tf, mut vis)) = q.single_mut() else {
        return;
    };
    if !cue.visible {
        *vis = Visibility::Hidden;
        return;
    }
    let name = editor.0.current().name.as_str();
    let Some(aim) = bone_aim_point(&skeleton.0, &editor.0.pose, name) else {
        *vis = Visibility::Hidden;
        return;
    };
    let eye = rig.0.eye();
    let to_cam = (eye - aim).normalize_or(CoreVec3::NEG_Z) * 0.06;
    let p = aim + to_cam;
    *tf = Transform::from_translation(Vec3::new(p.x, p.y, p.z));
    *vis = Visibility::Visible;
}

fn try_injected_pick(
    expected: &str,
    camera: &Camera,
    cam_tf: &GlobalTransform,
    skeleton: &Skeleton,
    editor: &PoseEditor,
    meshes: &[PickMesh],
) -> Result<PickRecord, String> {
    let aim = bone_aim_point(skeleton, &editor.pose, expected)
        .ok_or_else(|| format!("no aim point for {expected}"))?;
    let aim_b = Vec3::new(aim.x, aim.y, aim.z);
    let (ray, screen, used_unproject) = if let Ok(screen) = camera.world_to_viewport(cam_tf, aim_b)
    {
        match world_ray_from_screen(camera, cam_tf, screen) {
            Some(ray) => (ray, [screen.x, screen.y], true),
            None => {
                // Camera projection worked but unproject failed; still a world ray
                // through the same aim point (same picker, no name-only select).
                let eye = cam_tf.translation();
                (
                    PickRay::through(
                        CoreVec3::new(eye.x, eye.y, eye.z),
                        aim,
                    ),
                    [screen.x, screen.y],
                    false,
                )
            }
        }
    } else {
        let eye = cam_tf.translation();
        (
            PickRay::through(CoreVec3::new(eye.x, eye.y, eye.z), aim),
            [0.0, 0.0],
            false,
        )
    };
    let hit = pick_bone(&ray, skeleton, &editor.pose, meshes, Some(&editor.bones))
        .ok_or_else(|| format!("pick_bone missed for {expected}"))?;
    if hit.name() != expected {
        return Err(format!(
            "aimed at {expected} but pick_bone hit {} via {} joint {}",
            hit.name(),
            hit.method,
            hit.hit_joint
        ));
    }
    Ok(PickRecord {
        expected: expected.into(),
        bone: hit.name().to_string(),
        bone_source: hit.bone.source_name.clone(),
        method: hit.method.to_string(),
        hit_joint: hit.hit_joint.clone(),
        t: hit.t,
        point: [hit.point.x, hit.point.y, hit.point.z],
        screen,
        used_viewport_unproject: used_unproject,
    })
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
    meshes: Res<PickMeshes>,
    cam_q: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut script: ResMut<CaptureScript>,
    mut editor: ResMut<Editor>,
    mut rig: ResMut<Rig>,
    mut cue: ResMut<CueState>,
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
        finalize(&out.0, &asset.0, &script);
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
                    CaptureOp::SetRigFront => {
                        rig.0 = front.0;
                        script.index += 1;
                        // Let the camera GlobalTransform catch up before a pick.
                        break;
                    }
                    CaptureOp::HideCue => {
                        cue.visible = false;
                        script.index += 1;
                    }
                    CaptureOp::ShowCue => {
                        cue.visible = true;
                        script.index += 1;
                    }
                    CaptureOp::PickAim(name) => {
                        let Ok((camera, cam_tf)) = cam_q.single() else {
                            script.pick_retries += 1;
                            if script.pick_retries > 60 {
                                eprintln!("view-pick: no camera for injected pick of {name}");
                                exit.write(AppExit::from_code(2));
                            }
                            return;
                        };
                        match try_injected_pick(
                            name,
                            camera,
                            cam_tf,
                            &skeleton.0,
                            &editor.0,
                            &meshes.0,
                        ) {
                            Ok(rec) => {
                                if !editor.0.select(&rec.bone) {
                                    eprintln!(
                                        "view-pick: pick hit {} but PoseEditor::select failed",
                                        rec.bone
                                    );
                                    exit.write(AppExit::from_code(2));
                                    return;
                                }
                                cue.visible = true;
                                eprintln!(
                                    "view-pick: injected click at screen ({:.1},{:.1}) unproject={} → {} ({}) via {} joint {} t={:.3}",
                                    rec.screen[0],
                                    rec.screen[1],
                                    rec.used_viewport_unproject,
                                    rec.bone,
                                    rec.bone_source,
                                    rec.method,
                                    rec.hit_joint,
                                    rec.t
                                );
                                script.picks.push(rec);
                                script.pick_retries = 0;
                                script.index += 1;
                            }
                            Err(e) => {
                                script.pick_retries += 1;
                                if script.pick_retries > 45 {
                                    eprintln!("view-pick: injected pick failed after retries: {e}");
                                    exit.write(AppExit::from_code(2));
                                    return;
                                }
                                // Camera may not have settled; retry next frame.
                                return;
                            }
                        }
                    }
                    CaptureOp::Rotate { axis, angle_rad } => {
                        if let Err(e) = editor.0.rotate_selected(&skeleton.0, axis, angle_rad) {
                            eprintln!("view-pick rotate: {e:#}");
                        } else {
                            let b = editor.0.current();
                            eprintln!(
                                "view-pick: rotated picked {} by {:.1}°",
                                b.name,
                                angle_rad.to_degrees()
                            );
                        }
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() { 20 } else { 10 };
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
                pose_label: name.trim_end_matches(".png").to_string(),
                bone: b.name.clone(),
                cue_visible: cue.visible,
                eye: [eye.x, eye.y, eye.z],
            });
            eprintln!(
                "view-pick shot {name} bone={} cue={}",
                b.name, cue.visible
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

fn finalize(out: &Path, asset: &str, script: &CaptureScript) {
    let method_head = script
        .picks
        .iter()
        .find(|p| p.expected == "head")
        .map(|p| p.method.as_str())
        .unwrap_or("?");
    let method_arm = script
        .picks
        .iter()
        .find(|p| p.expected == "upperarm_r")
        .map(|p| p.method.as_str())
        .unwrap_or("?");
    let report = PickReport {
        command: "view-pick".into(),
        asset: asset.into(),
        method: "Bevy-free pick_bone: a world ray against skinned-mesh triangles (volume capsules if the mesh misses), mapped to adjustable_bones(). The live window unprojects Ctrl+LMB with Camera::viewport_to_world and calls that same function. After a hit, PoseEditor::select + rotate_bone_world reuse the accepted adjust path. Official stills inject a click at the projected mid-bone, then unproject and pick_bone — not PoseEditor::select alone, and not a human click (Xvfb).".into(),
        input: "Live without --capture: Ctrl+LMB picks (unmodified LMB still orbits, RMB pans). [ ] cycles as a keyboard fallback, -/= rotates 10°, X/Y/Z sets the axis, R resets. Official capture injects PickAim through the same unproject + pick_bone path.".into(),
        bones_picked: script
            .picks
            .iter()
            .map(|p| format!("{} ({}) via {} joint {}", p.bone, p.bone_source, p.method, p.hit_joint))
            .collect(),
        picks: script.picks.clone(),
        shots: script.shots.clone(),
        notes: vec![
            format!("00 rest, no cue. 01 pick head ({method_head}). 02 pick upperarm_r ({method_arm}). 03 rotate the picked upperarm_r −80° world Z so the arm drops."),
            "04/05/06 are side-by-side comparisons. Yellow unlit sphere is the selection cue at the mid-bone, nudged toward the camera.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("pick-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );

    caption(&out.join("00-rest-front.png"), "rest  (no pick yet)");
    caption(
        &out.join("01-picked-head.png"),
        &format!("pick ray → head (J_Bip_C_Head)  {method_head} hit, yellow cue"),
    );
    caption(
        &out.join("02-picked-upperarm-r.png"),
        &format!("pick ray → upperarm_r (J_Bip_R_UpperArm)  {method_arm} hit, yellow cue"),
    );
    caption(
        &out.join("03-adjusted-upperarm-r.png"),
        "picked upperarm_r  −80° world Z  (mesh follows)",
    );

    let _ = composite_side_by_side(
        &out.join("00-rest-front.png"),
        &out.join("01-picked-head.png"),
        &out.join("04-compare-rest-vs-picked-head.png"),
        "rest (no pick)",
        "picked head",
    );
    let _ = composite_side_by_side(
        &out.join("01-picked-head.png"),
        &out.join("02-picked-upperarm-r.png"),
        &out.join("05-compare-head-vs-upperarm-r.png"),
        "picked head",
        "picked upperarm_r",
    );
    let _ = composite_side_by_side(
        &out.join("02-picked-upperarm-r.png"),
        &out.join("03-adjusted-upperarm-r.png"),
        &out.join("06-compare-picked-vs-adjusted.png"),
        "picked upperarm_r",
        "rotated, mesh follows",
    );
    eprintln!("view-pick stills written under {}", out.display());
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
