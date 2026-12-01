//! Stage 1 live character switch: Vita and MPFB2 in the same live window.
//! One character at a time. Not a physics window and not a file-system browser.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories, SceneReady,
    P001_HEIGHT, P001_WIDTH,
};
use character_core::{ClipPlayer, Skeleton, SkeletonPose, ARM_WAVE_PEAK};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, OrbitRig,
};

pub struct SwitchViewOptions {
    pub out: PathBuf,
    pub capture: bool,
}

#[derive(Clone, Debug)]
pub struct CatalogEntry {
    pub id: String,
    pub display_name: String,
    pub source_path: PathBuf,
    pub staged_gltf: String,
    pub is_vita: bool,
}

/// In-window switcher used by both the live keys and official capture.
pub struct CharacterSwitcher {
    pub entries: Vec<CatalogEntry>,
    pub index: usize,
    pub skeleton: Skeleton,
    pub player: ClipPlayer,
}

impl CharacterSwitcher {
    pub fn current(&self) -> &CatalogEntry {
        &self.entries[self.index]
    }

    pub fn select(&mut self, id: &str) -> Result<bool> {
        let Some(i) = self
            .entries
            .iter()
            .position(|e| e.id == id || e.display_name.eq_ignore_ascii_case(id))
        else {
            anyhow::bail!(
                "unknown character '{id}' (have {})",
                self.entries
                    .iter()
                    .map(|e| e.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        };
        if i == self.index {
            return Ok(false);
        }
        self.index = i;
        self.reload_current()?;
        Ok(true)
    }

    pub fn cycle(&mut self, dir: i32) -> Result<bool> {
        let n = self.entries.len() as i32;
        if n == 0 {
            anyhow::bail!("empty character catalog");
        }
        let next = (self.index as i32 + dir).rem_euclid(n) as usize;
        if next == self.index {
            return Ok(false);
        }
        self.index = next;
        self.reload_current()?;
        Ok(true)
    }

    fn reload_current(&mut self) -> Result<()> {
        let entry = self.current();
        let path = entry.source_path.clone();
        let id = entry.id.clone();
        let asset = import_gltf(&path)
            .with_context(|| format!("import {id} from {}", path.display()))?;
        let clip = asset
            .animation("arm_wave")
            .cloned()
            .with_context(|| format!("{id} has no arm_wave clip"))?;
        self.skeleton = asset.skeleton;
        self.player = ClipPlayer::new(clip);
        self.player.stop();
        Ok(())
    }
}

pub(crate) fn default_vita_path() -> PathBuf {
    let candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/Vita.vrm"),
        PathBuf::from("data/samples/Vita.vrm"),
    ];
    for c in candidates {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/samples/Vita.vrm")
}

pub(crate) fn default_mpfb2_path() -> PathBuf {
    let candidates = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/MPFB2-Adult.glb"),
        PathBuf::from("data/samples/MPFB2-Adult.glb"),
    ];
    for c in candidates {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/samples/MPFB2-Adult.glb")
}

pub(crate) fn unique_bone_name(id: &str) -> &'static str {
    match id {
        "vita" => "J_Bip_C_Hips",
        "mpfb2" => "pelvis",
        "rain" => "DEF-Pelvis",
        "rocketbox" | "rocketbox-male-adult-04" => "Bip01 Pelvis",
        _ => "",
    }
}

pub(crate) fn scene_is(id: &str, names: &Query<&Name>) -> bool {
    let want = unique_bone_name(id);
    if want.is_empty() {
        return false;
    }
    let has_want = names.iter().any(|n| n.as_str() == want);
    let has_other = match id {
        "vita" => names.iter().any(|n| n.as_str() == "pelvis"),
        "mpfb2" => names.iter().any(|n| n.as_str() == "J_Bip_C_Hips"),
        _ => false,
    };
    has_want && !has_other
}

pub(crate) fn front_rig_for(is_vita: bool) -> OrbitRig {
    let (eye, look) = default_front(is_vita);
    OrbitRig::from_eye_look(eye, look)
}

pub(crate) fn hand_y(skeleton: &Skeleton, pose: &SkeletonPose) -> Option<f32> {
    skeleton
        .find_by_name("hand_l")
        .map(|h| pose.worlds[h.id.index()].translation.y)
}

#[derive(Resource)]
struct Session(CharacterSwitcher);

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
struct CaptureEnabled(bool);

/// Scene swap driven by the same select/cycle API as the keys.
#[derive(Resource, Default)]
struct SwitchState {
    /// Desired catalog id whose Bevy scene is not yet showing.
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

#[derive(Clone, Copy)]
enum CaptureOp {
    Select(&'static str),
    WaitReady,
    Stop,
    PlayUntil(f32),
    Pause,
    SetRigFront,
    Orbit { dyaw: f32, dpitch: f32 },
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
    character: String,
    time: f32,
    eye: [f32; 3],
    look_at: [f32; 3],
    hand_l_y: f32,
}

#[derive(Serialize)]
struct SwitchReport {
    command: String,
    method: String,
    input: String,
    characters: Vec<String>,
    vita_hand_rest_y: f32,
    vita_hand_peak_y: f32,
    vita_hand_peak_dy_m: f32,
    mpfb2_hand_rest_y: f32,
    mpfb2_hand_peak_y: f32,
    mpfb2_hand_peak_dy_m: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: SwitchViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let vita_src = default_vita_path()
        .canonicalize()
        .unwrap_or_else(|_| default_vita_path());
    let mpfb2_src = default_mpfb2_path()
        .canonicalize()
        .unwrap_or_else(|_| default_mpfb2_path());
    anyhow::ensure!(vita_src.exists(), "Vita sample missing: {}", vita_src.display());
    anyhow::ensure!(
        mpfb2_src.exists(),
        "MPFB2 sample missing: {}",
        mpfb2_src.display()
    );

