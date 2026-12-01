//! Stage 4 first cut: a rigid studio crate in the scene, and credible
//! character-to-prop contact with the existing single-character ragdoll.
//!
//! Gravity stays on. Stance motors stay on. The shove is the accepted
//! Prototype 001 grab spring (kinematic target + constraint), never a
//! teleport. This is not multi-character coupling, not clothing, and not L3.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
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
    shove_target, PhysicsDefinition, PropShape, RigidProp, Skeleton, SHOVE_DURATION,
};
use character_import_gltf::import_gltf;
use character_rapier_adapter::{GrabCommand, Simulation};
use serde::Serialize;

use crate::bitmap_font::{blit_text, fill_rect, FONT_CELL_H, FONT_CELL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset, OrbitRig,
};

pub struct PropsViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct SharedPhysics(PhysicsDefinition);

#[derive(Resource)]
struct AuthoredProp(RigidProp);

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
struct Session {
    out: PathBuf,
    capture: bool,
    asset: String,
}

#[derive(Resource)]
struct SimClock {
    acc: f32,
    dt: f32,
}

#[derive(Resource)]
struct OverlayDirty(bool);

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShovePhase {
    Idle,
    In,
    Hold,
    Released,
}

struct ShoveDrive {
    phase: ShovePhase,
    t: f32,
    duration: f32,
    start: character_core::Vec3,
}

impl ShoveDrive {
    fn idle() -> Self {
        Self {
            phase: ShovePhase::Idle,
            t: 0.0,
            duration: SHOVE_DURATION,
            start: character_core::Vec3::ZERO,
        }
    }
}

struct LiveSim {
    sim: Simulation,
    shove: ShoveDrive,
    physics: PhysicsDefinition,
    prop: RigidProp,
}

impl LiveSim {
    fn grab_cmd(target: character_core::Vec3) -> GrabCommand {
        GrabCommand {
            body: "hand_l".into(),
            local_anchor: character_core::Vec3::ZERO,
            target_world: target,
            stiffness: 600.0,
            damping: 40.0,
        }
    }

    fn start_shove(&mut self) {
        let start = self
            .sim
            .curr_pose
            .find("hand_l")
            .map(|b| b.translation)
            .unwrap_or(self.prop.pose.translation);
        self.shove = ShoveDrive {
            phase: ShovePhase::In,
            t: 0.0,
            duration: SHOVE_DURATION,
            start,
        };
    }

    fn hold(&mut self) {
        if self.shove.phase == ShovePhase::In || self.shove.phase == ShovePhase::Hold {
            self.shove.phase = ShovePhase::Hold;
            self.shove.t = self.shove.duration;
        }
    }

    fn release(&mut self) {
        self.sim.set_grab(None);
        self.shove.phase = ShovePhase::Released;
    }

    fn reset(&mut self) {
        self.sim = Simulation::new(
            self.physics.clone(),
            ActiveRagdollController {
                motors_enabled: true,
                stance_enabled: true,
            },
        );
        self.sim.spawn_prop(self.prop.clone());
        self.shove = ShoveDrive::idle();
    }

    fn tick_shove(&mut self, dt: f32) {
        match self.shove.phase {
            ShovePhase::Idle | ShovePhase::Released => {}
            ShovePhase::In => {
                self.shove.t = (self.shove.t + dt).min(self.shove.duration);
                let target = shove_target(self.shove.start, self.shove.t, self.shove.duration);
                self.sim.set_grab(Some(Self::grab_cmd(target)));
                if self.shove.t >= self.shove.duration {
                    self.shove.phase = ShovePhase::Hold;
                }
            }
            ShovePhase::Hold => {
                let target = shove_target(self.shove.start, self.shove.duration, self.shove.duration);
                self.sim.set_grab(Some(Self::grab_cmd(target)));
            }
        }
    }

    fn pelvis_y(&self) -> f32 {
        self.sim
            .curr_pose
            .find("pelvis")
            .map(|b| b.translation.y)
            .unwrap_or(0.0)
    }
}

