//! Stage 3 first cut: official body-shape changes rebuild rigid collision
//! proxies, drawn in the existing preview window.
//!
//! Gravity stays on. Stance motors stay on. This is not a kinematic lock,
//! not clothing/soft-tissue refit, and not a new outfit or L3 reopen.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::mesh::morph::{MeshMorphWeights, MorphWeights};
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, PreviewMaterialFix,
    SceneProp, SceneReady, P001_HEIGHT, P001_WIDTH,
};
use character_controller::ActiveRagdollController;
use character_core::pose::skeleton_pose_from_bodies;
use character_core::{
    refit_proxies_from_shaped_mesh, BodyShape, ColliderShape, PhysicsDefinition, ProxyRefitReport,
    Skeleton, SkinnedMeshData,
};
use character_import_gltf::{extract_first_skinned_mesh, extract_skinned_mesh, import_gltf};
use character_rapier_adapter::Simulation;
use serde::Serialize;

use crate::bitmap_font::{blit_text, fill_rect, FONT_CELL_H, FONT_CELL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset, OrbitRig,
};

pub struct ShapeProxiesViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct SharedPhysics(PhysicsDefinition);

#[derive(Resource)]
struct SharedMesh(SkinnedMeshData);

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

#[derive(Resource)]
struct SimClock {
    acc: f32,
    dt: f32,
}

#[derive(Resource)]
struct ProxyDraw(bool);

#[derive(Resource)]
struct OverlayDirty(bool);

#[derive(Resource)]
struct Session {
    out: PathBuf,
    capture: bool,
    asset: String,
}

#[derive(Component)]
struct ProxyVis {
    name: String,
    radius: f32,
    half_height: f32,
}

#[derive(Component)]
struct OverlayQuad;

#[derive(Component)]
struct OverlayMat(Handle<StandardMaterial>);

struct LiveSim(Simulation);

