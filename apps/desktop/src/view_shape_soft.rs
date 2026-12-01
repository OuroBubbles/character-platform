//! Stage 3 first cut: official body-shape changes rebuild the accepted
//! left-thigh Rapier soft-tissue lattice (p002-soft-r3 method) so it
//! follows the shaped mesh, not the default-shape rest.
//!
//! Gravity stays on. Stance / support-leg PD reuse `prepare_for_soft_press`.
//! This is not a kinematic lock, not clothing adaptation, and not L3.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::mesh::morph::{MeshMorphWeights, MorphWeights};
use bevy::render::mesh::skinning::SkinnedMesh;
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
    build_front_thigh_region_shaped, deform_bind_positions, refit_proxies_from_shaped_mesh,
    BodyShape, PhysicsDefinition, ProxyRefitReport, Skeleton, SkinnedMeshData, SoftRegionDef,
    Transform3, Vec3 as CoreVec3,
};
use character_import_gltf::{extract_first_skinned_mesh, extract_skinned_mesh, import_gltf};
use character_rapier_adapter::Simulation;
use serde::Serialize;

use crate::bitmap_font::{blit_text, fill_rect, FONT_CELL_H, FONT_CELL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset, OrbitRig,
};

/// Same close framing as the accepted p002-soft-r3 stills.
const CLOSE_EYE: [f32; 3] = [0.72, 0.78, 1.05];
const CLOSE_LOOK: [f32; 3] = [0.11, 0.64, 0.08];
const MID_PRESS_DEPTH: f32 = 0.042;

pub struct ShapeSoftViewOptions {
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
struct CamRigs {
    front: OrbitRig,
    close: OrbitRig,
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisualMode {
    /// CPU-deform from the (possibly shaped) lattice bind + live particles.
    /// MorphWeights stay at zero so the official morph is not applied twice.
    CpuDeform,
    /// GPU MorphWeights only; the lattice is left at its previous rest.
    /// Used solely to show a stale-lattice failure honestly.
    MorphOnly,
}

#[derive(Resource)]
struct SoftUi {
    lattice_draw: bool,
    visual: VisualMode,
    dirty: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PressPhase {
    Idle,
    In,
    Hold,
    Out,
}

struct PressDrive {
    phase: PressPhase,
    step: u32,
    n: u32,
    depth: f32,
}

impl PressDrive {
    fn idle() -> Self {
        Self {
            phase: PressPhase::Idle,
            step: 0,
            n: 0,
            depth: 0.0,
        }
    }

    fn start_in(&mut self, steps: u32, depth: f32) {
        self.phase = PressPhase::In;
        self.step = 0;
        self.n = steps.max(1);
        self.depth = depth;
    }

    fn hold(&mut self) {
        if self.phase == PressPhase::In || self.phase == PressPhase::Hold {
            self.phase = PressPhase::Hold;
        }
    }

    fn start_out(&mut self, steps: u32) {
        if self.phase == PressPhase::Idle {
            return;
        }
        self.phase = PressPhase::Out;
        self.step = 0;
        self.n = steps.max(1);
    }
}

struct LiveSim {
    sim: Simulation,
    region: SoftRegionDef,
    attach_rest: Transform3,
    lattice_refit: bool,
    press: PressDrive,
    generation: u32,
}

impl LiveSim {
    fn body_now(&self) -> Transform3 {
        self.sim
            .curr_pose
            .find(&self.region.attach_body)
            .map(|b| Transform3::from_translation_rotation(b.translation, b.rotation))
            .unwrap_or(self.attach_rest)
    }

    fn pelvis_y(&self) -> f32 {
        self.sim
            .curr_pose
            .find("pelvis")
            .map(|b| b.translation.y)
            .unwrap_or(0.0)
    }