    // Stage both CC0 files into the same Bevy asset dir so a switch can
    // load the other glTF without a second app or a second --asset run.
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
    let vita_clip = vita_asset
        .animation("arm_wave")
        .cloned()
        .context("Vita has no arm_wave")?;
    let mut switcher = CharacterSwitcher {
        entries,
        index: 0,
        skeleton: vita_asset.skeleton,
        player: ClipPlayer::new(vita_clip),
    };
    switcher.player.stop();

    // Peak-raise sanity for both characters up front (core sample, not a still).
    let (vita_rest_y, vita_peak_y) = measure_hands(&vita_src)?;
    let (mpfb2_rest_y, mpfb2_peak_y) = measure_hands(&mpfb2_src)?;
    eprintln!(
        "view-switch: Vita hand y rest {:.3} peak {:.3} (dy {:.1} cm); MPFB2 rest {:.3} peak {:.3} (dy {:.1} cm)",
        vita_rest_y,
        vita_peak_y,
        (vita_peak_y - vita_rest_y) * 100.0,
        mpfb2_rest_y,
        mpfb2_peak_y,
        (mpfb2_peak_y - mpfb2_rest_y) * 100.0
    );
    if vita_peak_y - vita_rest_y < 0.15 {
        anyhow::bail!("Vita arm_wave peak is a half-raise (dy {:.3} m)", vita_peak_y - vita_rest_y);
    }
    if mpfb2_peak_y - mpfb2_rest_y < 0.20 {
        anyhow::bail!(
            "MPFB2 arm_wave peak is a half-raise (dy {:.3} m)",
            mpfb2_peak_y - mpfb2_rest_y
        );
    }

    let front = front_rig_for(true);
    let ground_y = vita_asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);

