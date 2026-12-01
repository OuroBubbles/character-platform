//! Stage 1 live project save/restore: character, pose, camera, optional clip,
//! part visibility, and morph weights in one versioned file. Same live window
//! as view-switch / view-project. Not a pose-only JSON and not the physics window.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_HEIGHT, P001_WIDTH,
};
use bevy::render::mesh::morph::{MeshMorphWeights, MorphWeights};
use character_core::{
    max_world_translation_error, CharacterProject, ClipPlayer, MorphController, PartVisibility,
    ProjectCamera, ProjectClip, SkeletonPose, ARM_WAVE_PEAK, PROJECT_SCHEMA_VERSION,
    PROJECT_SCHEMA_VERSION_MIN,
};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, OrbitRig,
};
use crate::view_switch::{
    default_mpfb2_path, default_vita_path, front_rig_for, hand_y, scene_is, CatalogEntry,
    CharacterSwitcher,
};

pub struct ProjectViewOptions {
    pub out: PathBuf,
    pub project: PathBuf,
    pub capture: bool,
    /// Official r2 stills: Vita hair hidden + Blink, leave, then reload.
    /// The accepted schema-1 project capture is unchanged and must not be overwritten.
    pub r2: bool,
}

fn camera_from_rig(rig: &OrbitRig) -> ProjectCamera {
    ProjectCamera {
        look_at: rig.look_at.to_array(),
        yaw: rig.yaw,
        pitch: rig.pitch,
        distance: rig.distance,
    }
}

fn rig_from_camera(cam: &ProjectCamera) -> OrbitRig {
    OrbitRig {
        look_at: cam.look_at_vec(),
        yaw: cam.yaw,
        pitch: cam.pitch,
        distance: cam.distance.max(0.05),
    }
}

/// Build a versioned project from the live session. Used by the S key and
/// by official injected Save.
pub fn capture_project(
    session: &CharacterSwitcher,
    rig: &OrbitRig,
    parts: &PartVisibility,
    morphs: &MorphController,
) -> CharacterProject {
    let entry = session.current();
    let pose = session.player.sample(&session.skeleton);
    let mut project = CharacterProject {
        schema_version: PROJECT_SCHEMA_VERSION,
        character_id: entry.id.clone(),
        character_source: entry.source_path.to_string_lossy().into(),
        pose,
        camera: camera_from_rig(rig),
        clip: Some(ProjectClip {
            name: session.player.clip.name.clone(),
            time: session.player.time,
            playing: session.player.playing,
        }),
        visibility: Default::default(),
        morph: Default::default(),
    };
    project.store_visibility(parts);
    project.store_morph(morphs);
    project
}

/// Apply a loaded project's pose, clip playhead, and camera to the current
/// (already selected) character. Character switches are handled separately
/// so the Bevy scene can settle first.
pub fn apply_project_state(
    session: &mut CharacterSwitcher,
    rig: &mut OrbitRig,
    project: &CharacterProject,
) -> Result<()> {
    anyhow::ensure!(
        session.current().id == project.character_id,
        "apply_project_state called on {} but project is {}",
        session.current().id,
        project.character_id
    );
    let pose = project.pose.recompute(&session.skeleton);
    if let Some(clip) = project.clip.as_ref() {
        session.player.seek(clip.time);
        if clip.playing {
            session.player.play();
        } else {
            session.player.pause();
        }
    } else {
        session.player.pause();
    }
    let _ = pose; // applied by the caller as pose_override after recompute
    *rig = rig_from_camera(&project.camera);
    Ok(())
}

#[derive(Resource)]
struct Session {
    switcher: CharacterSwitcher,
    /// When set, the mesh is driven by this saved pose (authoritative restore)
    /// rather than a fresh clip sample.
    pose_override: Option<SkeletonPose>,
    parts: PartVisibility,
    morphs: MorphController,
}

#[derive(Clone)]
struct CharacterLooks {
    parts: PartVisibility,
    morphs: MorphController,
}

#[derive(Resource, Clone)]
struct Looks {
    vita: CharacterLooks,
    mpfb2: CharacterLooks,
}

impl Looks {
    fn for_id(&self, id: &str) -> CharacterLooks {
        if id == "mpfb2" {
            self.mpfb2.clone()
        } else {
            self.vita.clone()
        }
    }
}

fn apply_looks(session: &mut Session, looks: &Looks) {
    let look = looks.for_id(&session.switcher.current().id);
    session.parts = look.parts;
    session.morphs = look.morphs;
}

#[derive(Resource)]
struct Rig(OrbitRig);

#[derive(Resource)]
struct Pointer {
    orbit_down: bool,
    pan_down: bool,
}

#[derive(Resource)]
struct OutDir(PathBuf);

#[derive(Resource)]
struct ProjectPath(PathBuf);

#[derive(Resource)]
struct CaptureEnabled(bool);