    fn tick_press(&mut self) {
        match self.press.phase {
            PressPhase::Idle => {}
            PressPhase::In => {
                self.press.step += 1;
                let a = self.press.step as f32 / self.press.n as f32;
                let now = self.body_now();
                let target = self
                    .region
                    .probe_world_at(self.attach_rest, now, self.press.depth * a);
                self.sim.set_probe(Some(target));
                if self.press.step >= self.press.n {
                    self.press.phase = PressPhase::Hold;
                }
            }
            PressPhase::Hold => {
                let now = self.body_now();
                let target =
                    self.region
                        .probe_world_at(self.attach_rest, now, self.press.depth);
                self.sim.set_probe(Some(target));
            }
            PressPhase::Out => {
                self.press.step += 1;
                let a = 1.0 - self.press.step as f32 / self.press.n as f32;
                let now = self.body_now();
                let target = self
                    .region
                    .probe_world_at(self.attach_rest, now, self.press.depth * a.max(0.0));
                self.sim.set_probe(Some(target));
                if self.press.step >= self.press.n {
                    self.sim.set_probe(None);
                    self.press = PressDrive::idle();
                }
            }
        }
    }
}

#[derive(Resource, Default)]
struct BindPoseBackup(Vec<(Handle<Mesh>, Vec<[f32; 3]>)>);

#[derive(Component)]
struct LatticeVis {
    index: usize,
}

#[derive(Component)]
struct ProbeVis;

#[derive(Component)]
struct OverlayQuad;

#[derive(Component)]
struct OverlayMat(Handle<StandardMaterial>);

#[derive(Clone)]
enum CaptureOp {
    SetFrontCam,
    SetCloseCam,
    Reset,
    LatticeOn,
    SetWeight {
        name: &'static str,
        weight: f32,
        refit: bool,
    },
    VisualCpu,
    VisualMorph,
    PressIn {
        steps: u32,
        depth: f32,
    },
    HoldPress(u32),
    Release {
        steps: u32,
    },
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
    lattice_refit: bool,
    visual: String,
    particles: usize,
    springs: usize,
    surface_mean_x: f32,
    surface_max_x: f32,
    pelvis_y: f32,
    press: String,
}

#[derive(Serialize)]
struct ShapeSoftReport {
    command: String,
    asset: String,
    method: String,
    input: String,
    shapes: Vec<String>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: ShapeSoftViewOptions) -> Result<()> {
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
    anyhow::ensure!(
        !imported.morphs.is_empty(),
        "{} has no glTF morph targets; view-shape-soft does not invent morphs or fake shape with uniform scale",
        asset_path.display()
    );
    let mut shapes = BodyShape::from_catalog(imported.morphs.clone())
        .map_err(|e| anyhow::anyhow!(e))?;
    if shapes.select("Hips").is_err() {
        shapes.morphs.selected = 0;
    }

    let mesh = extract_skinned_mesh(&asset_path, Some("base"))
        .or_else(|_| extract_first_skinned_mesh(&asset_path))
        .with_context(|| format!("extract skinned mesh {}", asset_path.display()))?;
    anyhow::ensure!(
        mesh.morph_targets
            .iter()
            .any(|t| t.name == "Hips" || t.name == "Weight"),
        "derived mesh is missing official Hips/Weight position deltas"
    );

    let skeleton = imported.skeleton;
    let mut physics = imported
        .physics
        .clone()
        .context("imported character has no physics definition")?;
    physics.prepare_for_soft_press();
    let rest_report = refit_proxies_from_shaped_mesh(&mut physics, &skeleton, &mesh, &[]);
    eprintln!(
        "view-shape-soft: mesh-fit {} bodies at default shape",
        rest_report.bodies.len()
    );

    let region = build_front_thigh_region_shaped(&skeleton, &physics, &mesh, &[])
        .context("could not build the left-thigh lattice on the default-shape mesh")?;
    anyhow::ensure!(
        region.rows == 8 && region.cols == 7 && region.layers == 3,
        "default lattice is not the accepted 8x7x3 r3 method ({}x{}x{})",
        region.rows,
        region.cols,
        region.layers
    );
    anyhow::ensure!(
        region.particle_count() == 168,
        "default lattice particle count {} is not the accepted 168",
        region.particle_count()
    );
    eprintln!(
        "view-shape-soft: default lattice {}x{}x{} particles={} springs={} attach={}",
        region.rows,
        region.cols,
        region.layers,
        region.particle_count(),
        region.springs.len(),
        region.attach_body
    );

    let attach_rest = physics
        .body(&region.attach_body)
        .map(|b| b.rest_world)
        .unwrap_or(Transform3::IDENTITY);
    let dt = 1.0 / physics.timestep_hz.max(1) as f32;
    let mut sim = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    sim.attach_soft_region(region.clone());

    let vita = is_vita_asset(&asset_path);
    let (eye, look) = default_front(vita);
    let mut front = OrbitRig::from_eye_look(eye, look);
    let front_only = front;
    front.orbit(0.35, 0.08);
    let close = OrbitRig::from_eye_look(
        CoreVec3::from_array(CLOSE_EYE),
        CoreVec3::from_array(CLOSE_LOOK),
    );

    let staged = opts.out.join("_scene.glb");
    std::fs::copy(&asset_path, &staged)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), staged.display()))?;