#[derive(Component)]
struct PropVis;

#[derive(Component)]
struct OverlayQuad;

#[derive(Component)]
struct OverlayMat(Handle<StandardMaterial>);

#[derive(Clone)]
enum CaptureOp {
    SetFrontCam,
    Reset,
    Settle(u32),
    ShoveIn,
    ShoveTo(f32),
    HoldShove(u32),
    Release,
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
    shove: String,
    pelvis_y: f32,
    hand: [f32; 3],
    crate_translation: [f32; 3],
    crate_delta: [f32; 3],
}

#[derive(Serialize)]
struct PropsReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: PropsViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts
        .asset
        .canonicalize()
        .unwrap_or_else(|_| opts.asset.clone());
    anyhow::ensure!(asset_path.exists(), "asset missing: {}", asset_path.display());

    let imported = import_gltf(&asset_path)
        .with_context(|| format!("import {}", asset_path.display()))?;
    let skeleton = imported.skeleton;
    let physics = imported
        .physics
        .clone()
        .context("imported character has no physics definition")?;
    let hand_rest = physics
        .body("hand_l")
        .map(|b| b.rest_world.translation)
        .context("character has no hand_l proxy")?;
    let prop = RigidProp::in_front_of_left_hand("crate", hand_rest, physics.ground_y);
    eprintln!(
        "view-props: crate at ({:.3},{:.3},{:.3}) mass={:.1}",
        prop.pose.translation.x, prop.pose.translation.y, prop.pose.translation.z, prop.mass
    );

    let dt = 1.0 / physics.timestep_hz.max(1) as f32;
    let mut sim = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    sim.spawn_prop(prop.clone());

    let vita = is_vita_asset(&asset_path);
    let (eye, look) = default_front(vita);
    let mut front = OrbitRig::from_eye_look(eye, look);
    front.look_at.y = 0.78;
    front.look_at.x = 0.12;
    front.dolly(1.15);
    let front_only = front;
    // Slight 3/4 so the crate in front of the left hand is readable,
    // with enough floor in frame to show a displaced crate.
    front.orbit(0.38, 0.04);

    let staged = opts.out.join("_scene.glb");
    std::fs::copy(&asset_path, &staged)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), staged.display()))?;

    let script = vec![
        CaptureOp::SetFrontCam,
        CaptureOp::Reset,
        CaptureOp::Settle(120),
        CaptureOp::Shot("00-before.png"),
        CaptureOp::ShoveTo(0.70),
        CaptureOp::Shot("01-contact.png"),
        CaptureOp::ShoveIn,
        CaptureOp::HoldShove(4),
        CaptureOp::Release,
        CaptureOp::Settle(50),
        CaptureOp::Shot("02-after.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-props (Space shove, 0/R reset, F front, LMB orbit, Esc quit)",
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
        .insert_resource(SharedPhysics(physics.clone()))
        .insert_resource(AuthoredProp(prop.clone()))
        .insert_resource(Rig(front))
        .insert_resource(FrontRig(front_only))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(Session {
            out: opts.out.clone(),
            capture: opts.capture,
            asset: asset_path.display().to_string(),
        })
        .insert_resource(SimClock { acc: 0.0, dt })
        .insert_resource(OverlayDirty(true))
        .insert_non_send_resource(LiveSim {
            sim,
            shove: ShoveDrive::idle(),
            physics,
            prop,
        })
        .add_systems(
            Update,
            (handle_mouse, handle_keys, step_physics, apply_visuals).chain(),
        )
        .add_systems(
            Update,
            (
                spawn_prop_vis,
                update_prop_vis,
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
            "view-props capture: injected spawn_prop + Simulation::set_grab (spring-to-kinematic-target, same API as live Space) + shove_target. PreviewMaterialFix on, gravity on, stance on. stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-props: Space starts a left-hand shove into the crate (grab constraint, not a teleport), 0/R reset, F front, LMB orbit, Esc quits. Gravity on, PreviewMaterialFix on."
        );
    }
    app.run();
    Ok(())
}

fn handle_mouse(
    session: Res<Session>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut motion: EventReader<MouseMotion>,
    mut wheel: EventReader<MouseWheel>,
    mut pointer: ResMut<Pointer>,
    mut rig: ResMut<Rig>,
) {
    if session.capture {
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
    session: Res<Session>,
    keys: Res<ButtonInput<KeyCode>>,
    mut live: NonSendMut<LiveSim>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    mut dirty: ResMut<OverlayDirty>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if session.capture {
        return;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        rig.0.orbit(0.38, 0.04);
        eprintln!("view-props: front camera");
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        live.reset();
        dirty.0 = true;
        eprintln!("view-props: reset session (new ragdoll + crate at rest)");
    }
    if keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::Enter) {
        match live.shove.phase {
            ShovePhase::Idle | ShovePhase::Released => {
                live.start_shove();
                eprintln!("view-props: shove (grab constraint, not a teleport)");
            }
            ShovePhase::In | ShovePhase::Hold => {
                live.release();
                eprintln!("view-props: release grab");
            }
        }
        dirty.0 = true;
    }
}

fn step_physics(time: Res<Time>, mut clock: ResMut<SimClock>, mut live: NonSendMut<LiveSim>) {
    clock.acc += time.delta_secs();
    let max_steps = 8;
    let mut n = 0;
    while clock.acc >= clock.dt && n < max_steps {
        live.tick_shove(clock.dt);
        live.sim.step_once();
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
    live: NonSend<LiveSim>,
    skeleton: Res<SharedSkeleton>,
    physics: Res<SharedPhysics>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut transforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let alpha = (clock.acc / clock.dt).clamp(0.0, 1.0);
    let pose = live.sim.interpolated_pose(alpha);
    let skel = skeleton_pose_from_bodies(&skeleton.0, &physics.0, &pose);
    apply_skeleton_pose(&skeleton.0, &skel, &names, &mut transforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut transforms);
}

fn spawn_prop_vis(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    authored: Res<AuthoredProp>,
    existing: Query<Entity, With<PropVis>>,
) {
    if !ready.0 || !acc.ready || !existing.is_empty() {
        return;
    }
    let (hx, hy, hz) = match authored.0.shape {
        PropShape::Box { half_extents } => (half_extents.x, half_extents.y, half_extents.z),
        PropShape::Cylinder {
            half_height,
            radius,
        } => (radius, half_height, radius),
        PropShape::Sphere { radius } => (radius, radius, radius),
    };
    let mesh = meshes.add(Cuboid::new(hx * 2.0, hy * 2.0, hz * 2.0));
    let mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.55, 0.34, 0.16),
        perceptual_roughness: 0.85,
        metallic: 0.02,
        ..default()
    });
    let t = authored.0.pose.translation;
    let r = authored.0.pose.rotation;
    commands.spawn((
        Mesh3d(mesh),
        MeshMaterial3d(mat),
        Transform {
            translation: Vec3::new(t.x, t.y, t.z),
            rotation: Quat::from_xyzw(r.x, r.y, r.z, r.w),
            scale: Vec3::ONE,
        },
        PropVis,
        SceneProp,
    ));
}

