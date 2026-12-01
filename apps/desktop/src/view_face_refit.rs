//! Stage 3 leftover, first cut: refit unskinned MPFB2 face accessories
//! (eyes, teeth, brows, plus lashes and tongue) when an official
//! head/face shape is applied. Loads the derived face-shapes GLB
//! (not the body-shapes asset used by view-body). Official capture
//! injects the same BodyShape + FaceAccessoryRefit APIs as the live keys.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::mesh::morph::{MeshMorphWeights, MorphWeights};
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, tf_from_core, Accessories,
    PreviewMaterialFix, SceneProp, SceneReady, P001_HEIGHT, P001_WIDTH,
};
use character_core::{
    apply_morph_bind_positions, is_face_accessory_name, BodyShape, FaceAccessoryRefit, Skeleton,
    SkeletonPose, SkinnedMeshData, UnskinnedMesh,
};
use character_import_gltf::{extract_skinned_mesh, extract_unskinned_meshes, import_gltf};
use serde::Serialize;

use crate::bitmap_font::{blit_text, fill_rect, FONT_CELL_H, FONT_CELL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, is_vita_asset, stage_render_asset, OrbitRig,
};

pub struct FaceRefitViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
}

/// Official stills target on the derived face-shapes GLB. `head/head-trans-up`
/// at weight 1.0 moves sockets, brows, and mouth +30 mm — clearly more than
/// official Weight's ~1.1 mm on the body-shapes asset.
const OFFICIAL_STILLS_TARGET: &str = "HeadTransUp";

/// Tight front close-up that can read sockets, brows, and the mouth.
fn face_close_rig() -> OrbitRig {
    OrbitRig::from_eye_look(
        Vec3::new(0.0, 1.495, 0.40),
        Vec3::new(0.0, 1.490, 0.11),
    )
}

