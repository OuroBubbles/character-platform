//! Interactive Prototype 001 window: mouse-pick a wrist, drag a spring
//! target, release the joint. Physics is stepped at a fixed 120 Hz; the
//! renderer only applies interpolated poses and never writes simulation state.

use std::path::PathBuf;

use anyhow::{Context, Result};
use bevy::input::mouse::MouseButtonInput;
use bevy::input::ButtonState;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_CAMERA_EYE, P001_HEIGHT, P001_LOOK_AT, P001_WIDTH,
};
use character_controller::ActiveRagdollController;
use character_core::pose::skeleton_pose_from_bodies;
use character_core::physics::PhysicsDefinition;
use character_core::Skeleton;
use character_import_gltf::import_gltf;
use character_rapier_adapter::{
    PointerEvent, PointerGrab, PointerPhase, Simulation, ViewCamera, P001_VIEWPORT,
};
use character_recording::RecordingParams;
use glam::Vec2;

pub struct InteractiveOptions {
    pub asset: PathBuf,
    pub out: Option<PathBuf>,
    pub hz: u32,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct SharedPhysics(PhysicsDefinition);

#[derive(Resource)]
struct SimClock {
    acc: f32,
    dt: f32,
}

#[derive(Resource)]
struct PointerState {
    grab: PointerGrab,
    camera: ViewCamera,
    down: bool,
    last_screen: Option<Vec2>,
}

#[derive(Resource)]
struct OutDir(Option<PathBuf>);

/// Rapier simulation is driven exclusively from here; render systems only read poses.
struct LiveSim(Simulation);

pub fn run(opts: InteractiveOptions) -> Result<()> {
    let asset_path = opts.asset.canonicalize().with_context(|| {
        format!("asset not found: {}", opts.asset.display())
    })?;
    let mut asset = import_gltf(&asset_path)?;
    if let Some(phys) = asset.physics.as_mut() {
        phys.timestep_hz = opts.hz;
    }
    let physics = asset
        .physics
        .clone()
        .context("imported character has no physics definition")?;
    let dt = 1.0 / physics.timestep_hz.max(1) as f32;
    let mut sim = Simulation::new(
        physics.clone(),
        ActiveRagdollController {
            motors_enabled: true,
            stance_enabled: true,
        },
    );
    if let Some(out) = &opts.out {
        std::fs::create_dir_all(out)?;
        sim.start_recording(RecordingParams {
            timestep_hz: physics.timestep_hz,
            gravity: physics.gravity.to_array(),
            motors_enabled: true,
            stance_enabled: true,
            character_source: asset_path.to_string_lossy().into_owned(),
            notes: "interactive mouse grab".into(),
        });
    }

    let asset_dir = asset_path.parent().unwrap().to_path_buf();
    let gltf_file = asset_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let ground_y = physics.ground_y;

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — click a wrist and drag (Esc to quit)",
        P001_WIDTH,
        P001_HEIGHT,
        asset_dir,
    ));
    add_preview_scene(
        &mut app,
        gltf_file,
        ground_y,
        P001_CAMERA_EYE,
        P001_LOOK_AT,
    );
    app.insert_resource(SharedSkeleton(asset.skeleton))
        .insert_resource(SharedPhysics(physics))
        .insert_resource(SimClock { acc: 0.0, dt })
        .insert_resource(PointerState {
            grab: PointerGrab::default(),
            camera: ViewCamera::p001(),
            down: false,
            last_screen: None,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_non_send_resource(LiveSim(sim))
        .add_systems(
            Update,
            (handle_pointer, step_physics, apply_visuals, handle_quit).chain(),
        );

    eprintln!(
        "interactive: left-click a wrist, drag, release. Esc or Q quits. Physics {} Hz, grab={}",
        opts.hz,
        character_rapier_adapter::GRAB_METHOD
    );
    app.run();
    Ok(())
}

fn cursor_screen(windows: &Query<&Window, With<PrimaryWindow>>) -> Option<Vec2> {
    let window = windows.single().ok()?;
    let pos = window.cursor_position()?;
    Some(Vec2::new(pos.x, pos.y))
}

fn handle_pointer(
    mut mouse: EventReader<MouseButtonInput>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut pointer: ResMut<PointerState>,
    mut sim: NonSendMut<LiveSim>,
    ready: Res<SceneReady>,
) {
    if !ready.0 {
        return;
    }
    let viewport = windows
        .single()
        .ok()
        .map(|w| Vec2::new(w.width(), w.height()))
        .unwrap_or(P001_VIEWPORT);

    let camera = pointer.camera.clone();
    let pose = sim.0.curr_pose.clone();
    for ev in mouse.read() {
        if ev.button != MouseButton::Left {
            continue;
        }
        let Some(screen) = cursor_screen(&windows).or(pointer.last_screen) else {
            continue;
        };
        pointer.last_screen = Some(screen);
        match ev.state {
            ButtonState::Pressed => {
                pointer.down = true;
                if let Some(cmd) = pointer.grab.handle(
                    PointerEvent {
                        phase: PointerPhase::Press,
                        screen,
                        viewport,
                    },
                    &camera,
                    &pose,
                ) {
                    sim.0.set_grab(Some(cmd));
                }
            }
            ButtonState::Released => {
                pointer.down = false;
                pointer.grab.handle(
                    PointerEvent {
                        phase: PointerPhase::Release,
                        screen,
                        viewport,
                    },
                    &camera,
                    &pose,
                );
                sim.0.set_grab(None);
            }
        }
    }

    if pointer.down && pointer.grab.is_grabbing() {
        if let Some(screen) = cursor_screen(&windows) {
            pointer.last_screen = Some(screen);
            if let Some(cmd) = pointer.grab.handle(
                PointerEvent {
                    phase: PointerPhase::Move,
                    screen,
                    viewport,
                },
                &camera,
                &pose,
            ) {
                sim.0.set_grab(Some(cmd));
            }
        }
    }
}

fn step_physics(time: Res<Time>, mut clock: ResMut<SimClock>, mut sim: NonSendMut<LiveSim>) {
    clock.acc += time.delta_secs();
    // Cap catch-up so a hitch does not spiral.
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
    names: Query<(Entity, &Name)>,
    mut transforms: Query<&mut Transform>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let alpha = (clock.acc / clock.dt).clamp(0.0, 1.0);
    let pose = sim.0.interpolated_pose(alpha);
    let skel = skeleton_pose_from_bodies(&skeleton.0, &physics.0, &pose);
    apply_skeleton_pose(&skeleton.0, &skel, &names, &mut transforms, &acc);
}

fn handle_quit(
    keys: Res<ButtonInput<KeyCode>>,
    mut exit: EventWriter<AppExit>,
    sim: NonSend<LiveSim>,
    out: Res<OutDir>,
) {
    if keys.just_pressed(KeyCode::Escape) || keys.just_pressed(KeyCode::KeyQ) {
        if let (Some(dir), Some(rec)) = (out.0.as_ref(), sim.0.recording.as_ref()) {
            let _ = rec.save_json(dir.join("recording-interactive.json"));
            let _ = sim.0.timings.write_file(dir.join("timing-interactive.log"));
            eprintln!("wrote recording under {}", dir.display());
        }
        exit.write(AppExit::Success);
    }
}