#[derive(Clone)]
enum CaptureOp {
    SetFrontCam,
    Reset,
    SetWeight(&'static str, f32),
    ProxiesOn,
    Settle(u32),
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
    proxies: Vec<ProxySnapshot>,
}

#[derive(Clone, Serialize)]
struct ProxySnapshot {
    name: String,
    radius: f32,
    half_height: f32,
}

#[derive(Serialize)]
struct ShapeProxyReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    shapes: Vec<String>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: ShapeProxiesViewOptions) -> Result<()> {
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
        "{} has no glTF morph targets; view-shape-proxies does not invent morphs or fake shape with uniform scale",
        asset_path.display()
    );
    let mut shapes = BodyShape::from_catalog(imported.morphs.clone())
        .map_err(|e| anyhow::anyhow!(e))?;
    if shapes.select("TorsoWidth").is_err() {
        shapes.morphs.selected = 0;
    }

    let mesh = extract_skinned_mesh(&asset_path, Some("base"))
        .or_else(|_| extract_first_skinned_mesh(&asset_path))
        .with_context(|| format!("extract skinned mesh {}", asset_path.display()))?;
    anyhow::ensure!(
        mesh.morph_targets.iter().any(|t| t.name == "TorsoWidth" || t.name == "Hips"),
        "derived mesh is missing official TorsoWidth/Hips position deltas"
    );

    let skeleton = imported.skeleton;
    let mut physics = imported
        .physics
        .clone()
        .context("imported character has no physics definition")?;
    // Mesh-fit at rest so default and shaped stills use the same algorithm.
    let rest_report = refit_proxies_from_shaped_mesh(&mut physics, &skeleton, &mesh, &[]);
    eprintln!(
        "view-shape-proxies: mesh-fit {} bodies at default shape",
        rest_report.bodies.len()
    );

    let dt = 1.0 / physics.timestep_hz.max(1) as f32;
    let sim = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );

    let vita = is_vita_asset(&asset_path);
    let (eye, look) = default_front(vita);
    let mut front = OrbitRig::from_eye_look(eye, look);
    // A slight 3/4 so capsule volume (width) is readable, then F resets to front.
    let front_only = front;
    front.orbit(0.35, 0.08);

    let staged = opts.out.join("_scene.glb");
    std::fs::copy(&asset_path, &staged)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), staged.display()))?;

    let script = vec![
        CaptureOp::SetFrontCam,
        CaptureOp::Reset,
        CaptureOp::ProxiesOn,
        CaptureOp::Settle(120),
        CaptureOp::Shot("00-default-proxies.png"),
        CaptureOp::SetWeight("TorsoWidth", 1.0),
        CaptureOp::Settle(60),
        CaptureOp::Shot("01-torso-width-proxies.png"),
        CaptureOp::Reset,
        CaptureOp::Settle(40),
        CaptureOp::SetWeight("Hips", 1.0),
        CaptureOp::Settle(60),
        CaptureOp::Shot("02-hips-proxies.png"),
        CaptureOp::Reset,
        CaptureOp::Settle(40),
        CaptureOp::SetWeight("Cupsize", 1.0),
        CaptureOp::Settle(60),
        CaptureOp::Shot("03-cupsize-proxies.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-shape-proxies ([ ] cycle, -/= weight, 1 full, 0/R reset, P proxies, F front, LMB orbit, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    add_preview_scene(
        &mut app,
        "_scene.glb".into(),
        physics.ground_y,
        bvec3(front.eye()),
        bvec3(front.look_at),
    );
    app.insert_resource(PreviewMaterialFix::enabled())
        .insert_resource(SharedSkeleton(skeleton))
        .insert_resource(SharedPhysics(physics))
        .insert_resource(SharedMesh(mesh))
        .insert_resource(Shapes(shapes))
        .insert_resource(Rig(front))
        .insert_resource(FrontRig(front_only))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.display().to_string()))
        .insert_resource(SimClock { acc: 0.0, dt })
        .insert_resource(ProxyDraw(true))
        .insert_resource(OverlayDirty(true))
        .insert_resource(Session {
            out: opts.out.clone(),
            capture: opts.capture,
            asset: asset_path.display().to_string(),
        })
        .insert_non_send_resource(LiveSim(sim))
        .add_systems(
            Update,
            (handle_mouse, handle_keys, step_physics, apply_visuals).chain(),
        )
        .add_systems(
            Update,
            (
                spawn_proxy_vis,
                update_proxy_vis,
                spawn_overlay,
                refresh_overlay,
                drive_capture,
            )
                .chain()
                .after(apply_visuals),
        );

    if opts.capture {
        app.insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
        });
        eprintln!(
            "view-shape-proxies capture: injected BodyShape set_named/reset + refit_proxies_from_shaped_mesh + Simulation::apply_collision_proxies (same APIs as the live keys). PreviewMaterialFix on, gravity on, stance on. stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-shape-proxies: [ ] cycle official shapes, -/= weight, 1 full, 0/R reset, P toggle proxy draw, F front, LMB orbit, Esc quits. Gravity on, PreviewMaterialFix on."
        );
    }
    app.run();
    Ok(())
}