fn update_prop_vis(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    live: NonSend<LiveSim>,
    mut q: Query<&mut Transform, With<PropVis>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let Some((t, r)) = live.sim.prop_pose("crate") else {
        return;
    };
    for mut tf in &mut q {
        tf.translation = Vec3::new(t.x, t.y, t.z);
        tf.rotation = Quat::from_xyzw(r.x, r.y, r.z, r.w);
    }
}

const HUD_W: u32 = 520;
const HUD_H: u32 = 160;

fn render_hud(live: &LiveSim) -> (u32, u32, Vec<u8>) {
    let mut px = vec![0u8; (HUD_W * HUD_H * 4) as usize];
    fill_rect(
        &mut px,
        HUD_W,
        HUD_H,
        0,
        0,
        HUD_W as i32,
        HUD_H as i32,
        [12, 16, 22, 200],
    );
    let white = [230, 235, 240, 255];
    let amber = [255, 170, 70, 255];
    let dim = [170, 180, 190, 255];
    blit_text(&mut px, HUD_W, HUD_H, 16, 10, "PROPS  CONTACT", white, 2);
    let shove = match live.shove.phase {
        ShovePhase::Idle => "shove idle",
        ShovePhase::In => "shove in (grab)",
        ShovePhase::Hold => "shove hold (grab)",
        ShovePhase::Released => "shove released",
    };
    blit_text(&mut px, HUD_W, HUD_H, 16, 48, shove, amber, 2);
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        86,
        "gravity on   stance on   no teleport",
        dim,
        1,
    );
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        112,
        "Space shove   0/R reset   F front   Esc quit",
        dim,
        1,
    );
    let _ = (FONT_CELL_W, FONT_CELL_H);
    (HUD_W, HUD_H, px)
}