    let script = vec![
        CaptureOp::Select("vita"),
        CaptureOp::WaitReady,
        CaptureOp::Stop,
        CaptureOp::SetRigFront,
        CaptureOp::Shot("00-vita-rest-front.png"),
        CaptureOp::PlayUntil(ARM_WAVE_PEAK),
        CaptureOp::Pause,
        CaptureOp::Shot("01-vita-peak-front.png"),
        CaptureOp::Select("mpfb2"),
        CaptureOp::WaitReady,
        CaptureOp::Stop,
        CaptureOp::SetRigFront,
        CaptureOp::Shot("02-mpfb2-rest-front.png"),
        CaptureOp::PlayUntil(ARM_WAVE_PEAK),
        CaptureOp::Pause,
        CaptureOp::Shot("03-mpfb2-peak-front.png"),
        CaptureOp::Orbit {
            dyaw: 55.0_f32.to_radians(),
            dpitch: 0.0,
        },
        CaptureOp::Shot("04-mpfb2-peak-orbit.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-switch ([ ] / Tab cycle, V Vita, M MPFB2, Space play, 0 rest, 2 peak, LMB orbit, Esc quit)",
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
    app.insert_resource(Session(switcher))
        .insert_resource(Rig(front))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(SwitchState::default())
        .insert_resource(HandStats {
            vita_rest_y,
            vita_peak_y,
            mpfb2_rest_y,
            mpfb2_peak_y,
        })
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
                apply_pending_switch,
                tick_player,
                apply_pose_and_camera,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-switch capture: injected Select/WaitReady/Play/tick/Pause/Orbit through the same CharacterSwitcher, ClipPlayer, and OrbitRig as the live keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-switch: [ ] or Tab cycles Vita/MPFB2, V/M jump by name, Space play/pause, 0 rest, 2 peak, LMB orbit, RMB pan, Esc quits."
        );
    }
    app.run();
    Ok(())
}

#[derive(Resource, Clone, Copy)]
struct HandStats {
    vita_rest_y: f32,
    vita_peak_y: f32,
    mpfb2_rest_y: f32,
    mpfb2_peak_y: f32,
}

fn measure_hands(path: &Path) -> Result<(f32, f32)> {
    let asset = import_gltf(path)?;
    let rest = SkeletonPose::rest(&asset.skeleton);
    let mut player = ClipPlayer::new(
        asset
            .animation("arm_wave")
            .cloned()
            .context("missing arm_wave")?,
    );
    player.seek_mark("peak");
    let peak = player.sample(&asset.skeleton);
    let rest_y = hand_y(&asset.skeleton, &rest).context("no hand_l")?;
    let peak_y = hand_y(&asset.skeleton, &peak).context("no hand_l")?;
    Ok((rest_y, peak_y))
}

fn request_switch(session: &mut CharacterSwitcher, state: &mut SwitchState, id: &str) -> Result<()> {
    match session.select(id) {
        Ok(false) => Ok(()),
        Ok(true) => {
            state.pending = Some(session.current().id.clone());
            state.phase = SwitchPhase::Despawn;
            state.wait = 0;
            eprintln!(
                "view-switch: selected {} ({})",
                session.current().id,
                session.current().source_path.display()
            );
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn handle_keys(
    capture: Res<CaptureEnabled>,
    keys: Res<ButtonInput<KeyCode>>,
    mut session: ResMut<Session>,
    mut state: ResMut<SwitchState>,
    mut rig: ResMut<Rig>,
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
    let cycle = keys.just_pressed(KeyCode::Tab)
        || keys.just_pressed(KeyCode::BracketRight)
        || keys.just_pressed(KeyCode::BracketLeft);
    if cycle {
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        match session.0.cycle(dir) {
            Ok(true) => {
                state.pending = Some(session.0.current().id.clone());
                state.phase = SwitchPhase::Despawn;
                rig.0 = front_rig_for(session.0.current().is_vita);
                eprintln!("view-switch: cycled to {}", session.0.current().id);
            }
            Ok(false) => {}
            Err(e) => eprintln!("view-switch cycle: {e:#}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyV) {
        if let Err(e) = request_switch(&mut session.0, &mut state, "vita") {
            eprintln!("view-switch: {e:#}");
        } else if state.phase == SwitchPhase::Despawn {
            rig.0 = front_rig_for(true);
        }
    }
    if keys.just_pressed(KeyCode::KeyM) {
        if let Err(e) = request_switch(&mut session.0, &mut state, "mpfb2") {
            eprintln!("view-switch: {e:#}");
        } else if state.phase == SwitchPhase::Despawn {
            rig.0 = front_rig_for(false);
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        session.0.player.toggle();
        eprintln!(
            "view-switch: {} {} at t={:.3}s",
            session.0.current().id,
            if session.0.player.playing { "play" } else { "pause" },
            session.0.player.time
        );
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        session.0.player.stop();
        eprintln!("view-switch: {} rest", session.0.current().id);
    }
    if keys.just_pressed(KeyCode::Digit2) || keys.just_pressed(KeyCode::KeyP) {
        session.0.player.seek_mark("peak");
        session.0.player.pause();
        eprintln!(
            "view-switch: {} peak t={:.3}s",
            session.0.current().id,
            session.0.player.time
        );
    }
    if keys.just_pressed(KeyCode::Digit1) {
        session.0.player.seek_mark("mid");
        session.0.player.pause();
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
            // Commands from Despawn apply at end of frame; wait until both
            // characters' unique bone names are gone.
            let vita_present = names.iter().any(|n| n.as_str() == "J_Bip_C_Hips");
            let mpfb2_present = names.iter().any(|n| n.as_str() == "pelvis");
            if !vita_present && !mpfb2_present {
                state.phase = SwitchPhase::Spawn;
            } else {
                state.wait += 1;
                if state.wait > 120 {
                    eprintln!("view-switch: timeout waiting for old scene to despawn");
                    state.phase = SwitchPhase::Spawn;
                }
            }
        }
        SwitchPhase::Spawn => {
            let file = session.0.current().staged_gltf.clone();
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
                // A few extra frames so GPU skinning and accessories settle.
                if state.wait >= 8 {
                    state.pending = None;
                    state.phase = SwitchPhase::Idle;
                    state.wait = 0;
                    eprintln!("view-switch: scene ready for {want}");
                }
            } else {
                state.wait = state.wait.saturating_add(1);
                if state.wait > 300 {
                    eprintln!("view-switch: timeout waiting for {want} scene");
                    state.pending = None;
                    state.phase = SwitchPhase::Idle;
                    state.wait = 0;
                }
            }
        }
        SwitchPhase::Idle => {}
    }
}

fn tick_player(
    time: Res<Time>,
    capture: Res<CaptureEnabled>,
    state: Res<SwitchState>,
    mut session: ResMut<Session>,
) {
    if capture.0 || state.phase != SwitchPhase::Idle {
        return;
    }
    session.0.player.tick(time.delta_secs());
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
    let pose = session.0.player.sample(&session.0.skeleton);
    apply_skeleton_pose(&session.0.skeleton, &pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    names: Query<&Name>,
    out: Res<OutDir>,
    hands: Res<HandStats>,
    mut script: ResMut<CaptureScript>,
    mut session: ResMut<Session>,
    mut switch: ResMut<SwitchState>,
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
        finalize(&out.0, &hands, &script);
        exit.write(AppExit::Success);
        return;
    }
    if script.index >= script.ops.len() {
        script.phase = CapturePhase::DoneWait;
        script.wait = 12;
        return;
    }
    // Don't advance the script while a switch is in flight, except WaitReady.
    let switching = switch.phase != SwitchPhase::Idle || switch.pending.is_some();
    match script.phase {
        CapturePhase::Apply => {
            while script.index < script.ops.len() {
                match script.ops[script.index] {
                    CaptureOp::Select(id) => {
                        match request_switch(&mut session.0, &mut switch, id) {
                            Ok(()) => {
                                rig.0 = front_rig_for(session.0.current().is_vita);
                            }
                            Err(e) => eprintln!("view-switch select {id}: {e:#}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::WaitReady => {
                        if switching
                            || !ready.0
                            || !acc.ready
                            || !scene_is(session.0.current().id.as_str(), &names)
                        {
                            return;
                        }
                        script.index += 1;
                    }
                    CaptureOp::Stop => {
                        session.0.player.stop();
                        script.index += 1;
                    }
                    CaptureOp::Pause => {
                        session.0.player.pause();
                        script.index += 1;
                    }
                    CaptureOp::PlayUntil(t) => {
                        let dt = 1.0 / 120.0;
                        let mut guard = 0;
                        session.0.player.play();
                        while session.0.player.time + 1e-4 < t && guard < 10_000 {
                            session.0.player.tick(dt);
                            guard += 1;
                        }
                        session.0.player.seek(t);
                        session.0.player.pause();
                        eprintln!(
                            "view-switch: {} play-until t={t:.3}s ({} ticks)",
                            session.0.current().id,
                            guard
                        );
                        script.index += 1;
                    }
                    CaptureOp::SetRigFront => {
                        rig.0 = front_rig_for(session.0.current().is_vita);
                        script.index += 1;
                    }
                    CaptureOp::Orbit { dyaw, dpitch } => {
                        rig.0.orbit(dyaw, dpitch);
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() { 18 } else { 8 };
        }
        CapturePhase::Wait => {
            if switching || !ready.0 || !acc.ready {
                return;
            }
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.phase = CapturePhase::Shoot;
        }
        CapturePhase::Shoot => {
            if switching || !ready.0 || !acc.ready {
                return;
            }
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
            let pose = session.0.player.sample(&session.0.skeleton);
            let hy = hand_y(&session.0.skeleton, &pose).unwrap_or(0.0);
            script.shots.push(CapturedShot {
                name: name.to_string(),
                character: session.0.current().id.clone(),
                time: session.0.player.time,
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                hand_l_y: hy,
            });
            eprintln!(
                "view-switch shot {name} char={} t={:.3}s hand_l_y={hy:.3}",
                session.0.current().id,
                session.0.player.time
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

fn finalize(out: &Path, hands: &HandStats, script: &CaptureScript) {
    let report = SwitchReport {
        command: "view-switch".into(),
        method: "One live Bevy window on the existing preview path. A CharacterSwitcher catalog holds the two CC0 samples (Vita, MPFB2). select/cycle re-imports the core skeleton and a new ClipPlayer, then despawns the previous SceneRoot and loads the other staged glTF in the same window. Poses are Bevy-free SkeletonPose samples. No Rapier, no PD, no L3, no second app, no file-system browser.".into(),
        input: "Official stills are injected Select/WaitReady/Play/tick/Pause/Orbit through the same CharacterSwitcher, ClipPlayer, and OrbitRig as the live keys, not a human keypress (Xvfb). Without --capture: [ ] or Tab cycles, V/M jump by name, Space play/pause, 0 rest, 2 peak, LMB orbit, RMB pan.".into(),
        characters: vec!["vita (Vita.vrm)".into(), "mpfb2 (MPFB2-Adult.glb)".into()],
        vita_hand_rest_y: hands.vita_rest_y,
        vita_hand_peak_y: hands.vita_peak_y,
        vita_hand_peak_dy_m: hands.vita_peak_y - hands.vita_rest_y,
        mpfb2_hand_rest_y: hands.mpfb2_rest_y,
        mpfb2_hand_peak_y: hands.mpfb2_peak_y,
        mpfb2_hand_peak_dy_m: hands.mpfb2_peak_y - hands.mpfb2_rest_y,
        shots: script.shots.clone(),
        notes: vec![
            "00/01 Vita rest and arm_wave peak in the live window. Then Select(mpfb2) swaps the mesh/skeleton/clip in the same window. 02/03 MPFB2 rest and peak; 04 MPFB2 peak after orbit. 05/06 compare the two characters.".into(),
            "This is one character at a time, switched, not multi-character staging.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("switch-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(&out.join("00-vita-rest-front.png"), "Vita  rest  t=0.00s");
    caption(
        &out.join("01-vita-peak-front.png"),
        &format!("Vita  arm_wave peak  t={:.2}s", ARM_WAVE_PEAK),
    );
    caption(&out.join("02-mpfb2-rest-front.png"), "MPFB2  rest  t=0.00s");
    caption(
        &out.join("03-mpfb2-peak-front.png"),
        &format!("MPFB2  arm_wave peak  t={:.2}s", ARM_WAVE_PEAK),
    );
    caption(
        &out.join("04-mpfb2-peak-orbit.png"),
        &format!("MPFB2  arm_wave peak  t={:.2}s, after orbit", ARM_WAVE_PEAK),
    );
    let _ = composite_side_by_side(
        &out.join("00-vita-rest-front.png"),
        &out.join("02-mpfb2-rest-front.png"),
        &out.join("05-compare-vita-vs-mpfb2-rest.png"),
        "Vita rest",
        "MPFB2 rest",
    );
    let _ = composite_side_by_side(
        &out.join("01-vita-peak-front.png"),
        &out.join("03-mpfb2-peak-front.png"),
        &out.join("06-compare-vita-vs-mpfb2-peak.png"),
        "Vita peak",
        "MPFB2 peak",
    );
    eprintln!("view-switch stills written under {}", out.display());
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