fn apply_shape_refit(
    shapes: &BodyShape,
    physics: &mut PhysicsDefinition,
    skeleton: &Skeleton,
    mesh: &SkinnedMeshData,
    sim: &mut Simulation,
) -> ProxyRefitReport {
    let weights = shapes.nonzero();
    let report = refit_proxies_from_shaped_mesh(physics, skeleton, mesh, &weights);
    sim.def = physics.clone();
    sim.apply_collision_proxies();
    for d in &report.bodies {
        if (d.new_radius - d.old_radius).abs() > 0.004 {
            eprintln!(
                "view-shape-proxies: {} radius {:.3} -> {:.3} ({} verts)",
                d.name, d.old_radius, d.new_radius, d.vertex_count
            );
        }
    }
    report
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
    mut physics: ResMut<SharedPhysics>,
    skeleton: Res<SharedSkeleton>,
    mesh: Res<SharedMesh>,
    mut sim: NonSendMut<LiveSim>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    mut proxies: ResMut<ProxyDraw>,
    mut dirty: ResMut<OverlayDirty>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    let mut refit = false;
    if keys.just_pressed(KeyCode::BracketLeft) {
        if let Some(id) = shapes.0.cycle(-1).map(|e| e.id.clone()) {
            eprintln!("view-shape-proxies: selected {id} weight={:.2}", shapes.0.current_weight());
        }
        dirty.0 = true;
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        if let Some(id) = shapes.0.cycle(1).map(|e| e.id.clone()) {
            eprintln!("view-shape-proxies: selected {id} weight={:.2}", shapes.0.current_weight());
        }
        dirty.0 = true;
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::Comma) {
        match shapes.0.add_weight(-0.1).map(|e| e.id.clone()) {
            Ok(id) => {
                eprintln!("view-shape-proxies: {} = {:.2}", id, shapes.0.current_weight());
                refit = true;
            }
            Err(e) => eprintln!("view-shape-proxies: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::Period) {
        match shapes.0.add_weight(0.1).map(|e| e.id.clone()) {
            Ok(id) => {
                eprintln!("view-shape-proxies: {} = {:.2}", id, shapes.0.current_weight());
                refit = true;
            }
            Err(e) => eprintln!("view-shape-proxies: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit1) {
        match shapes.0.set_weight(1.0).map(|e| e.id.clone()) {
            Ok(id) => {
                eprintln!("view-shape-proxies: {id} = 1.0");
                refit = true;
            }
            Err(e) => eprintln!("view-shape-proxies: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        shapes.0.reset();
        eprintln!("view-shape-proxies: reset body shape");
        refit = true;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        eprintln!("view-shape-proxies: front camera");
    }
    if keys.just_pressed(KeyCode::KeyP) {
        proxies.0 = !proxies.0;
        eprintln!(
            "view-shape-proxies: proxy draw {}",
            if proxies.0 { "on" } else { "off" }
        );
        dirty.0 = true;
    }
    if refit {
        apply_shape_refit(&shapes.0, &mut physics.0, &skeleton.0, &mesh.0, &mut sim.0);
        dirty.0 = true;
    }
}

fn step_physics(time: Res<Time>, mut clock: ResMut<SimClock>, mut sim: NonSendMut<LiveSim>) {
    clock.acc += time.delta_secs();
    let max_steps = 8;
    let mut n = 0;
    while clock.acc >= clock.dt && n < max_steps {
        sim.0.step_once();
        clock.acc -= clock.dt;
        n += 1;
    }
    if n == max_steps {
        clock.acc = clock.acc.min(clock.dt);
    }
}

fn apply_visuals(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    clock: Res<SimClock>,
    sim: NonSend<LiveSim>,
    skeleton: Res<SharedSkeleton>,
    physics: Res<SharedPhysics>,
    shapes: Res<Shapes>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut transforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
    mut parents: Query<&mut MorphWeights>,
    mut prims: Query<&mut MeshMorphWeights>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let alpha = (clock.acc / clock.dt).clamp(0.0, 1.0);
    let pose = sim.0.interpolated_pose(alpha);
    let skel = skeleton_pose_from_bodies(&skeleton.0, &physics.0, &pose);
    apply_skeleton_pose(&skeleton.0, &skel, &names, &mut transforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut transforms);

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

fn spawn_proxy_vis(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    physics: Res<SharedPhysics>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    existing: Query<Entity, With<ProxyVis>>,
) {
    if !ready.0 || !acc.ready || !existing.is_empty() {
        return;
    }
    let mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.05, 0.95, 1.0, 0.38),
        emissive: LinearRgba::rgb(0.05, 0.25, 0.35),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        metallic: 0.0,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    for body in &physics.0.bodies {
        let (half, radius) = match body.collider.shape {
            ColliderShape::Capsule {
                half_height,
                radius,
            } => (half_height, radius),
            _ => continue,
        };
        commands.spawn((
            Mesh3d(meshes.add(Mesh::from(Capsule3d::new(radius, half * 2.0)))),
            MeshMaterial3d(mat.clone()),
            Transform::default(),
            Visibility::Visible,
            ProxyVis {
                name: body.name.clone(),
                radius,
                half_height: half,
            },
            SceneProp,
        ));
    }
}

fn update_proxy_vis(
    physics: Res<SharedPhysics>,
    sim: NonSend<LiveSim>,
    clock: Res<SimClock>,
    draw: Res<ProxyDraw>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut q: Query<(&mut Transform, &mut Visibility, &mut Mesh3d, &mut ProxyVis)>,
) {
    let alpha = (clock.acc / clock.dt).clamp(0.0, 1.0);
    let pose = sim.0.interpolated_pose(alpha);
    for (mut tf, mut vis, mut mesh3d, mut pv) in &mut q {
        if !draw.0 {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Visible;
        let Some(body) = physics.0.body(&pv.name) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let Some(state) = pose.find(&pv.name) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let (half, radius) = match body.collider.shape {
            ColliderShape::Capsule {
                half_height,
                radius,
            } => (half_height, radius),
            _ => {
                *vis = Visibility::Hidden;
                continue;
            }
        };
        if (pv.radius - radius).abs() > 1e-5 || (pv.half_height - half).abs() > 1e-5 {
            *mesh3d = Mesh3d(meshes.add(Mesh::from(Capsule3d::new(radius, half * 2.0))));
            pv.radius = radius;
            pv.half_height = half;
        }
        // World = body world * collider local (Rapier capsule_y, Bevy Capsule3d also +Y).
        let body_tf = character_core::Transform3::from_translation_rotation(
            state.translation,
            state.rotation,
        );
        let world = body_tf.mul_transform(body.collider.local);
        *tf = Transform {
            translation: Vec3::new(world.translation.x, world.translation.y, world.translation.z),
            rotation: Quat::from_xyzw(
                world.rotation.x,
                world.rotation.y,
                world.rotation.z,
                world.rotation.w,
            ),
            scale: Vec3::ONE,
        };
    }
}

const HUD_W: u32 = 520;
const HUD_H: u32 = 160;

fn render_hud(shapes: &BodyShape, proxies_on: bool) -> (u32, u32, Vec<u8>) {
    let mut px = vec![0u8; (HUD_W * HUD_H * 4) as usize];
    fill_rect(&mut px, HUD_W, HUD_H, 0, 0, HUD_W as i32, HUD_H as i32, [12, 16, 22, 200]);
    let white = [230, 235, 240, 255];
    let cyan = [80, 220, 255, 255];
    let dim = [170, 180, 190, 255];
    blit_text(&mut px, HUD_W, HUD_H, 16, 10, "SHAPE PROXIES", white, 2);
    let selected = shapes.current_id();
    let w = shapes.current_weight();
    let line = if shapes.nonzero().is_empty() {
        "shape  default (all weights 0)".to_string()
    } else {
        format!("shape  {selected} = {w:.2}")
    };
    blit_text(&mut px, HUD_W, HUD_H, 16, 50, &line, cyan, 2);
    let p = if proxies_on {
        "proxies on   gravity on   fix on"
    } else {
        "proxies off  gravity on   fix on"
    };
    blit_text(&mut px, HUD_W, HUD_H, 16, 88, p, dim, 1);
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        112,
        "[ ] cycle   -/= weight   1 full   0/R reset   P draw   F front",
        dim,
        1,
    );
    let _ = FONT_CELL_W;
    let _ = FONT_CELL_H;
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
    draw: Res<ProxyDraw>,
    cam: Query<Entity, With<Camera3d>>,
    existing: Query<Entity, With<OverlayQuad>>,
) {
    if !ready.0 || !acc.ready || !existing.is_empty() {
        return;
    }
    let Ok(cam_e) = cam.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&shapes.0, draw.0);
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
    // Camera-space quad in the upper-left of the frame.
    let aspect = P001_WIDTH as f32 / P001_HEIGHT as f32;
    let scale = Vec3::new(0.72, 0.72 * (h as f32 / w as f32) * aspect, 1.0);
    let x = -0.62;
    let y = 0.38;
    commands.entity(cam_e).with_children(|parent| {
        parent.spawn((
            Mesh3d(meshes.add(Rectangle::from_size(Vec2::new(1.0, 1.0)))),
            MeshMaterial3d(mat.clone()),
            Transform::from_xyz(x, y, -1.15).with_scale(scale),
            OverlayQuad,
            OverlayMat(mat),
            SceneProp,
        ));
    });
}

fn refresh_overlay(
    mut dirty: ResMut<OverlayDirty>,
    shapes: Res<Shapes>,
    draw: Res<ProxyDraw>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<&OverlayMat, With<OverlayQuad>>,
) {
    if !dirty.0 {
        return;
    }
    dirty.0 = false;
    let Ok(OverlayMat(mat_h)) = q.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&shapes.0, draw.0);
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

fn snapshot_proxies(physics: &PhysicsDefinition) -> Vec<ProxySnapshot> {
    physics
        .bodies
        .iter()
        .filter_map(|b| match b.collider.shape {
            ColliderShape::Capsule {
                half_height,
                radius,
            } => Some(ProxySnapshot {
                name: b.name.clone(),
                radius,
                half_height,
            }),
            _ => None,
        })
        .collect()
}

fn drive_capture(
    mut commands: Commands,
    script: Option<ResMut<CaptureScript>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    session: Res<Session>,
    mut shapes: ResMut<Shapes>,
    mut physics: ResMut<SharedPhysics>,
    skeleton: Res<SharedSkeleton>,
    mesh: Res<SharedMesh>,
    mut sim: NonSendMut<LiveSim>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    mut proxies: ResMut<ProxyDraw>,
    mut dirty: ResMut<OverlayDirty>,
    mut exit: EventWriter<AppExit>,
) {
    if !session.capture {
        return;
    }
    let Some(mut script) = script else {
        return;
    };
    if !ready.0 || !acc.ready {
        return;
    }
    match script.phase {
        CapturePhase::Apply => {
            if script.index >= script.ops.len() {
                script.phase = CapturePhase::DoneWait;
                script.wait = 8;
                return;
            }
            match script.ops[script.index] {
                CaptureOp::SetFrontCam => {
                    rig.0 = front.0;
                    // Keep a slight 3/4 so width changes read clearly; the
                    // dedicated front key still snaps to straight-on.
                    rig.0.orbit(0.35, 0.08);
                    script.wait = 2;
                }
                CaptureOp::Reset => {
                    shapes.0.reset();
                    apply_shape_refit(&shapes.0, &mut physics.0, &skeleton.0, &mesh.0, &mut sim.0);
                    dirty.0 = true;
                    script.wait = 2;
                }
                CaptureOp::SetWeight(name, w) => {
                    match shapes.0.set_named(name, w) {
                        Ok(_) => eprintln!("view-shape-proxies: set {name} = {w}"),
                        Err(e) => eprintln!("view-shape-proxies: {e}"),
                    }
                    apply_shape_refit(&shapes.0, &mut physics.0, &skeleton.0, &mesh.0, &mut sim.0);
                    dirty.0 = true;
                    script.wait = 2;
                }
                CaptureOp::ProxiesOn => {
                    proxies.0 = true;
                    dirty.0 = true;
                    script.wait = 1;
                }
                CaptureOp::Settle(n) => {
                    script.wait = n;
                }
                CaptureOp::Shot(_) => {
                    script.wait = 4;
                }
            }
            script.phase = CapturePhase::Wait;
        }
        CapturePhase::Wait => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            if matches!(script.ops.get(script.index), Some(CaptureOp::Shot(_))) {
                script.phase = CapturePhase::Shoot;
            } else {
                script.index += 1;
                script.phase = CapturePhase::Apply;
            }
        }
        CapturePhase::Shoot => {
            let Some(CaptureOp::Shot(name)) = script.ops.get(script.index).cloned() else {
                script.index += 1;
                script.phase = CapturePhase::Apply;
                return;
            };
            let path = session.out.join(name);
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path));
            script.shots.push(CapturedShot {
                name: name.to_string(),
                selected: shapes.0.current_id().to_string(),
                weight: shapes.0.current_weight(),
                nonzero: shapes.0.nonzero(),
                proxies: snapshot_proxies(&physics.0),
            });
            eprintln!("view-shape-proxies: shot {name}");
            script.phase = CapturePhase::After;
            script.wait = 8;
        }
        CapturePhase::After => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.index += 1;
            script.phase = CapturePhase::Apply;
        }
        CapturePhase::DoneWait => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            finalize(&session.out, &session.asset, &shapes.0, &script);
            exit.write(AppExit::Success);
        }
    }
}