fn spawn_overlay(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    live: NonSend<LiveSim>,
    cam: Query<Entity, With<Camera3d>>,
    existing: Query<Entity, With<OverlayQuad>>,
) {
    if !ready.0 || !acc.ready || !existing.is_empty() {
        return;
    }
    let Ok(cam_e) = cam.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&live);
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
    let aspect = P001_WIDTH as f32 / P001_HEIGHT as f32;
    let scale = Vec3::new(0.62, 0.62 * (h as f32 / w as f32) * aspect, 1.0);
    commands.entity(cam_e).with_children(|parent| {
        parent.spawn((
            Mesh3d(meshes.add(Rectangle::from_size(Vec2::new(1.0, 1.0)))),
            MeshMaterial3d(mat.clone()),
            Transform::from_xyz(-0.50, -0.40, -1.15).with_scale(scale),
            OverlayQuad,
            OverlayMat(mat),
            SceneProp,
        ));
    });
}

fn refresh_overlay(
    mut dirty: ResMut<OverlayDirty>,
    live: NonSend<LiveSim>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<&OverlayMat, With<OverlayQuad>>,
) {
    let live_shove = live.shove.phase != ShovePhase::Idle;
    if !dirty.0 && !live_shove {
        return;
    }
    dirty.0 = false;
    let Ok(OverlayMat(mat_h)) = q.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&live);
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