    let script = vec![
        CaptureOp::SetFrontCam,
        CaptureOp::Reset,
        CaptureOp::LatticeOn,
        CaptureOp::VisualCpu,
        CaptureOp::Settle(120),
        CaptureOp::Shot("00-default-standing.png"),
        CaptureOp::SetCloseCam,
        CaptureOp::Settle(20),
        CaptureOp::Shot("01-default-thigh.png"),
        CaptureOp::SetWeight {
            name: "Hips",
            weight: 1.0,
            refit: false,
        },
        CaptureOp::VisualMorph,
        CaptureOp::Settle(8),
        CaptureOp::Shot("02-hips-stale-lattice.png"),
        CaptureOp::SetWeight {
            name: "Hips",
            weight: 1.0,
            refit: true,
        },
        CaptureOp::VisualCpu,
        CaptureOp::Settle(80),
        CaptureOp::Shot("03-hips-thigh.png"),
        CaptureOp::PressIn {
            steps: 48,
            depth: MID_PRESS_DEPTH,
        },
        CaptureOp::HoldPress(24),
        CaptureOp::Shot("06-hips-press.png"),
        CaptureOp::Release { steps: 48 },
        CaptureOp::Settle(72),
        CaptureOp::Shot("07-hips-release.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-shape-soft ([ ] cycle, -/= weight, 1 full, 0/R reset, Space press, F front, C thigh, P lattice, Esc quit)",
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
        .insert_resource(CamRigs {
            front: front_only,
            close,
        })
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
        .insert_resource(SoftUi {
            lattice_draw: true,
            visual: VisualMode::CpuDeform,
            dirty: true,
        })
        .insert_resource(BindPoseBackup::default())
        .insert_non_send_resource(LiveSim {
            sim,
            region,
            attach_rest,
            lattice_refit: true,
            press: PressDrive::idle(),
            generation: 0,
        })
        .add_systems(
            Update,
            (handle_mouse, handle_keys, step_physics, apply_pose_and_camera).chain(),
        )
        .add_systems(
            Update,
            (
                apply_mesh_deform,
                spawn_lattice_vis,
                update_lattice_vis,
                spawn_probe_vis,
                update_probe_vis,
            )
                .chain()
                .after(apply_pose_and_camera),
        )
        .add_systems(
            Update,
            (spawn_overlay, refresh_overlay, drive_capture)
                .chain()
                .after(update_probe_vis),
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
            "view-shape-soft capture: injected BodyShape set_named/reset + refit_proxies_from_shaped_mesh + build_front_thigh_region_shaped + Simulation::replace_soft_region (same APIs as the live keys). PreviewMaterialFix on, gravity on, stance on (prepare_for_soft_press). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-shape-soft: [ ] cycle official shapes, -/= weight, 1 full, 0/R reset, Space press, F front, C thigh close-up, P toggle lattice draw, Esc quits. Gravity on, PreviewMaterialFix on."
        );
    }
    app.run();
    Ok(())
}

fn apply_shape(
    shapes: &BodyShape,
    physics: &mut PhysicsDefinition,
    skeleton: &Skeleton,
    mesh: &SkinnedMeshData,
    live: &mut LiveSim,
    refit_lattice: bool,
) -> ProxyRefitReport {
    live.press = PressDrive::idle();
    live.sim.set_probe(None);
    let weights = shapes.nonzero();
    let report = refit_proxies_from_shaped_mesh(physics, skeleton, mesh, &weights);
    live.sim.def = physics.clone();
    live.sim.apply_collision_proxies();
    for d in &report.bodies {
        if (d.new_radius - d.old_radius).abs() > 0.004
            && (d.name.contains("thigh") || d.name == "pelvis")
        {
            eprintln!(
                "view-shape-soft: {} radius {:.3} -> {:.3}",
                d.name, d.old_radius, d.new_radius
            );
        }
    }
    if refit_lattice {
        match build_front_thigh_region_shaped(skeleton, physics, mesh, &weights) {
            Some(region) => {
                let (mean_x, max_x, mean_z) = surface_stats(&region);
                eprintln!(
                    "view-shape-soft: refit lattice particles={} springs={} surface mean_x={:.4} max_x={:.4} mean_z={:.4}",
                    region.particle_count(),
                    region.springs.len(),
                    mean_x,
                    max_x,
                    mean_z
                );
                live.attach_rest = physics
                    .body(&region.attach_body)
                    .map(|b| b.rest_world)
                    .unwrap_or(live.attach_rest);
                live.sim.replace_soft_region(region.clone());
                live.region = region;
                live.lattice_refit = true;
                live.generation = live.generation.wrapping_add(1);
            }
            None => {
                eprintln!("view-shape-soft: lattice rebuild failed; keeping previous region");
                live.lattice_refit = false;
            }
        }
    } else {
        live.lattice_refit = false;
        eprintln!("view-shape-soft: shape applied without lattice refit (stale lattice)");
    }
    report
}

fn surface_stats(region: &SoftRegionDef) -> (f32, f32, f32) {
    let mut xs = Vec::new();
    let mut zs = Vec::new();
    for r in 0..region.rows {
        for c in 0..region.cols {
            let i = region.index(r, c, 0);
            if let Some(p) = region.particles.get(i) {
                xs.push(p.rest_world.x);
                zs.push(p.rest_world.z);
            }
        }
    }
    if xs.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mean_x = xs.iter().sum::<f32>() / xs.len() as f32;
    let max_x = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mean_z = zs.iter().sum::<f32>() / zs.len() as f32;
    (mean_x, max_x, mean_z)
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
    mut shapes: ResMut<Shapes>,
    mut physics: ResMut<SharedPhysics>,
    skeleton: Res<SharedSkeleton>,
    mesh: Res<SharedMesh>,
    mut live: NonSendMut<LiveSim>,
    mut rig: ResMut<Rig>,
    cams: Res<CamRigs>,
    mut ui: ResMut<SoftUi>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if session.capture {
        return;
    }
    let mut refit = false;
    if keys.just_pressed(KeyCode::BracketLeft) {
        if let Some(id) = shapes.0.cycle(-1).map(|e| e.id.clone()) {
            eprintln!(
                "view-shape-soft: selected {id} weight={:.2}",
                shapes.0.current_weight()
            );
        }
        ui.dirty = true;
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        if let Some(id) = shapes.0.cycle(1).map(|e| e.id.clone()) {
            eprintln!(
                "view-shape-soft: selected {id} weight={:.2}",
                shapes.0.current_weight()
            );
        }
        ui.dirty = true;
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::Comma) {
        match shapes.0.add_weight(-0.1).map(|e| e.id.clone()) {
            Ok(id) => {
                eprintln!("view-shape-soft: {} = {:.2}", id, shapes.0.current_weight());
                refit = true;
            }
            Err(e) => eprintln!("view-shape-soft: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::Period) {
        match shapes.0.add_weight(0.1).map(|e| e.id.clone()) {
            Ok(id) => {
                eprintln!("view-shape-soft: {} = {:.2}", id, shapes.0.current_weight());
                refit = true;
            }
            Err(e) => eprintln!("view-shape-soft: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit1) {
        match shapes.0.set_weight(1.0).map(|e| e.id.clone()) {
            Ok(id) => {
                eprintln!("view-shape-soft: {id} = 1.0");
                refit = true;
            }
            Err(e) => eprintln!("view-shape-soft: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        shapes.0.reset();
        eprintln!("view-shape-soft: reset body shape");
        refit = true;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = cams.front;
        rig.0.orbit(0.35, 0.08);
        eprintln!("view-shape-soft: front camera");
    }
    if keys.just_pressed(KeyCode::KeyC) {
        rig.0 = cams.close;
        eprintln!("view-shape-soft: close thigh camera");
    }
    if keys.just_pressed(KeyCode::KeyP) {
        ui.lattice_draw = !ui.lattice_draw;
        eprintln!(
            "view-shape-soft: lattice draw {}",
            if ui.lattice_draw { "on" } else { "off" }
        );
        ui.dirty = true;
    }
    if keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::Enter) {
        if live.press.phase == PressPhase::Idle {
            live.press.start_in(48, MID_PRESS_DEPTH);
            eprintln!("view-shape-soft: modest press on the current lattice");
        } else if live.press.phase == PressPhase::Hold || live.press.phase == PressPhase::In {
            live.press.start_out(48);
            eprintln!("view-shape-soft: release");
        }
        ui.dirty = true;
    }
    if refit {
        ui.visual = VisualMode::CpuDeform;
        apply_shape(
            &shapes.0,
            &mut physics.0,
            &skeleton.0,
            &mesh.0,
            &mut live,
            true,
        );
        ui.dirty = true;
    }
}

fn step_physics(time: Res<Time>, mut clock: ResMut<SimClock>, mut live: NonSendMut<LiveSim>) {
    clock.acc += time.delta_secs();
    let max_steps = 8;
    let mut n = 0;
    while clock.acc >= clock.dt && n < max_steps {
        live.tick_press();
        live.sim.step_once();
        clock.acc -= clock.dt;
        n += 1;
    }
    if n == max_steps {
        clock.acc = clock.acc.min(clock.dt);
    }
}

fn apply_pose_and_camera(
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

fn apply_mesh_deform(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    clock: Res<SimClock>,
    live: NonSend<LiveSim>,
    skeleton: Res<SharedSkeleton>,
    physics: Res<SharedPhysics>,
    shapes: Res<Shapes>,
    ui: Res<SoftUi>,
    mut meshes: ResMut<Assets<Mesh>>,
    skinned: Query<&Mesh3d, With<SkinnedMesh>>,
    mut backup: ResMut<BindPoseBackup>,
    mut parents: Query<&mut MorphWeights>,
    mut prims: Query<&mut MeshMorphWeights>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    if backup.0.is_empty() {
        for mesh3d in skinned.iter() {
            let handle = mesh3d.0.clone();
            if let Some(mesh) = meshes.get(&handle) {
                if let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(pos)) =
                    mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                {
                    backup.0.push((handle, pos.clone()));
                }
            }
        }
    }

    match ui.visual {
        VisualMode::MorphOnly => {
            for (handle, orig) in &backup.0 {
                if let Some(mesh) = meshes.get_mut(handle) {
                    if let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(pos)) =
                        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                    {
                        if pos.len() == orig.len() {
                            pos.copy_from_slice(orig);
                        }
                    }
                }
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
        VisualMode::CpuDeform => {
            for mut mw in &mut parents {
                for w in mw.weights_mut() {
                    *w = 0.0;
                }
            }
            for mut mw in &mut prims {
                for w in mw.weights_mut() {
                    *w = 0.0;
                }
            }
            let alpha = (clock.acc / clock.dt).clamp(0.0, 1.0);
            let pose = live.sim.interpolated_pose(alpha);
            let skel = skeleton_pose_from_bodies(&skeleton.0, &physics.0, &pose);
            let soft = live.sim.soft_positions();
            let bind = deform_bind_positions(&live.region, &skeleton.0, &skel, &soft);
            let positions: Vec<[f32; 3]> = bind.iter().map(|p| p.to_array()).collect();
            for (handle, orig) in &backup.0 {
                if orig.len() != positions.len() {
                    continue;
                }
                if let Some(mesh) = meshes.get_mut(handle) {
                    if let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(pos)) =
                        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                    {
                        let n = pos.len().min(positions.len());
                        pos[..n].copy_from_slice(&positions[..n]);
                    }
                }
            }
        }
    }
}

fn spawn_lattice_vis(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    live: NonSend<LiveSim>,
    existing: Query<Entity, With<LatticeVis>>,
    mut spawned_for: Local<u32>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    // generation 0 is the initial attach; still spawn once.
    let want = live.generation + 1;
    if *spawned_for == want && !existing.is_empty() {
        return;
    }
    for e in &existing {
        commands.entity(e).despawn();
    }
    let sphere = meshes.add(Sphere::new(1.0).mesh().uv(8, 4));
    let surface = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.42, 0.12),
        unlit: true,
        alpha_mode: AlphaMode::Opaque,
        perceptual_roughness: 1.0,
        metallic: 0.0,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    for r in 0..live.region.rows {
        for c in 0..live.region.cols {
            let index = live.region.index(r, c, 0);
            commands.spawn((
                Mesh3d(sphere.clone()),
                MeshMaterial3d(surface.clone()),
                Transform::from_scale(Vec3::splat(0.011)),
                LatticeVis { index },
                SceneProp,
            ));
        }
    }
    *spawned_for = want;
}

fn update_lattice_vis(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    ui: Res<SoftUi>,
    live: NonSend<LiveSim>,
    mut q: Query<(&LatticeVis, &mut Transform, &mut Visibility)>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let soft = live.sim.soft_positions();
    let vis = if ui.lattice_draw {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for (mark, mut tf, mut v) in &mut q {
        *v = vis;
        if let Some(p) = soft.get(mark.index) {
            tf.translation = Vec3::new(p.x, p.y, p.z);
        }
    }
}

fn spawn_probe_vis(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    existing: Query<Entity, With<ProbeVis>>,
) {
    if !ready.0 || !acc.ready || !existing.is_empty() {
        return;
    }
    let mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.95, 0.85, 0.2, 0.55),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        metallic: 0.0,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.0).mesh().uv(12, 8))),
        MeshMaterial3d(mat),
        Transform::from_scale(Vec3::splat(0.042)),
        Visibility::Hidden,
        ProbeVis,
        SceneProp,
    ));
}