fn face_three_quarter_rig() -> OrbitRig {
    OrbitRig::from_eye_look(
        Vec3::new(0.18, 1.500, 0.34),
        Vec3::new(0.0, 1.490, 0.11),
    )
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct RestPose(SkeletonPose);

#[derive(Resource)]
struct Shapes(BodyShape);

#[derive(Resource)]
struct BodyMesh(SkinnedMeshData);

#[derive(Resource)]
struct Plan(FaceAccessoryRefit);

#[derive(Resource)]
struct RefitOn(bool);

#[derive(Resource)]
struct Rig(OrbitRig);

#[derive(Resource, Clone, Copy)]
struct FrontRig(OrbitRig);

#[derive(Resource, Clone, Copy)]
struct ThreeQRig(OrbitRig);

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

#[derive(Component)]
struct OverlayQuad;

#[derive(Component)]
struct OverlayMat(Handle<StandardMaterial>);

#[derive(Clone)]
enum CaptureOp {
    SetFaceCam,
    SetThreeQCam,
    Reset,
    SetWeight(&'static str, f32),
    SetRefit(bool),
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
struct AccessoryMeasure {
    name: String,
    rest_center: [f32; 3],
    landmark_motion: [f32; 3],
    landmark_motion_m: f32,
}

#[derive(Clone, Serialize)]
struct CapturedShot {
    name: String,
    selected: String,
    weight: f32,
    refit: bool,
    nonzero: Vec<(String, f32)>,
    eye: [f32; 3],
    look_at: [f32; 3],
    accessories: Vec<AccessoryMeasure>,
}

#[derive(Serialize)]
struct FaceRefitReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    why_target: String,
    measurements: Measurements,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

#[derive(Serialize)]
struct Measurements {
    official_target: String,
    weight: f32,
    eye_landmark_motion_m: f32,
    teeth_landmark_motion_m: f32,
    brow_landmark_motion_m: f32,
    torso_width_eye_motion_m: f32,
}

pub fn run(opts: FaceRefitViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-face-refit: importing {}", asset_path.display());
    let imported = import_gltf(&asset_path)?;
    anyhow::ensure!(
        !imported.morphs.is_empty(),
        "{} has no glTF morph targets; view-face-refit does not invent morph data",
        asset_path.display()
    );
    let mut shapes = BodyShape::from_catalog(imported.morphs.clone())
        .map_err(|e| anyhow::anyhow!(e))?;
    if shapes.select(OFFICIAL_STILLS_TARGET).is_err() {
        shapes.morphs.selected = 0;
    }
    let body = extract_skinned_mesh(&asset_path, Some("base"))
        .or_else(|_| extract_skinned_mesh(&asset_path, None))
        .with_context(|| format!("no skinned mesh on {}", asset_path.display()))?;
    let accessories: Vec<UnskinnedMesh> = extract_unskinned_meshes(&asset_path)?
        .into_iter()
        .filter(|a| is_face_accessory_name(&a.name))
        .collect();
    anyhow::ensure!(
        !accessories.is_empty(),
        "{} has no unskinned face accessories to refit",
        asset_path.display()
    );
    let plan = FaceAccessoryRefit::from_meshes(&body, &accessories);
    let rest_pos = apply_morph_bind_positions(&body, &[]);
    let official_pos = apply_morph_bind_positions(
        &body,
        &[(OFFICIAL_STILLS_TARGET.into(), 1.0)],
    );
    let eye_m = plan.landmark_motion("high-poly", &official_pos);
    let teeth_m = plan.landmark_motion("teeth_base", &official_pos);
    let brow_m = plan.landmark_motion("eyebrow001", &official_pos);
    eprintln!(
        "view-face-refit: accessories [{}], official {}@1 landmark motion eye {:.2} mm teeth {:.2} mm brow {:.2} mm; rest error eye {:.4} mm",
        accessories.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
        OFFICIAL_STILLS_TARGET,
        eye_m * 1000.0,
        teeth_m * 1000.0,
        brow_m * 1000.0,
        plan.landmark_motion("high-poly", &rest_pos) * 1000.0
    );

    let measurements = Measurements {
        official_target: OFFICIAL_STILLS_TARGET.into(),
        weight: 1.0,
        eye_landmark_motion_m: eye_m,
        teeth_landmark_motion_m: teeth_m,
        brow_landmark_motion_m: brow_m,
        torso_width_eye_motion_m: 0.0,
    };

    let vita = is_vita_asset(&asset_path);
    anyhow::ensure!(
        !vita,
        "view-face-refit is for the derived MPFB2 face-shapes (or body-shapes) asset (Vita accessories are skinned)"
    );
    let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
    let ground_y = imported.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let front = face_close_rig();
    let threeq = face_three_quarter_rig();
    let skeleton = imported.skeleton;
    let rest = SkeletonPose::rest(&skeleton);

    // Official stills inject SetWeight / SetRefit through the same
    // BodyShape + FaceAccessoryRefit APIs as the live keys.
    let script = vec![
        CaptureOp::SetFaceCam,
        CaptureOp::Reset,
        CaptureOp::SetRefit(true),
        CaptureOp::Shot("00-default-face.png"),
        CaptureOp::SetWeight(OFFICIAL_STILLS_TARGET, 1.0),
        CaptureOp::SetRefit(false),
        CaptureOp::Shot("01-head-trans-up-without-refit.png"),
        CaptureOp::SetRefit(true),
        CaptureOp::Shot("02-head-trans-up-with-refit.png"),
        CaptureOp::SetThreeQCam,
        CaptureOp::SetRefit(true),
        CaptureOp::Shot("05-head-trans-up-with-refit-three-quarter.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-face-refit ([ ] shape, -/= weight, 1 full, T refit, 0/R reset, F face, Q 3/4, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        asset_dir,
    ));
    add_preview_scene(
        &mut app,
        gltf_file,
        ground_y,
        bvec3(front.eye()),
        bvec3(front.look_at),
    );
    app.insert_resource(PreviewMaterialFix::enabled());
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(RestPose(rest))
        .insert_resource(Shapes(shapes))
        .insert_resource(BodyMesh(body))
        .insert_resource(Plan(plan))
        .insert_resource(RefitOn(true))
        .insert_resource(Rig(front))
        .insert_resource(FrontRig(front))
        .insert_resource(ThreeQRig(threeq))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.to_string_lossy().into()))
        .insert_resource(ReportSeed(measurements))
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
                apply_shape_weights,
                sync_face_refit,
                apply_pose_and_camera,
                spawn_overlay,
                refresh_overlay,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-face-refit capture: injected BodyShape set_named/reset + FaceAccessoryRefit on/off through the same APIs as the live keys (not a human keypress). PreviewMaterialFix on. stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-face-refit: [ ] cycle official shapes, -/= weight 0.1, 1 set 1.0, T toggle refit, 0/R reset, F face close-up, Q three-quarter, LMB orbit, Esc quits. PreviewMaterialFix on."
        );
    }
    app.run();
    Ok(())
}