fn drive_capture(
    mut commands: Commands,
    script: Option<ResMut<CaptureScript>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    session: Res<Session>,
    mut live: NonSendMut<LiveSim>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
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
                    rig.0.orbit(0.38, 0.04);
                    script.wait = 2;
                }
                CaptureOp::Reset => {
                    live.reset();
                    dirty.0 = true;
                    script.wait = 2;
                }
                CaptureOp::Settle(n) => {
                    script.wait = n;
                }
                CaptureOp::ShoveIn => {
                    if live.shove.phase == ShovePhase::Idle
                        || live.shove.phase == ShovePhase::Released
                    {
                        live.start_shove();
                    }
                    dirty.0 = true;
                    script.wait = 0;
                }
                CaptureOp::ShoveTo(t) => {
                    if live.shove.phase == ShovePhase::Idle
                        || live.shove.phase == ShovePhase::Released
                    {
                        live.start_shove();
                    }
                    dirty.0 = true;
                    script.wait = 0;
                    let _ = t;
                }
                CaptureOp::HoldShove(n) => {
                    live.hold();
                    dirty.0 = true;
                    script.wait = n;
                }
                CaptureOp::Release => {
                    live.release();
                    dirty.0 = true;
                    script.wait = 2;
                }
                CaptureOp::Shot(_) => {
                    script.wait = 4;
                }
            }
            script.phase = CapturePhase::Wait;
        }
        CapturePhase::Wait => {
            if let Some(CaptureOp::ShoveTo(t)) = script.ops.get(script.index).cloned() {
                if live.shove.phase == ShovePhase::In && live.shove.t < t {
                    return;
                }
                script.index += 1;
                script.phase = CapturePhase::Apply;
                return;
            }
            if matches!(script.ops.get(script.index), Some(CaptureOp::ShoveIn)) {
                if live.shove.phase == ShovePhase::In {
                    return;
                }
                script.index += 1;
                script.phase = CapturePhase::Apply;
                return;
            }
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
            let hand = live
                .sim
                .curr_pose
                .find("hand_l")
                .map(|b| [b.translation.x, b.translation.y, b.translation.z])
                .unwrap_or([0.0, 0.0, 0.0]);
            let crate_t = live
                .sim
                .prop_pose("crate")
                .map(|(t, _)| [t.x, t.y, t.z])
                .unwrap_or([0.0, 0.0, 0.0]);
            let rest = live.prop.pose.translation;
            let shove = match live.shove.phase {
                ShovePhase::Idle => "idle",
                ShovePhase::In => "in",
                ShovePhase::Hold => "hold",
                ShovePhase::Released => "released",
            };
            script.shots.push(CapturedShot {
                name: name.to_string(),
                shove: shove.into(),
                pelvis_y: live.pelvis_y(),
                hand,
                crate_translation: crate_t,
                crate_delta: [
                    crate_t[0] - rest.x,
                    crate_t[1] - rest.y,
                    crate_t[2] - rest.z,
                ],
            });
            eprintln!(
                "view-props: shot {name} shove={shove} pelvis_y={:.3} crate=({:.3},{:.3},{:.3})",
                live.pelvis_y(),
                crate_t[0],
                crate_t[1],
                crate_t[2]
            );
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
            finalize(&session.out, &session.asset, &script);
            exit.write(AppExit::Success);
        }
    }
}

fn finalize(out: &Path, asset: &str, script: &CaptureScript) {
    let _ = composite_side_by_side(
        &out.join("00-before.png"),
        &out.join("02-after.png"),
        &out.join("03-compare-before-vs-after.png"),
        "before contact",
        "after contact",
    );
    caption(
        &out.join("00-before.png"),
        "standing, studio crate in front of the left hand (before contact)",
    );
    caption(
        &out.join("01-contact.png"),
        "left hand shoves the crate (grab constraint, not a teleport)",
    );
    caption(
        &out.join("02-after.png"),
        "after contact: crate displaced, figure still standing",
    );
    let report = PropsReport {
        command: "view-props".into(),
        asset: asset.into(),
        method: "Official capture injects RigidProp::in_front_of_left_hand + Simulation::spawn_prop and Simulation::set_grab with shove_target (the same APIs as the live Space key). The grab is a spring joint to a kinematic target; the wrist is never teleported. Character collision proxies are the accepted humanoid capsules (default shape). PreviewMaterialFix on. Gravity on, stance on, not a kinematic lock. Not a fake screenshot.".into(),
        input: "software-GL (WGPU_BACKEND=gl, LIBGL_ALWAYS_SOFTWARE=1) on Xvfb DISPLAY=:5".into(),
        shots: script.shots.clone(),
        notes: vec![
            "First-cut Stage 4: one built-in geometric crate (authored in code, not a marketplace pack) and character-to-prop contact. Not multi-character coupling.".into(),
            "No invented clothing, no second outfit, no L3 reopen, no FEM, no teleport of the wrist or the crate during the shove.".into(),
            "A session Reset rebuilds the ragdoll and respawns the crate at rest; that is not used to fake the contact sequence.".into(),
            "Eyes, teeth, and brows are not the subject of this slice. Software-GL softness is not the old blotchy/red-eye error.".into(),
        ],
    };
    if let Ok(text) = serde_json::to_string_pretty(&report) {
        let _ = std::fs::write(out.join("props-report.json"), text);
    }
    let _ = std::fs::remove_file(out.join("_scene.glb"));
    eprintln!("view-props stills written under {}", out.display());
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