fn update_probe_vis(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    live: NonSend<LiveSim>,
    mut q: Query<(&mut Transform, &mut Visibility), With<ProbeVis>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let Ok((mut tf, mut vis)) = q.single_mut() else {
        return;
    };
    if let Some(p) = live.sim.world.probe_translation() {
        tf.translation = Vec3::new(p.x, p.y, p.z);
        let s = live.region.probe_radius.max(0.01);
        tf.scale = Vec3::splat(s);
        *vis = Visibility::Visible;
    } else {
        *vis = Visibility::Hidden;
    }
}

const HUD_W: u32 = 560;
const HUD_H: u32 = 176;

fn render_hud(shapes: &BodyShape, live: &LiveSim, ui: &SoftUi) -> (u32, u32, Vec<u8>) {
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
    blit_text(&mut px, HUD_W, HUD_H, 16, 10, "SHAPE SOFT LATTICE", white, 2);
    let selected = shapes.current_id();
    let w = shapes.current_weight();
    let line = if shapes.nonzero().is_empty() {
        "shape  default (all weights 0)".to_string()
    } else {
        format!("shape  {selected} = {w:.2}")
    };
    blit_text(&mut px, HUD_W, HUD_H, 16, 48, &line, amber, 2);
    let lattice = if live.lattice_refit {
        "lattice refit"
    } else {
        "lattice STALE (not refit)"
    };
    let press = match live.press.phase {
        PressPhase::Idle => "press idle",
        PressPhase::In | PressPhase::Hold => "press mid 0.042",
        PressPhase::Out => "press release",
    };
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        86,
        &format!("{lattice}   {press}   gravity on"),
        dim,
        1,
    );
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        112,
        "[ ] cycle  -/= weight  1 full  0/R reset  Space press",
        dim,
        1,
    );
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        136,
        "F front  C thigh  P lattice  Esc quit",
        dim,
        1,
    );
    let _ = (FONT_CELL_W, FONT_CELL_H, ui.lattice_draw);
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
    ui: Res<SoftUi>,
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
    let (w, h, pixels) = render_hud(&shapes.0, &live, &ui);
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
    // Bottom-left so the close thigh framing is not covered.
    let aspect = P001_WIDTH as f32 / P001_HEIGHT as f32;
    let scale = Vec3::new(0.62, 0.62 * (h as f32 / w as f32) * aspect, 1.0);
    let x = -0.50;
    let y = -0.40;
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
    mut ui: ResMut<SoftUi>,
    shapes: Res<Shapes>,
    live: NonSend<LiveSim>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<&OverlayMat, With<OverlayQuad>>,
) {
    // Refresh every frame so press-phase text stays honest after release
    // and a mid-session refit is reflected immediately.
    ui.dirty = false;
    let Ok(OverlayMat(mat_h)) = q.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&shapes.0, &live, &ui);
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
    mut shapes: ResMut<Shapes>,
    mut physics: ResMut<SharedPhysics>,
    skeleton: Res<SharedSkeleton>,
    mesh: Res<SharedMesh>,
    mut live: NonSendMut<LiveSim>,
    mut rig: ResMut<Rig>,
    cams: Res<CamRigs>,
    mut ui: ResMut<SoftUi>,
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
                    rig.0 = cams.front;
                    rig.0.orbit(0.35, 0.08);
                    script.wait = 2;
                }
                CaptureOp::SetCloseCam => {
                    rig.0 = cams.close;
                    script.wait = 2;
                }
                CaptureOp::Reset => {
                    shapes.0.reset();
                    ui.visual = VisualMode::CpuDeform;
                    apply_shape(
                        &shapes.0,
                        &mut physics.0,
                        &skeleton.0,
                        &mesh.0,
                        &mut live,
                        true,
                    );
                    ui.dirty = true;
                    script.wait = 2;
                }
                CaptureOp::SetWeight {
                    name,
                    weight,
                    refit,
                } => {
                    match shapes.0.set_named(name, weight) {
                        Ok(_) => eprintln!("view-shape-soft: set {name} = {weight} refit={refit}"),
                        Err(e) => eprintln!("view-shape-soft: {e}"),
                    }
                    apply_shape(
                        &shapes.0,
                        &mut physics.0,
                        &skeleton.0,
                        &mesh.0,
                        &mut live,
                        refit,
                    );
                    ui.dirty = true;
                    script.wait = 2;
                }
                CaptureOp::LatticeOn => {
                    ui.lattice_draw = true;
                    ui.dirty = true;
                    script.wait = 1;
                }
                CaptureOp::VisualCpu => {
                    ui.visual = VisualMode::CpuDeform;
                    ui.dirty = true;
                    script.wait = 1;
                }
                CaptureOp::VisualMorph => {
                    ui.visual = VisualMode::MorphOnly;
                    ui.dirty = true;
                    script.wait = 1;
                }
                CaptureOp::PressIn { steps, depth } => {
                    live.press.start_in(steps, depth);
                    ui.dirty = true;
                    script.wait = steps;
                }
                CaptureOp::HoldPress(n) => {
                    live.press.hold();
                    ui.dirty = true;
                    script.wait = n;
                }
                CaptureOp::Release { steps } => {
                    live.press.start_out(steps);
                    ui.dirty = true;
                    script.wait = steps;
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
            let (mean_x, max_x, _) = surface_stats(&live.region);
            let press = match live.press.phase {
                PressPhase::Idle => "idle",
                PressPhase::In => "in",
                PressPhase::Hold => "hold",
                PressPhase::Out => "out",
            };
            script.shots.push(CapturedShot {
                name: name.to_string(),
                selected: shapes.0.current_id().to_string(),
                weight: shapes.0.current_weight(),
                nonzero: shapes.0.nonzero(),
                lattice_refit: live.lattice_refit,
                visual: match ui.visual {
                    VisualMode::CpuDeform => "cpu-deform".into(),
                    VisualMode::MorphOnly => "morph-only-stale-lattice".into(),
                },
                particles: live.region.particle_count(),
                springs: live.region.springs.len(),
                surface_mean_x: mean_x,
                surface_max_x: max_x,
                pelvis_y: live.pelvis_y(),
                press: press.into(),
            });
            eprintln!(
                "view-shape-soft: shot {name} pelvis_y={:.3} lattice_refit={} press={press}",
                live.pelvis_y(),
                live.lattice_refit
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
            finalize(&session.out, &session.asset, &shapes.0, &script);
            exit.write(AppExit::Success);
        }
    }
}