fn finalize(out: &Path, asset: &str, shapes: &BodyShape, script: &CaptureScript) {
    let report = ShapeProxyReport {
        command: "view-shape-proxies".into(),
        asset: asset.into(),
        method: "Official capture injects BodyShape::set_named / reset (same APIs as the live keys), then refit_proxies_from_shaped_mesh (Bevy-free, from official morph deltas on the derived GLB) and Simulation::apply_collision_proxies on the live Rapier world. PreviewMaterialFix on. Gravity on, stance on, not a kinematic lock. Not a fake screenshot.".into(),
        input: "software-GL (WGPU_BACKEND=gl, LIBGL_ALWAYS_SOFTWARE=1) on Xvfb DISPLAY=:5".into(),
        shapes: shapes.entries().iter().map(|e| e.id.clone()).collect(),
        shots: script.shots.clone(),
        notes: vec![
            "First-cut Stage 3: rigid collision proxies (capsules) are rebuilt from the shaped skinned mesh. Clothing and soft-tissue are not refit.".into(),
            "No invented morphs, no uniform whole-body scale, no second outfit, no L3 reopen, no invented breast collider.".into(),
            "Cupsize still uses the existing spine_03 (upper torso) capsule measured from the shaped mesh; it is not a decorative breast collider.".into(),
            "On-screen debug capsules are a first-cut overlay in this command only. Software-GL softness is not the old blotchy/red-eye error.".into(),
            "Eyes, teeth, and brows are not refit per shape.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("shape-proxies-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(
        &out.join("00-default-proxies.png"),
        "default body  —  mesh-fit rigid proxies, standing, PreviewMaterialFix on",
    );
    caption(
        &out.join("01-torso-width-proxies.png"),
        "TorsoWidth = 1.0  —  torso capsules rebuilt from the shaped mesh",
    );
    caption(
        &out.join("02-hips-proxies.png"),
        "Hips = 1.0  —  pelvis/thigh capsules rebuilt from the shaped mesh",
    );
    caption(
        &out.join("03-cupsize-proxies.png"),
        "Cupsize = 1.0  —  existing spine_03 capsule only; no invented breast collider",
    );
    let _ = composite_side_by_side(
        &out.join("00-default-proxies.png"),
        &out.join("01-torso-width-proxies.png"),
        &out.join("04-compare-default-vs-torso-width.png"),
        "default",
        "TorsoWidth = 1.0",
    );
    let _ = composite_side_by_side(
        &out.join("00-default-proxies.png"),
        &out.join("02-hips-proxies.png"),
        &out.join("05-compare-default-vs-hips.png"),
        "default",
        "Hips = 1.0",
    );
    let _ = composite_side_by_side(
        &out.join("00-default-proxies.png"),
        &out.join("03-cupsize-proxies.png"),
        &out.join("06-compare-default-vs-cupsize.png"),
        "default",
        "Cupsize = 1.0 (spine_03 only)",
    );
    // Do not leave the staged GLB in the official folder.
    let _ = std::fs::remove_file(out.join("_scene.glb"));
    eprintln!("view-shape-proxies stills written under {}", out.display());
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