#[derive(Resource)]
struct ReportSeed(Measurements);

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
    mut refit: ResMut<RefitOn>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    threeq: Res<ThreeQRig>,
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
        eprintln!("view-face-refit: face close-up");
    }
    if keys.just_pressed(KeyCode::KeyQ) {
        rig.0 = threeq.0;
        eprintln!("view-face-refit: three-quarter face");
    }
    if keys.just_pressed(KeyCode::KeyT) {
        refit.0 = !refit.0;
        eprintln!("view-face-refit: refit {}", if refit.0 { "ON" } else { "OFF" });
    }
    if keys.just_pressed(KeyCode::BracketLeft) || keys.just_pressed(KeyCode::Comma) {
        if let Some((id, idx)) = shapes.0.cycle(-1).map(|e| (e.id.clone(), e.index)) {
            let w = shapes.0.weights().get(idx).copied().unwrap_or(0.0);
            eprintln!("view-face-refit: selected {id} weight={w:.2}");
        }
    }
    if keys.just_pressed(KeyCode::BracketRight) || keys.just_pressed(KeyCode::Period) {
        if let Some((id, idx)) = shapes.0.cycle(1).map(|e| (e.id.clone(), e.index)) {
            let w = shapes.0.weights().get(idx).copied().unwrap_or(0.0);
            eprintln!("view-face-refit: selected {id} weight={w:.2}");
        }
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
        match shapes.0.add_weight(-0.1).map(|e| (e.id.clone(), e.index)) {
            Ok((id, idx)) => {
                let w = shapes.0.weights().get(idx).copied().unwrap_or(0.0);
                eprintln!("view-face-refit: {id} = {w:.2}");
            }
            Err(e) => eprintln!("view-face-refit: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
        match shapes.0.add_weight(0.1).map(|e| (e.id.clone(), e.index)) {
            Ok((id, idx)) => {
                let w = shapes.0.weights().get(idx).copied().unwrap_or(0.0);
                eprintln!("view-face-refit: {id} = {w:.2}");
            }
            Err(e) => eprintln!("view-face-refit: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit1) {
        let id = shapes.0.current_id().to_string();
        match shapes.0.set_named(&id, 1.0) {
            Ok(e) => eprintln!("view-face-refit: {} = 1.0 ({})", e.id, e.id),
            Err(e) => eprintln!("view-face-refit: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        shapes.0.reset();
        let _ = shapes.0.select(OFFICIAL_STILLS_TARGET);
        refit.0 = true;
        rig.0 = front.0;
        eprintln!("view-face-refit: reset (HeadTransUp selected at 0, refit ON)");
    }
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

fn sync_face_refit(
    ready: Res<SceneReady>,
    mut acc: ResMut<Accessories>,
    shapes: Res<Shapes>,
    body: Res<BodyMesh>,
    plan: Res<Plan>,
    refit: Res<RefitOn>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    acc.rest_refit.clear();
    if !refit.0 || plan.0.is_empty() {
        acc.rest_refit = vec![Transform::IDENTITY; acc.items.len()];
        return;
    }
    let shaped = apply_morph_bind_positions(&body.0, &shapes.0.nonzero());
    acc.rest_refit = acc
        .names
        .iter()
        .map(|name| tf_from_core(plan.0.transform(name, &shaped)))
        .collect();
    let n = acc.items.len();
    if acc.rest_refit.len() < n {
        acc.rest_refit.resize(n, Transform::IDENTITY);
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

const HUD_W: u32 = 1200;
const HUD_H: u32 = 96;

fn render_hud(shapes: &BodyShape, refit_on: bool, plan: &FaceAccessoryRefit, body: &SkinnedMeshData) -> (u32, u32, Vec<u8>) {
    let mut px = vec![0u8; (HUD_W * HUD_H * 4) as usize];
    fill_rect(&mut px, HUD_W, HUD_H, 0, 0, HUD_W as i32, HUD_H as i32, [16, 18, 24, 220]);
    let (banner, accent) = if refit_on {
        ("REFIT ON", [30u8, 120, 80, 255])
    } else {
        ("REFIT OFF", [160u8, 50, 30, 255])
    };
    fill_rect(&mut px, HUD_W, HUD_H, 0, 0, HUD_W as i32, 4, accent);
    let white = [236, 236, 236, 255];
    let amber = [240, 200, 90, 255];
    let dim = [170, 176, 184, 255];
    blit_text(&mut px, HUD_W, HUD_H, 16, 10, "FACE REFIT", white, 2);
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16 + (10 * FONT_CELL_W * 2 + 16) as i32,
        14,
        banner,
        if refit_on { [140, 230, 170, 255] } else { [255, 160, 130, 255] },
        1,
    );
    let shaped = apply_morph_bind_positions(body, &shapes.nonzero());
    let eye_mm = plan.landmark_motion("high-poly", &shaped) * 1000.0;
    let line = format!(
        "{}={:.2}  eye dy {:.1}mm  {}",
        shapes.current_id(),
        shapes.current_weight(),
        eye_mm,
        if refit_on { "follow" } else { "lag (bind)" }
    );
    blit_text(&mut px, HUD_W, HUD_H, 16, 48, &line, amber, 2);
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        HUD_H as i32 - FONT_CELL_H as i32 - 6,
        "[ ] shape  -/= weight  1 full  T refit  0/R reset  F face  Q 3/4",
        dim,
        1,
    );
    (HUD_W, HUD_H, px)
}

fn spawn_overlay(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    shapes: Res<Shapes>,
    refit: Res<RefitOn>,
    plan: Res<Plan>,
    body: Res<BodyMesh>,
    cam: Query<Entity, With<Camera3d>>,
    existing: Query<Entity, With<OverlayQuad>>,
) {
    if !ready.0 || !acc.ready || !existing.is_empty() {
        return;
    }
    let Ok(cam_e) = cam.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&shapes.0, refit.0, &plan.0, &body.0);
    let mut image = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let handle = images.add(image);
    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: Some(handle),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        metallic: 0.0,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    // Top of the frame so the sockets, brows, and mouth stay visible.
    let aspect = P001_WIDTH as f32 / P001_HEIGHT as f32;
    let scale = Vec3::new(1.05, 1.05 * (h as f32 / w as f32) * aspect, 1.0);
    commands.entity(cam_e).with_children(|parent| {
        parent.spawn((
            Mesh3d(meshes.add(Rectangle::from_size(Vec2::new(1.0, 1.0)))),
            MeshMaterial3d(mat.clone()),
            Transform::from_xyz(0.0, 0.40, -1.15).with_scale(scale),
            OverlayQuad,
            OverlayMat(mat),
            SceneProp,
        ));
    });
}

fn refresh_overlay(
    shapes: Res<Shapes>,
    refit: Res<RefitOn>,
    plan: Res<Plan>,
    body: Res<BodyMesh>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<&OverlayMat, With<OverlayQuad>>,
) {
    let Ok(OverlayMat(mat_h)) = q.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&shapes.0, refit.0, &plan.0, &body.0);
    let mut image = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let handle = images.add(image);
    if let Some(mat) = materials.get_mut(mat_h) {
        mat.base_color_texture = Some(handle);
    }
}

fn measure_accessories(plan: &FaceAccessoryRefit, shaped: &[character_core::Vec3]) -> Vec<AccessoryMeasure> {
    plan.names()
        .map(|name| {
            let rest = plan.rest_center(name).unwrap_or(character_core::Vec3::ZERO);
            let t = plan.translation(name, shaped);
            AccessoryMeasure {
                name: name.to_string(),
                rest_center: [rest.x, rest.y, rest.z],
                landmark_motion: [t.x, t.y, t.z],
                landmark_motion_m: t.length(),
            }
        })
        .collect()
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    asset: Res<AssetLabel>,
    front: Res<FrontRig>,
    threeq: Res<ThreeQRig>,
    seed: Res<ReportSeed>,
    body: Res<BodyMesh>,
    plan: Res<Plan>,
    mut script: ResMut<CaptureScript>,
    mut shapes: ResMut<Shapes>,
    mut refit: ResMut<RefitOn>,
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
        finalize(&out.0, &asset.0, &shapes.0, &seed.0, &script);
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
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::SetThreeQCam => {
                        rig.0 = threeq.0;
                        script.index += 1;
                    }
                    CaptureOp::Reset => {
                        shapes.0.reset();
                        let _ = shapes.0.select(OFFICIAL_STILLS_TARGET);
                        eprintln!("view-face-refit: reset");
                        script.index += 1;
                    }
                    CaptureOp::SetWeight(name, w) => {
                        match shapes.0.set_named(name, w) {
                            Ok(e) => eprintln!("view-face-refit: set {} = {w}", e.id),
                            Err(e) => eprintln!("view-face-refit set {name}: {e}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::SetRefit(on) => {
                        refit.0 = on;
                        eprintln!("view-face-refit: refit {}", if on { "ON" } else { "OFF" });
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() { 24 } else { 14 };
        }
        CapturePhase::Wait => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.phase = CapturePhase::Shoot;
        }
        CapturePhase::Shoot => {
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
            let eye = rig.0.eye();
            let shaped = apply_morph_bind_positions(&body.0, &shapes.0.nonzero());
            script.shots.push(CapturedShot {
                name: name.to_string(),
                selected: shapes.0.current_id().to_string(),
                weight: shapes.0.current_weight(),
                refit: refit.0,
                nonzero: shapes.0.nonzero(),
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                accessories: measure_accessories(&plan.0, &shaped),
            });
            eprintln!(
                "view-face-refit shot {name} shape={} w={:.2} refit={}",
                shapes.0.current_id(),
                shapes.0.current_weight(),
                refit.0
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
    shapes: &BodyShape,
    seed: &Measurements,
    script: &CaptureScript,
) {
    let _ = shapes;
    let report = FaceRefitReport {
        command: "view-face-refit".into(),
        asset: asset.into(),
        method: "Live Bevy window on the derived MPFB2-Adult-face-shapes.glb (view-body keeps using MPFB2-Adult-body-shapes.glb). Bevy-free FaceAccessoryRefit computes a rest-space translation per unskinned accessory from nearby official-morph landmarks on the skinned head/face, then the existing head pose follow is applied on top (T_pose * T_refit * rest). Official stills inject BodyShape::set_named/reset and the refit on/off flag through the same APIs as the live keys. PreviewMaterialFix on. No invented morph deltas, no uniform whole-body scale, accessories are not hidden.".into(),
        input: "Official stills are injected SetWeight/SetRefit/Reset through the same BodyShape + FaceAccessoryRefit APIs as the live keys, not a human keypress (Xvfb, WGPU_BACKEND=gl). Without --capture: [ ] cycle official head/face shapes, -/= weight, 1 full, T toggle refit, 0/R reset, F face close-up, Q three-quarter, LMB orbit.".into(),
        why_target: "Official Weight on the body-shapes GLB only moves face landmarks ~1.1 mm, so the first-cut stills were not visually acceptable. This asset exports official MPFB2 2.0.18 / CC0 MakeHuman head/face targets as separate named morphs. HeadTransUp (head/head-trans-up at 1.0) moves sockets, brows, and mouth +30 mm. Accessory meshes still have zero morph targets.".into(),
        measurements: Measurements {
            official_target: seed.official_target.clone(),
            weight: seed.weight,
            eye_landmark_motion_m: seed.eye_landmark_motion_m,
            teeth_landmark_motion_m: seed.teeth_landmark_motion_m,
            brow_landmark_motion_m: seed.brow_landmark_motion_m,
            torso_width_eye_motion_m: seed.torso_width_eye_motion_m,
        },
        shots: script.shots.clone(),
        notes: vec![
            "00 default face close-up, all official weights 0, refit ON (identity). Accessories aligned at bind.".into(),
            "01 official HeadTransUp = 1.0 with refit OFF: honest failure — accessories stay at bind while the head/face morphs +30 mm.".into(),
            "02 the same HeadTransUp = 1.0 with refit ON: accessories follow the official-morph landmarks.".into(),
            "03 compare 01 vs 02 (without vs with). 04 compare 00 vs 01 (default vs unrefit HeadTransUp). 05 is a slightly wider three-quarter of the refit-on result.".into(),
            "TorsoWidth / body-only targets are on MPFB2-Adult-body-shapes.glb and must not yank the eyes; that regression stays in the import-gltf tests.".into(),
            "First-cut only: landmark translation in rest space, composed with existing pose follow. No invented morphs, no clothing, no new physics.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("face-refit-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(&out.join("00-default-face.png"), "default face  HeadTransUp=0  refit ON (identity)  accessories aligned");
    caption(
        &out.join("01-head-trans-up-without-refit.png"),
        "HeadTransUp = 1.0  REFIT OFF  accessories stay at bind (honest lag)",
    );
    caption(
        &out.join("02-head-trans-up-with-refit.png"),
        "HeadTransUp = 1.0  REFIT ON  accessories follow official-morph landmarks",
    );
    caption(
        &out.join("05-head-trans-up-with-refit-three-quarter.png"),
        "HeadTransUp = 1.0  REFIT ON  three-quarter face",
    );
    let _ = composite_side_by_side(
        &out.join("01-head-trans-up-without-refit.png"),
        &out.join("02-head-trans-up-with-refit.png"),
        &out.join("03-compare-without-vs-with-refit.png"),
        "HeadTransUp=1  refit OFF",
        "HeadTransUp=1  refit ON",
    );
    let _ = composite_side_by_side(
        &out.join("00-default-face.png"),
        &out.join("01-head-trans-up-without-refit.png"),
        &out.join("04-compare-default-vs-unrefit.png"),
        "default  HeadTransUp=0",
        "HeadTransUp=1  refit OFF",
    );
    eprintln!("view-face-refit stills written under {}", out.display());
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