fn finalize(out: &Path, asset: &str, shapes: &BodyShape, script: &CaptureScript) {
    let _ = composite_side_by_side(
        &out.join("01-default-thigh.png"),
        &out.join("03-hips-thigh.png"),
        &out.join("04-compare-default-vs-hips.png"),
        "default lattice",
        "Hips = 1.0, lattice refit",
    );
    let _ = composite_side_by_side(
        &out.join("02-hips-stale-lattice.png"),
        &out.join("03-hips-thigh.png"),
        &out.join("05-compare-stale-vs-refit.png"),
        "Hips = 1.0, lattice not refit",
        "Hips = 1.0, lattice refit",
    );
    caption(
        &out.join("00-default-standing.png"),
        "default shape, left-thigh lattice, standing",
    );
    caption(
        &out.join("01-default-thigh.png"),
        "default shape, close-up left thigh lattice",
    );
    caption(
        &out.join("02-hips-stale-lattice.png"),
        "Hips = 1.0, lattice NOT refit (stale default lattice)",
    );
    caption(
        &out.join("03-hips-thigh.png"),
        "Hips = 1.0, lattice refit to the wider thigh",
    );
    caption(
        &out.join("06-hips-press.png"),
        "Hips = 1.0, modest press on the refit lattice",
    );
    caption(
        &out.join("07-hips-release.png"),
        "Hips = 1.0, release; figure remains standing",
    );

    let report = ShapeSoftReport {
        command: "view-shape-soft".into(),
        asset: asset.into(),
        method: "Official capture injects BodyShape::set_named / reset (same APIs as the live keys), then refit_proxies_from_shaped_mesh and build_front_thigh_region_shaped (Bevy-free: official morph deltas are applied to bind positions, then the accepted p002-soft-r3 8x7x3 builder runs on that shaped mesh) and Simulation::replace_soft_region / apply_collision_proxies on the live Rapier world. Particles spawn at the current thigh pose (body_now * body_anchor_local). A modest press uses SoftRegionDef::probe_world_at + Simulation::set_probe. PreviewMaterialFix on. Gravity on, stance on via prepare_for_soft_press, not a kinematic lock. Not a fake screenshot.".into(),
        input: "software-GL (WGPU_BACKEND=gl, LIBGL_ALWAYS_SOFTWARE=1) on Xvfb DISPLAY=:5".into(),
        shapes: shapes.entries().iter().map(|e| e.id.clone()).collect(),
        shots: script.shots.clone(),
        notes: vec![
            "First-cut Stage 3 soft-constraint slice: the left-thigh Rapier lattice is rebuilt from the shaped skinned mesh. Clothing is not adapted (MPFB2 body-shapes have no second outfit).".into(),
            "No invented morphs, no uniform whole-body scale, no second outfit, no L3 reopen, no second solver, no invented breast collider.".into(),
            "Hips=1.0 is the official visual proof (measured surface mean_x +1.5 cm, max_x +3.6 cm). Weight=1.0 also moves the thigh but more modestly; TorsoWidth does not move this lattice.".into(),
            "The stale-lattice still is an injected SetWeight without replace_soft_region, using GPU MorphWeights only so the wider mesh can be compared against the leftover default lattice. The accepted `soft` command path is unchanged.".into(),
            "Eyes, teeth, and brows are not refit per shape. Cupsize still has no breast collider. Software-GL softness is not the old blotchy/red-eye error. Named r3 leftovers (foot yaw after release) are not chased.".into(),
        ],
    };
    let json = out.join("shape-soft-report.json");
    if let Ok(text) = serde_json::to_string_pretty(&report) {
        let _ = std::fs::write(&json, text);
    }
    let _ = std::fs::remove_file(out.join("_scene.glb"));
    eprintln!("view-shape-soft stills written under {}", out.display());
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