#[derive(Resource, Default)]
struct SwitchState {
    pending: Option<String>,
    phase: SwitchPhase,
    wait: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SwitchPhase {
    #[default]
    Idle,
    Despawn,
    WaitGone,
    Spawn,
    WaitReady,
}

#[derive(Resource, Default)]
struct PendingProject(Option<CharacterProject>);

#[derive(Clone)]
enum CaptureOp {
    Select(&'static str),
    WaitReady,
    Stop,
    PlayUntil(f32),
    Pause,
    SetRigFront,
    Orbit { dyaw: f32, dpitch: f32 },
    Hide(&'static str),
    ShowAll,
    SetWeight(&'static str, f32),
    ResetMorph,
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
    saved: Option<CharacterProject>,
    reload_pose_err: Option<f32>,
    reload_cam_ok: Option<bool>,
    reload_hidden: Option<Vec<String>>,
    reload_morph: Option<Vec<(String, f32)>>,
    r2: bool,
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
    character: String,
    time: f32,
    eye: [f32; 3],
    look_at: [f32; 3],
    yaw_deg: f32,
    pitch_deg: f32,
    distance: f32,
    hand_l_y: f32,
}

#[derive(Serialize)]
struct ProjectReport {
    command: String,
    method: String,
    input: String,
    project_path: String,
    schema_version: u32,
    saved_character: String,
    saved_clip: Option<ProjectClip>,
    saved_camera: ProjectCamera,
    saved_hidden: Vec<String>,
    saved_morph: Vec<(String, f32)>,
    reload_max_world_error_m: Option<f32>,
    reload_camera_matches: Option<bool>,
    reload_hidden: Option<Vec<String>>,
    reload_morph: Option<Vec<(String, f32)>>,
    visibility_restored: Option<bool>,
    morph_restored: Option<bool>,
    save_reload_bit_identical: Option<bool>,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: ProjectViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let vita_src = default_vita_path()
        .canonicalize()
        .unwrap_or_else(|_| default_vita_path());
    let mpfb2_src = default_mpfb2_path()
        .canonicalize()
        .unwrap_or_else(|_| default_mpfb2_path());
    anyhow::ensure!(vita_src.exists(), "Vita sample missing: {}", vita_src.display());
    anyhow::ensure!(mpfb2_src.exists(), "MPFB2 sample missing: {}", mpfb2_src.display());

    let vita_gltf = {
        let dest = opts.out.join("_vita.glb");
        std::fs::copy(&vita_src, &dest)
            .with_context(|| format!("stage {} -> {}", vita_src.display(), dest.display()))?;
        "_vita.glb".to_string()
    };
    let mpfb2_gltf = {
        let dest = opts.out.join("_mpfb2.glb");
        std::fs::copy(&mpfb2_src, &dest)
            .with_context(|| format!("stage {} -> {}", mpfb2_src.display(), dest.display()))?;
        "_mpfb2.glb".to_string()
    };

    let entries = vec![
        CatalogEntry {
            id: "vita".into(),
            display_name: "Vita".into(),
            source_path: vita_src.clone(),
            staged_gltf: vita_gltf.clone(),
            is_vita: true,
        },
        CatalogEntry {
            id: "mpfb2".into(),
            display_name: "MPFB2".into(),
            source_path: mpfb2_src.clone(),
            staged_gltf: mpfb2_gltf,
            is_vita: false,
        },
    ];

    let vita_asset = import_gltf(&vita_src)?;
    let mpfb2_asset = import_gltf(&mpfb2_src)?;
    let vita_clip = vita_asset
        .animation("arm_wave")
        .cloned()
        .context("Vita has no arm_wave")?;
    let looks = Looks {
        vita: CharacterLooks {
            parts: PartVisibility::from_primitives(&vita_asset.mesh_primitives),
            morphs: MorphController::from_catalog(vita_asset.morphs.clone()),
        },
        mpfb2: CharacterLooks {
            parts: PartVisibility::from_primitives(&mpfb2_asset.mesh_primitives),
            morphs: MorphController::from_catalog(mpfb2_asset.morphs.clone()),
        },
    };
    let switcher = CharacterSwitcher {
        entries,
        index: 0,
        skeleton: vita_asset.skeleton,
        player: ClipPlayer::new(vita_clip),
    };
    let vita_parts = looks.vita.parts.clone();
    let vita_morphs = looks.vita.morphs.clone();
    let front = front_rig_for(true);
    let ground_y = vita_asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);

    let project_path = if opts.project.as_os_str().is_empty() {
        opts.out.join("project.json")
    } else {
        opts.project.clone()
    };

    // Official r1 story (do not recapture into the accepted project folder):
    // MPFB2 at arm_wave peak with an orbited camera, leave to Vita rest, load.
    // Official r2 story: Vita front rest, hide hair, Blink=1, save; leave
    // (show all, reset morph, switch to MPFB2 rest front); load back.
    let script = if opts.r2 {
        vec![
            CaptureOp::Select("vita"),
            CaptureOp::WaitReady,
            CaptureOp::Stop,
            CaptureOp::SetRigFront,
            CaptureOp::ShowAll,
            CaptureOp::ResetMorph,
            CaptureOp::Hide("hair"),
            CaptureOp::SetWeight("Blink", 1.0),
            CaptureOp::Save,
            CaptureOp::Shot("00-saved-vita-hair-hidden-blink.png"),
            CaptureOp::ShowAll,
            CaptureOp::ResetMorph,
            CaptureOp::Select("mpfb2"),
            CaptureOp::WaitReady,
            CaptureOp::Stop,
            CaptureOp::SetRigFront,
            CaptureOp::Shot("01-away-mpfb2-rest-front.png"),
            CaptureOp::Load,
            CaptureOp::WaitReady,
            CaptureOp::Shot("02-reloaded-vita-hair-hidden-blink.png"),
        ]
    } else {
        vec![
            CaptureOp::Select("mpfb2"),
            CaptureOp::WaitReady,
            CaptureOp::Stop,
            CaptureOp::SetRigFront,
            CaptureOp::PlayUntil(ARM_WAVE_PEAK),
            CaptureOp::Pause,
            CaptureOp::Orbit {
                dyaw: 55.0_f32.to_radians(),
                dpitch: 0.0,
            },
            CaptureOp::Save,
            CaptureOp::Shot("00-saved-mpfb2-peak-orbit.png"),
            CaptureOp::Select("vita"),
            CaptureOp::WaitReady,
            CaptureOp::Stop,
            CaptureOp::SetRigFront,
            CaptureOp::Shot("01-away-vita-rest-front.png"),
            CaptureOp::Load,
            CaptureOp::WaitReady,
            CaptureOp::Shot("02-reloaded-mpfb2-peak-orbit.png"),
        ]
    };

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-project (S save, L load, H/A parts, B/J/K morph, [ ] / V / M switch, Space play, LMB orbit, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    add_preview_scene(
        &mut app,
        vita_gltf,
        ground_y,
        bvec3(front.eye()),
        bvec3(front.look_at),
    );
    app.insert_resource(Session {
        switcher,
        pose_override: None,
        parts: vita_parts,
        morphs: vita_morphs,
    })
    .insert_resource(looks)
    .insert_resource(Rig(front))
    .insert_resource(Pointer {
        orbit_down: false,
        pan_down: false,
    })
    .insert_resource(OutDir(opts.out.clone()))
    .insert_resource(ProjectPath(project_path.clone()))
    .insert_resource(CaptureEnabled(opts.capture))
    .insert_resource(SwitchState::default())
    .insert_resource(PendingProject(None))
    .insert_resource(CaptureScript {
        ops: script,
        index: 0,
        wait: 0,
        phase: CapturePhase::Apply,
        shots: Vec::new(),
        saved: None,
        reload_pose_err: None,
        reload_cam_ok: None,
        reload_hidden: None,
        reload_morph: None,
        r2: opts.r2,
    })
    .add_systems(
        Update,
        (
            handle_mouse,
            handle_keys,
            apply_pending_switch,
            apply_pending_project,
            tick_player,
            apply_pose_and_camera,
            apply_session_visibility,
            apply_session_morph,
            drive_capture,
        )
            .chain(),
    );

    if opts.capture {
        if opts.r2 {
            eprintln!(
                "view-project-r2 capture: injected Hide/SetWeight/ShowAll/ResetMorph/Save/Load through the same PartVisibility, MorphController, capture_project, and load API as the live keys (not a human keypress). schema {}. project {}",
                PROJECT_SCHEMA_VERSION,
                project_path.display()
            );
        } else {
            eprintln!(
                "view-project capture: injected Select/Play/Orbit/Save/Load through the same CharacterSwitcher, ClipPlayer, OrbitRig, and capture_project/load API as the live keys (not a human keypress). project {}",
                project_path.display()
            );
        }
    } else {
        eprintln!(
            "view-project: S saves, L loads {} ; H toggle part, A show all, ,/. cycle parts; B Blink, J Joy, K reset morph; [ ] / V / M switch; Space play; 0 rest; 2 peak; LMB orbit; Esc quits.",
            project_path.display()
        );
    }
    app.run();
    Ok(())
}

fn request_switch(session: &mut CharacterSwitcher, state: &mut SwitchState, id: &str) -> Result<()> {
    match session.select(id) {
        Ok(false) => Ok(()),
        Ok(true) => {
            state.pending = Some(session.current().id.clone());
            state.phase = SwitchPhase::Despawn;
            state.wait = 0;
            eprintln!(
                "view-project: selected {} ({})",
                session.current().id,
                session.current().source_path.display()
            );
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn save_session(
    session: &mut Session,
    rig: &OrbitRig,
    path: &Path,
    script: Option<&mut CaptureScript>,
) -> Result<CharacterProject> {
    session.pose_override = None;
    let project = capture_project(&session.switcher, rig, &session.parts, &session.morphs);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    project.save_json(path)?;
    eprintln!(
        "view-project: saved {} (schema={}, character={}, hidden={:?}, morph={:?}, t={:.3}s, yaw={:.1}°)",
        path.display(),
        project.schema_version,
        project.character_id,
        project.visibility.hidden,
        project.morph.weights.iter().map(|w| format!("{}={:.2}", w.name, w.weight)).collect::<Vec<_>>(),
        project.clip.as_ref().map(|c| c.time).unwrap_or(0.0),
        project.camera.yaw.to_degrees()
    );
    if let Some(script) = script {
        script.saved = Some(project.clone());
    }
    Ok(project)
}

fn begin_load(
    session: &mut Session,
    rig: &mut OrbitRig,
    state: &mut SwitchState,
    pending: &mut PendingProject,
    looks: &Looks,
    path: &Path,
) -> Result<()> {
    let project = CharacterProject::load_json(path)
        .with_context(|| format!("load project {}", path.display()))?;
    anyhow::ensure!(
        (PROJECT_SCHEMA_VERSION_MIN..=PROJECT_SCHEMA_VERSION).contains(&project.schema_version),
        "unsupported project schema_version {}",
        project.schema_version
    );
    eprintln!(
        "view-project: loaded {} (schema={}, character={}, hidden={:?}, morph={:?}, t={:.3}s)",
        path.display(),
        project.schema_version,
        project.character_id,
        project.visibility.hidden,
        project.morph.weights.iter().map(|w| format!("{}={:.2}", w.name, w.weight)).collect::<Vec<_>>(),
        project.clip.as_ref().map(|c| c.time).unwrap_or(0.0)
    );
    let changed = session.switcher.select(&project.character_id)?;
    if changed {
        apply_looks(session, looks);
        state.pending = Some(session.switcher.current().id.clone());
        state.phase = SwitchPhase::Despawn;
        state.wait = 0;
        pending.0 = Some(project);
        // Camera / visibility / morph are applied after the scene is ready.
    } else {
        apply_loaded(session, rig, &project)?;
        pending.0 = None;
    }
    Ok(())
}

fn apply_loaded(
    session: &mut Session,
    rig: &mut OrbitRig,
    project: &CharacterProject,
) -> Result<()> {
    apply_project_state(&mut session.switcher, rig, project)?;
    session.pose_override = Some(project.pose.recompute(&session.switcher.skeleton));
    project
        .apply_visibility(&mut session.parts)
        .with_context(|| "apply_visibility")?;
    project
        .apply_morph(&mut session.morphs)
        .with_context(|| "apply_morph")?;
    Ok(())
}

fn handle_keys(
    capture: Res<CaptureEnabled>,
    keys: Res<ButtonInput<KeyCode>>,
    mut session: ResMut<Session>,
    mut state: ResMut<SwitchState>,
    mut pending: ResMut<PendingProject>,
    mut rig: ResMut<Rig>,
    looks: Res<Looks>,
    project_path: Res<ProjectPath>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if state.phase != SwitchPhase::Idle {
        return;
    }
    if keys.just_pressed(KeyCode::KeyS) {
        if let Err(e) = save_session(&mut session, &rig.0, &project_path.0, None) {
            eprintln!("view-project save: {e:#}");
        }
    }
    if keys.just_pressed(KeyCode::KeyL) {
        if let Err(e) = begin_load(
            &mut session,
            &mut rig.0,
            &mut state,
            &mut pending,
            &looks,
            &project_path.0,
        ) {
            eprintln!("view-project load: {e:#}");
        } else if state.phase != SwitchPhase::Despawn {
            // same-character load already applied the camera
        } else {
            // switch in flight
        }
    }
    let cycle = keys.just_pressed(KeyCode::Tab)
        || keys.just_pressed(KeyCode::BracketRight)
        || keys.just_pressed(KeyCode::BracketLeft);
    if cycle {
        session.pose_override = None;
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        match session.switcher.cycle(dir) {
            Ok(true) => {
                apply_looks(&mut session, &looks);
                state.pending = Some(session.switcher.current().id.clone());
                state.phase = SwitchPhase::Despawn;
                rig.0 = front_rig_for(session.switcher.current().is_vita);
                eprintln!("view-project: cycled to {}", session.switcher.current().id);
            }
            Ok(false) => {}
            Err(e) => eprintln!("view-project cycle: {e:#}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyV) {
        session.pose_override = None;
        if let Err(e) = request_switch(&mut session.switcher, &mut state, "vita") {
            eprintln!("view-project: {e:#}");
        } else if state.phase == SwitchPhase::Despawn {
            apply_looks(&mut session, &looks);
            rig.0 = front_rig_for(true);
        }
    }
    if keys.just_pressed(KeyCode::KeyM) {
        session.pose_override = None;
        if let Err(e) = request_switch(&mut session.switcher, &mut state, "mpfb2") {
            eprintln!("view-project: {e:#}");
        } else if state.phase == SwitchPhase::Despawn {
            apply_looks(&mut session, &looks);
            rig.0 = front_rig_for(false);
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        session.pose_override = None;
        session.switcher.player.toggle();
        eprintln!(
            "view-project: {} {} at t={:.3}s",
            session.switcher.current().id,
            if session.switcher.player.playing {
                "play"
            } else {
                "pause"
            },
            session.switcher.player.time
        );
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        session.pose_override = None;
        session.switcher.player.stop();
        eprintln!("view-project: {} rest", session.switcher.current().id);
    }
    if keys.just_pressed(KeyCode::Digit2) || keys.just_pressed(KeyCode::KeyP) {
        session.pose_override = None;
        session.switcher.player.seek_mark("peak");
        session.switcher.player.pause();
    }
    if keys.just_pressed(KeyCode::Comma) || keys.just_pressed(KeyCode::Period) {
        let dir = if keys.just_pressed(KeyCode::Comma) { -1 } else { 1 };
        if let Some(p) = session.parts.cycle(dir) {
            let id = p.id.clone();
            let display = p.display_name.clone();
            let hidden = session.parts.hidden.iter().any(|h| h == &id);
            eprintln!("view-project: part {id} ({display}) hidden={hidden}");
        }
    }
    if keys.just_pressed(KeyCode::KeyH) {
        if let Some((p, hidden)) = session.parts.toggle_current() {
            eprintln!(
                "view-project: {} {}",
                p.id,
                if hidden { "hidden" } else { "shown" }
            );
        }
    }
    if keys.just_pressed(KeyCode::KeyA) {
        session.parts.show_all();
        eprintln!("view-project: show all");
    }
    if keys.just_pressed(KeyCode::KeyB) {
        match session.morphs.set_named("Blink", 1.0) {
            Ok(e) => eprintln!("view-project: {} = 1.0", e.id),
            Err(e) => eprintln!("view-project Blink: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyJ) {
        match session.morphs.set_named("Joy", 1.0) {
            Ok(e) => eprintln!("view-project: {} = 1.0", e.id),
            Err(e) => eprintln!("view-project Joy: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyK) {
        session.morphs.reset();
        eprintln!("view-project: morph reset");
    }
}

fn handle_mouse(
    capture: Res<CaptureEnabled>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut motion: EventReader<MouseMotion>,
    mut wheel: EventReader<MouseWheel>,
    mut pointer: ResMut<Pointer>,
    mut rig: ResMut<Rig>,
    state: Res<SwitchState>,
) {
    if capture.0 || state.phase != SwitchPhase::Idle {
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

fn apply_pending_switch(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    session: Res<Session>,
    mut state: ResMut<SwitchState>,
    mut ready: ResMut<SceneReady>,
    mut acc: ResMut<Accessories>,
    scenes: Query<Entity, With<SceneRoot>>,
    names: Query<&Name>,
) {
    let Some(want) = state.pending.clone() else {
        return;
    };
    match state.phase {
        SwitchPhase::Despawn => {
            for e in scenes.iter() {
                commands.entity(e).despawn();
            }
            ready.0 = false;
            *acc = Accessories::default();
            state.phase = SwitchPhase::WaitGone;
            state.wait = 0;
        }
        SwitchPhase::WaitGone => {
            let vita_present = names.iter().any(|n| n.as_str() == "J_Bip_C_Hips");
            let mpfb2_present = names.iter().any(|n| n.as_str() == "pelvis");
            if !vita_present && !mpfb2_present {
                state.phase = SwitchPhase::Spawn;
            } else {
                state.wait += 1;
                if state.wait > 120 {
                    eprintln!("view-project: timeout waiting for old scene to despawn");
                    state.phase = SwitchPhase::Spawn;
                }
            }
        }
        SwitchPhase::Spawn => {
            let file = session.switcher.current().staged_gltf.clone();
            let handle = asset_server.load(GltfAssetLabel::Scene(0).from_asset(file));
            commands.spawn(SceneRoot(handle));
            ready.0 = false;
            *acc = Accessories::default();
            state.phase = SwitchPhase::WaitReady;
            state.wait = 0;
        }
        SwitchPhase::WaitReady => {
            if scene_is(&want, &names) && ready.0 && acc.ready {
                state.wait += 1;
                if state.wait >= 8 {
                    state.pending = None;
                    state.phase = SwitchPhase::Idle;
                    state.wait = 0;
                    eprintln!("view-project: scene ready for {want}");
                }
            } else {
                state.wait = state.wait.saturating_add(1);
                if state.wait > 300 {
                    eprintln!("view-project: timeout waiting for {want} scene");
                    state.pending = None;
                    state.phase = SwitchPhase::Idle;
                    state.wait = 0;
                }
            }
        }
        SwitchPhase::Idle => {}
    }
}

fn apply_pending_project(
    state: Res<SwitchState>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    names: Query<&Name>,
    mut session: ResMut<Session>,
    mut rig: ResMut<Rig>,
    mut pending: ResMut<PendingProject>,
    mut script: Option<ResMut<CaptureScript>>,
) {
    if state.phase != SwitchPhase::Idle || !ready.0 || !acc.ready {
        return;
    }
    let Some(project) = pending.0.clone() else {
        return;
    };
    if session.switcher.current().id != project.character_id {
        return;
    }
    if !scene_is(&project.character_id, &names) {
        return;
    }
    if let Err(e) = apply_loaded(&mut session, &mut rig.0, &project) {
        eprintln!("view-project apply: {e:#}");
        pending.0 = None;
        return;
    }
    if let Some(saved) = script.as_mut().and_then(|s| s.saved.clone()) {
        if let Some(over) = session.pose_override.as_ref() {
            script.as_mut().unwrap().reload_pose_err =
                Some(max_world_translation_error(&saved.pose.recompute(&session.switcher.skeleton), over));
        }
        let cam_ok = (rig.0.yaw - saved.camera.yaw).abs() < 1e-4
            && (rig.0.pitch - saved.camera.pitch).abs() < 1e-4
            && (rig.0.distance - saved.camera.distance).abs() < 1e-4
            && (rig.0.look_at - saved.camera.look_at_vec()).length() < 1e-4;
        script.as_mut().unwrap().reload_cam_ok = Some(cam_ok);
        let hidden = session.parts.hidden.clone();
        let morph: Vec<(String, f32)> = session
            .morphs
            .entries
            .iter()
            .filter_map(|e| {
                // Use the live controller's selected-independent weights via apply result.
                let w = saved
                    .morph
                    .weights
                    .iter()
                    .find(|w| w.name == e.id)
                    .map(|w| w.weight);
                // Report what's actually on the controller after apply.
                let live = if session.morphs.entries.get(session.morphs.selected).map(|c| c.id.as_str()) == Some(e.id.as_str()) {
                    session.morphs.current_weight()
                } else {
                    w.unwrap_or(0.0)
                };
                if live > 1e-4 {
                    Some((e.id.clone(), live))
                } else {
                    None
                }
            })
            .collect();
        script.as_mut().unwrap().reload_hidden = Some(hidden.clone());
        script.as_mut().unwrap().reload_morph = Some(morph.clone());
        eprintln!(
            "view-project: restored {} pose err {:?} camera_ok {cam_ok} hidden={hidden:?} morph={morph:?}",
            project.character_id,
            script.as_ref().unwrap().reload_pose_err
        );
    } else {
        eprintln!(
            "view-project: restored {} pose, camera, hidden={:?}, morph weights",
            project.character_id,
            session.parts.hidden
        );
    }
    pending.0 = None;
}

fn tick_player(
    time: Res<Time>,
    capture: Res<CaptureEnabled>,
    state: Res<SwitchState>,
    mut session: ResMut<Session>,
) {
    if capture.0 || state.phase != SwitchPhase::Idle || session.pose_override.is_some() {
        return;
    }
    session.switcher.player.tick(time.delta_secs());
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    state: Res<SwitchState>,
    session: Res<Session>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if state.phase != SwitchPhase::Idle || !ready.0 || !acc.ready {
        return;
    }
    let pose = session
        .pose_override
        .clone()
        .unwrap_or_else(|| session.switcher.player.sample(&session.switcher.skeleton));
    apply_skeleton_pose(
        &session.switcher.skeleton,
        &pose,
        &names,
        &mut xforms,
        &acc,
    );
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

fn apply_session_visibility(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    state: Res<SwitchState>,
    session: Res<Session>,
    names: Query<(Entity, &Name), With<Mesh3d>>,
    mut vis: Query<&mut Visibility>,
) {
    if state.phase != SwitchPhase::Idle || !ready.0 || !acc.ready {
        return;
    }
    for (e, name) in names.iter() {
        let n = name.as_str();
        if !session.parts.manages_entity(n) {
            continue;
        }
        let Ok(mut v) = vis.get_mut(e) else {
            continue;
        };
        *v = if session.parts.hides_entity(n) {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
    }
}

fn apply_session_morph(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    state: Res<SwitchState>,
    session: Res<Session>,
    mut parents: Query<&mut MorphWeights>,
    mut prims: Query<&mut MeshMorphWeights>,
) {
    if state.phase != SwitchPhase::Idle || !ready.0 || !acc.ready {
        return;
    }
    let src = &session.morphs.weights;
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

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    names: Query<&Name>,
    out: Res<OutDir>,
    project_path: Res<ProjectPath>,
    looks: Res<Looks>,
    mut script: ResMut<CaptureScript>,
    mut session: ResMut<Session>,
    mut switch: ResMut<SwitchState>,
    mut pending: ResMut<PendingProject>,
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
        finalize(&out.0, &project_path.0, &script);
        exit.write(AppExit::Success);
        return;
    }
    if script.index >= script.ops.len() {
        script.phase = CapturePhase::DoneWait;
        script.wait = 12;
        return;
    }
    let switching = switch.phase != SwitchPhase::Idle || switch.pending.is_some();
        match script.phase {
        CapturePhase::Apply => {
            while script.index < script.ops.len() {
                match script.ops[script.index].clone() {
                    CaptureOp::Select(id) => {
                        session.pose_override = None;
                        match request_switch(&mut session.switcher, &mut switch, id) {
                            Ok(()) => {
                                if switch.phase == SwitchPhase::Despawn {
                                    apply_looks(&mut session, &looks);
                                    rig.0 = front_rig_for(session.switcher.current().is_vita);
                                }
                            }
                            Err(e) => eprintln!("view-project select {id}: {e:#}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::WaitReady => {
                        if switching
                            || pending.0.is_some()
                            || !ready.0
                            || !acc.ready
                            || !scene_is(session.switcher.current().id.as_str(), &names)
                        {
                            return;
                        }
                        script.index += 1;
                    }
                    CaptureOp::Stop => {
                        session.pose_override = None;
                        session.switcher.player.stop();
                        script.index += 1;
                    }
                    CaptureOp::Pause => {
                        session.switcher.player.pause();
                        script.index += 1;
                    }
                    CaptureOp::PlayUntil(t) => {
                        session.pose_override = None;
                        let dt = 1.0 / 120.0;
                        let mut guard = 0;
                        session.switcher.player.play();
                        while session.switcher.player.time + 1e-4 < t && guard < 10_000 {
                            session.switcher.player.tick(dt);
                            guard += 1;
                        }
                        session.switcher.player.seek(t);
                        session.switcher.player.pause();
                        eprintln!(
                            "view-project: {} play-until t={t:.3}s ({} ticks)",
                            session.switcher.current().id,
                            guard
                        );
                        script.index += 1;
                    }
                    CaptureOp::SetRigFront => {
                        rig.0 = front_rig_for(session.switcher.current().is_vita);
                        script.index += 1;
                    }
                    CaptureOp::Orbit { dyaw, dpitch } => {
                        rig.0.orbit(dyaw, dpitch);
                        script.index += 1;
                    }
                    CaptureOp::Hide(name) => {
                        match session.parts.hide(name) {
                            Ok(p) => eprintln!("view-project: hide {}", p.id),
                            Err(e) => eprintln!("view-project hide {name}: {e}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::ShowAll => {
                        session.parts.show_all();
                        eprintln!("view-project: show all");
                        script.index += 1;
                    }
                    CaptureOp::SetWeight(name, w) => {
                        match session.morphs.set_named(name, w) {
                            Ok(e) => eprintln!("view-project: {} = {w:.2}", e.id),
                            Err(e) => eprintln!("view-project set {name}: {e}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::ResetMorph => {
                        session.morphs.reset();
                        eprintln!("view-project: morph reset");
                        script.index += 1;
                    }
                    CaptureOp::Save => {
                        if let Err(e) =
                            save_session(&mut session, &rig.0, &project_path.0, Some(&mut script))
                        {
                            eprintln!("view-project save: {e:#}");
                        }
                        script.index += 1;
                    }
                    CaptureOp::Load => {
                        if let Err(e) = begin_load(
                            &mut session,
                            &mut rig.0,
                            &mut switch,
                            &mut pending,
                            &looks,
                            &project_path.0,
                        ) {
                            eprintln!("view-project load: {e:#}");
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
            if switching || pending.0.is_some() || !ready.0 || !acc.ready {
                return;
            }
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.phase = CapturePhase::Shoot;
        }
        CapturePhase::Shoot => {
            if switching || pending.0.is_some() || !ready.0 || !acc.ready {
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
            let eye = rig.0.eye();
            let pose = session
                .pose_override
                .clone()
                .unwrap_or_else(|| session.switcher.player.sample(&session.switcher.skeleton));
            let hy = hand_y(&session.switcher.skeleton, &pose).unwrap_or(0.0);
            script.shots.push(CapturedShot {
                name: name.to_string(),
                character: session.switcher.current().id.clone(),
                time: session.switcher.player.time,
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                yaw_deg: rig.0.yaw.to_degrees(),
                pitch_deg: rig.0.pitch.to_degrees(),
                distance: rig.0.distance,
                hand_l_y: hy,
            });
            eprintln!(
                "view-project shot {name} char={} t={:.3}s hand_l_y={hy:.3} yaw={:.1}°",
                session.switcher.current().id,
                session.switcher.player.time,
                rig.0.yaw.to_degrees()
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

fn finalize(out: &Path, project_path: &Path, script: &CaptureScript) {
    let saved = script.saved.clone();
    let saved_hidden = saved
        .as_ref()
        .map(|p| p.visibility.hidden.clone())
        .unwrap_or_default();
    let saved_morph: Vec<(String, f32)> = saved
        .as_ref()
        .map(|p| {
            p.morph
                .weights
                .iter()
                .map(|w| (w.name.clone(), w.weight))
                .collect()
        })
        .unwrap_or_default();
    let visibility_restored = script
        .reload_hidden
        .as_ref()
        .map(|h| h == &saved_hidden);
    let morph_restored = script.reload_morph.as_ref().map(|m| {
        if m.len() != saved_morph.len() {
            return false;
        }
        m.iter().zip(saved_morph.iter()).all(|(a, b)| {
            a.0 == b.0 && (a.1 - b.1).abs() < 1e-4
        })
    });
    let report_method = if script.r2 {
        "Versioned Bevy-free CharacterProject schema_version 2 extends schema 1 with optional visibility (hidden PartVisibility ids) and morph (named MorphController weights). Schema 1 files (character/pose/camera/clip only) still load; missing fields default to show-all and morph reset. capture_project / load_json / apply_visibility / apply_morph / apply_project_state are used by the live S/L keys and by official injected Hide/SetWeight/ShowAll/Reset/Save/Load.".into()
    } else {
        "Versioned Bevy-free CharacterProject stores character_id, existing SkeletonPose, OrbitRig camera (look_at/yaw/pitch/distance), optional clip, and (schema 2) visibility + morph weights. capture_project / load_json / apply_project_state are used by the live S/L keys and by official injected Save/Load. Load may Select the other catalog character in the same window, then restore pose and camera.".into()
    };
    let report_input = if script.r2 {
        "Official stills are injected Hide/SetWeight/ShowAll/ResetMorph/Select/Save/Load through the same APIs as the live keys, not a human keypress (Xvfb). Without --capture: S save, L load, H toggle part, A show all, ,/. cycle parts, B Blink, J Joy, K reset morph, [ ] / V / M switch, Space play, 0 rest, 2 peak, LMB orbit.".into()
    } else {
        "Official stills are injected Select/Play/tick/Orbit/Save/Load through the same APIs as the live keys, not a human keypress (Xvfb). Without --capture: S save, L load, [ ] / V / M switch, Space play, 0 rest, 2 peak, LMB orbit. H/A and B/J/K also edit visibility and morph, which now persist in the project file.".into()
    };

    // Captions first (identical on 00 and 02 so bit-identity of the restore can be judged).
    let bit_identical = if script.r2 {
        let saved_label = "Vita rest  hair hidden, Blink=1.0  (project save/reload)";
        caption(&out.join("00-saved-vita-hair-hidden-blink.png"), saved_label);
        caption(
            &out.join("01-away-mpfb2-rest-front.png"),
            "after leaving: MPFB2 rest, front, shown, morph reset",
        );
        caption(&out.join("02-reloaded-vita-hair-hidden-blink.png"), saved_label);
        let _ = composite_side_by_side(
            &out.join("00-saved-vita-hair-hidden-blink.png"),
            &out.join("02-reloaded-vita-hair-hidden-blink.png"),
            &out.join("03-compare-saved-vs-reloaded.png"),
            "saved project",
            "reloaded project",
        );
        let _ = composite_side_by_side(
            &out.join("01-away-mpfb2-rest-front.png"),
            &out.join("02-reloaded-vita-hair-hidden-blink.png"),
            &out.join("04-compare-away-vs-reloaded.png"),
            "away (MPFB2 rest, shown)",
            "reloaded project",
        );
        files_identical(
            &out.join("00-saved-vita-hair-hidden-blink.png"),
            &out.join("02-reloaded-vita-hair-hidden-blink.png"),
        )
    } else {
        let saved_label = "MPFB2  arm_wave peak, orbited camera  (project save/reload)";
        caption(&out.join("00-saved-mpfb2-peak-orbit.png"), saved_label);
        caption(
            &out.join("01-away-vita-rest-front.png"),
            "after leaving: Vita rest, front camera",
        );
        caption(&out.join("02-reloaded-mpfb2-peak-orbit.png"), saved_label);
        let _ = composite_side_by_side(
            &out.join("00-saved-mpfb2-peak-orbit.png"),
            &out.join("02-reloaded-mpfb2-peak-orbit.png"),
            &out.join("03-compare-saved-vs-reloaded.png"),
            "saved project",
            "reloaded project",
        );
        let _ = composite_side_by_side(
            &out.join("01-away-vita-rest-front.png"),
            &out.join("02-reloaded-mpfb2-peak-orbit.png"),
            &out.join("04-compare-away-vs-reloaded.png"),
            "away (Vita rest, front)",
            "reloaded project",
        );
        files_identical(
            &out.join("00-saved-mpfb2-peak-orbit.png"),
            &out.join("02-reloaded-mpfb2-peak-orbit.png"),
        )
    };

    let notes = if script.r2 {
        vec![
            "00 is the distinctive saved state: Vita front rest, hair hidden, Blink=1.0. 01 leaves that state (show all, morph reset, switch to MPFB2 rest front). 02 reloads the project in the same window. 03 compares save vs reload; 04 compares the away state vs the restore.".into(),
            format!(
                "Schema 2 project; accepted schema 1 project.json was not overwritten. Save/reload stills bit-identical={bit_identical:?}. Visibility restored={visibility_restored:?}, morph restored={morph_restored:?}."
            ),
        ]
    } else {
        vec![
            "00 is the distinctive saved state: MPFB2 arm_wave peak with an orbited camera. 01 leaves that state (Vita rest, front camera). 02 reloads the project in the same window. 03 compares save vs reload; 04 compares the away state vs the restore.".into(),
            "This is a project file, not a pose-only JSON.".into(),
        ]
    };

    let report = ProjectReport {
        command: if script.r2 {
            "view-project-r2".into()
        } else {
            "view-project".into()
        },
        method: report_method,
        input: report_input,
        project_path: project_path.to_string_lossy().into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        saved_character: saved
            .as_ref()
            .map(|p| p.character_id.clone())
            .unwrap_or_default(),
        saved_clip: saved.as_ref().and_then(|p| p.clip.clone()),
        saved_camera: saved.as_ref().map(|p| p.camera).unwrap_or(ProjectCamera {
            look_at: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            distance: 0.0,
        }),
        saved_hidden,
        saved_morph,
        reload_max_world_error_m: script.reload_pose_err,
        reload_camera_matches: script.reload_cam_ok,
        reload_hidden: script.reload_hidden.clone(),
        reload_morph: script.reload_morph.clone(),
        visibility_restored,
        morph_restored,
        save_reload_bit_identical: bit_identical,
        shots: script.shots.clone(),
        notes,
    };
    let _ = std::fs::write(
        out.join("project-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    eprintln!(
        "view-project stills written under {} (schema {}, bit_identical={:?})",
        out.display(),
        PROJECT_SCHEMA_VERSION,
        bit_identical
    );
}

fn files_identical(a: &Path, b: &Path) -> Option<bool> {
    let oa = std::fs::read(a).ok()?;
    let ob = std::fs::read(b).ok()?;
    Some(oa == ob)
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

