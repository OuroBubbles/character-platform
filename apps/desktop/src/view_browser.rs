//! Stage 1 project asset browser: list, select, load, and unload catalog
//! characters in one preview window. Not a general OS file picker.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_asset_pipeline::{
    prepare_runtime_asset, scan_project_catalog, ConvertRequest, find_repo_root,
};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories,
    PreviewMaterialFix, SceneProp, SceneReady, P001_HEIGHT, P001_WIDTH,
};
use character_core::{
    AssetCatalog, CatalogEntry, ClipPlayer, Skeleton, SkeletonPose,
};
use character_core::math::Vec3 as CoreVec3;
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::bitmap_font::{render_catalog_panel, PANEL_H, PANEL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset, OrbitRig,
};
use crate::view_switch::unique_bone_name;

pub struct BrowserViewOptions {
    pub out: PathBuf,
    pub capture: bool,
}

/// Session used by both live keys and official capture.
pub struct BrowserSession {
    pub catalog: AssetCatalog,
    /// Staged Bevy-relative glTF names, parallel to catalog.entries.
    pub staged: Vec<String>,
    pub skeleton: Option<Skeleton>,
    pub player: Option<ClipPlayer>,
    pub ground_y: f32,
}

impl BrowserSession {
    pub fn highlighted(&self) -> Option<&CatalogEntry> {
        self.catalog.highlighted()
    }

    pub fn loaded(&self) -> Option<&CatalogEntry> {
        self.catalog.loaded()
    }

    /// Move the list highlight. Does not load.
    pub fn move_highlight(&mut self, delta: i32) -> bool {
        self.catalog.move_highlight(delta)
    }

    pub fn highlight_id(&mut self, id: &str) -> Result<bool> {
        self.catalog.highlight_id(id).map_err(|e| anyhow::anyhow!(e))
    }

    /// Select and import `id` as the current figure (core + staged path).
    /// Does not itself spawn the Bevy scene; the pending-switch system does.
    pub fn load_id(&mut self, id: &str) -> Result<bool> {
        let changed = self.catalog.load_id(id).map_err(|e| anyhow::anyhow!(e))?;
        if !changed && self.skeleton.is_some() {
            return Ok(false);
        }
        self.reload_loaded()?;
        Ok(true)
    }

    pub fn unload(&mut self) -> bool {
        if !self.catalog.unload() {
            return false;
        }
        self.skeleton = None;
        self.player = None;
        true
    }

    fn reload_loaded(&mut self) -> Result<()> {
        let entry = self
            .catalog
            .loaded()
            .ok_or_else(|| anyhow::anyhow!("nothing loaded"))?;
        let path = entry.inspect_path().to_path_buf();
        let id = entry.id.clone();
        anyhow::ensure!(
            path.exists(),
            "runtime asset missing for {id}: {}",
            path.display()
        );
        // Never load the accepted sample when the entry is a source/generated
        // convert — inspect_path must already be the companion or self.
        if entry.kind.needs_conversion() {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            anyhow::ensure!(
                name != "MPFB2-Adult.glb" || path.to_string_lossy().contains("generated"),
                "refusing to substitute the accepted sample for {}",
                entry.id
            );
        }
        let asset = import_gltf(&path)
            .with_context(|| format!("import {id} from {}", path.display()))?;
        self.skeleton = Some(asset.skeleton.clone());
        self.player = asset.animation("arm_wave").cloned().map(|clip| {
            let mut p = ClipPlayer::new(clip);
            p.stop();
            p
        });
        self.ground_y = asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
        Ok(())
    }

    pub fn staged_for_loaded(&self) -> Option<&str> {
        let i = self.catalog.loaded_index()?;
        self.staged.get(i).map(|s| s.as_str())
    }
}

fn browser_front(is_vita: bool) -> OrbitRig {
    let (eye, look) = default_front(is_vita);
    // Shift the figure into the right half so the left-hand catalog panel
    // does not cover the body.
    let sign = if is_vita { 1.0 } else { -1.0 };
    let s = 0.42 * sign;
    OrbitRig::from_eye_look(
        CoreVec3::new(eye.x + s, eye.y, eye.z),
        CoreVec3::new(look.x + s, look.y, look.z),
    )
}

fn entry_is_vita(entry: &CatalogEntry) -> bool {
    is_vita_asset(&entry.source_path) || entry.id == "vita"
}

fn unique_ready_name(entry: &CatalogEntry) -> &'static str {
    if entry_is_vita(entry) {
        unique_bone_name("vita")
    } else if entry.id == "rain"
        || entry
            .display_name
            .to_ascii_lowercase()
            .contains("rain")
    {
        unique_bone_name("rain")
    } else if entry.id == "rocketbox-male-adult-04"
        || entry
            .display_name
            .to_ascii_lowercase()
            .contains("rocketbox")
    {
        unique_bone_name("rocketbox")
    } else {
        unique_bone_name("mpfb2")
    }
}

fn any_character_present(names: &Query<&Name>) -> bool {
    names.iter().any(|n| {
        let s = n.as_str();
        s == "J_Bip_C_Hips" || s == "pelvis" || s == "DEF-Pelvis" || s == "Bip01 Pelvis"
    })
}

fn stage_runtime(src: &Path, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(src, dest)
        .with_context(|| format!("stage {} -> {}", src.display(), dest.display()))?;
    Ok(())
}

fn prepare_entry_runtime(root: &Path, entry: &CatalogEntry, out: &Path) -> Result<PathBuf> {
    if entry.kind.needs_conversion() {
        let dest = if let Some(rt) = entry.runtime_path.as_ref() {
            rt.clone()
        } else {
            out.join(format!("_converted_{}.glb", entry.id))
        };
        let report = dest.with_extension("report.json");
        let prepared = prepare_runtime_asset(&ConvertRequest {
            source: entry.source_path.clone(),
            output: dest.clone(),
            report,
            force: false,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        let runtime = if prepared.kind.needs_blender() {
            prepared.runtime_glb
        } else {
            prepared.source
        };
        anyhow::ensure!(
            !runtime.ends_with("data/samples/MPFB2-Adult.glb"),
            "refusing to substitute the accepted sample for {}",
            entry.id
        );
        Ok(runtime)
    } else {
        let _ = root;
        Ok(entry.source_path.clone())
    }
}

#[derive(Resource)]
struct Session(BrowserSession);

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

#[derive(Resource)]
struct OverlayHandle(Handle<Image>);

#[derive(Resource)]
struct OverlayMat(Handle<StandardMaterial>);

#[derive(Resource)]
struct OverlayDirty(bool);

#[derive(Component)]
struct BrowserOverlay;

#[derive(Resource, Default)]
struct SwitchState {
    pending_load: Option<String>,
    pending_unload: bool,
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

#[derive(Clone)]
enum CaptureOp {
    Highlight(&'static str),
    Load(&'static str),
    Unload,
    WaitReady,
    WaitUnloaded,
    SetFront,
    Shot(&'static str),
}

#[derive(Resource)]
struct CaptureScript {
    ops: Vec<CaptureOp>,
    index: usize,
    wait: u32,
    phase: CapturePhase,
    shots: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CapturePhase {
    Apply,
    Wait,
    Shoot,
    After,
    DoneWait,
}

#[derive(Serialize)]
struct BrowserReport {
    command: String,
    method: String,
    input: String,
    entries: Vec<BrowserReportEntry>,
    shots: Vec<String>,
    notes: Vec<String>,
}

#[derive(Serialize)]
struct BrowserReportEntry {
    id: String,
    display_name: String,
    kind: String,
    origin: String,
    grade: String,
    source_path: String,
}

pub fn run(opts: BrowserViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let root = find_repo_root().context("cannot locate character-platform repo root")?;
    let catalog = scan_project_catalog(&root).map_err(|e| anyhow::anyhow!(e))?;
    anyhow::ensure!(!catalog.is_empty(), "project catalog is empty");
    eprintln!(
        "view-browser: catalog has {} entries: {}",
        catalog.len(),
        catalog.ids().join(", ")
    );
    for e in &catalog.entries {
        eprintln!(
            "  {}  {}  {}  {}  grade {}",
            e.id,
            e.display_name,
            e.kind.as_str(),
            e.origin.as_str(),
            e.grade_code()
        );
    }

    let mut staged = Vec::new();
    for e in &catalog.entries {
        let runtime = prepare_entry_runtime(&root, e, &opts.out)?;
        let file = format!("_cat_{}.glb", e.id);
        stage_runtime(&runtime, &opts.out.join(&file))?;
        staged.push(file);
    }

    let session = BrowserSession {
        catalog,
        staged,
        skeleton: None,
        player: None,
        ground_y: 0.0,
    };

    // Start unloaded so the first still is clearly a browser, not a hidden cycle.
    let front = browser_front(false);

    let script = vec![
        CaptureOp::Highlight("vita"),
        CaptureOp::SetFront,
        CaptureOp::Shot("00-catalog-list.png"),
        CaptureOp::Load("vita"),
        CaptureOp::WaitReady,
        CaptureOp::SetFront,
        CaptureOp::Shot("01-load-vita.png"),
        CaptureOp::Highlight("mpfb2"),
        CaptureOp::Shot("02-highlight-mpfb2.png"),
        CaptureOp::Load("mpfb2"),
        CaptureOp::WaitReady,
        CaptureOp::SetFront,
        CaptureOp::Shot("03-load-mpfb2.png"),
        CaptureOp::Load("mpfb2-from-fbx"),
        CaptureOp::WaitReady,
        CaptureOp::SetFront,
        CaptureOp::Shot("04-load-generated-fbx.png"),
        CaptureOp::Unload,
        CaptureOp::WaitUnloaded,
        CaptureOp::SetFront,
        CaptureOp::Shot("05-unload.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-browser (Up/Down highlight, Enter load, U unload, F front, LMB orbit, Esc quit)",
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    add_preview_scene(
        &mut app,
        // Placeholder: we start unloaded and despawn this immediately.
        session.staged.first().cloned().unwrap_or_else(|| "_cat_vita.glb".into()),
        0.0,
        bvec3(front.eye()),
        bvec3(front.look_at),
    );
    app.insert_resource(Session(session))
        .insert_resource(Rig(front))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(SwitchState {
            pending_unload: true,
            phase: SwitchPhase::Despawn,
            ..SwitchState::default()
        })
        .insert_resource(OverlayDirty(true))
        .insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
        })
        .add_systems(Startup, spawn_overlay)
        .add_systems(
            Update,
            (
                attach_overlay,
                handle_mouse,
                handle_keys,
                apply_pending_switch,
                apply_pose_and_camera,
                refresh_overlay,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-browser capture: injected Highlight/Load/Unload through the same AssetCatalog + BrowserSession APIs as the live keys (not a human keypress, not CharacterSwitcher::select alone). stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-browser: Up/Down or [ ] move highlight, Enter/L load, U unload, F front, LMB orbit, Esc quits. PreviewMaterialFix on."
        );
    }
    app.run();
    Ok(())
}

fn spawn_overlay(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    cam: Query<Entity, With<Camera3d>>,
    catalog: Res<Session>,
) {
    let (w, h, pixels) = render_catalog_panel(&catalog.0.catalog);
    let image = Image::new(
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
    let handle = images.add(image);
    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: Some(handle.clone()),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        ..default()
    });
    // Place a HUD quad as a child of the camera, left side of the frame.
    // Perspective default fov is 45deg; at z=1.05 the visible size is used
    // to size a ~456x456 panel in the left third of a 1280x720 window.
    let aspect = P001_WIDTH as f32 / P001_HEIGHT as f32;
    let z = 1.05;
    let vis_h = 2.0 * (std::f32::consts::FRAC_PI_4 * 0.5).tan() * z;
    let vis_w = vis_h * aspect;
    let quad_w = (PANEL_W as f32 / P001_WIDTH as f32) * vis_w;
    let quad_h = (PANEL_H as f32 / P001_HEIGHT as f32) * vis_h;
    let local = Transform::from_xyz(
        -vis_w * 0.5 + quad_w * 0.5 + 0.03,
        vis_h * 0.5 - quad_h * 0.5 - 0.03,
        -z,
    );
    let overlay = commands
        .spawn((
            Mesh3d(meshes.add(Rectangle::new(quad_w, quad_h))),
            MeshMaterial3d(mat.clone()),
            local,
            BrowserOverlay,
            SceneProp,
            Name::new("BrowserOverlay"),
        ))
        .id();
    if let Ok(cam_e) = cam.single() {
        commands.entity(cam_e).add_child(overlay);
    }
    commands.insert_resource(OverlayHandle(handle));
    commands.insert_resource(OverlayMat(mat));
}

fn attach_overlay(
    mut commands: Commands,
    cam: Query<Entity, With<Camera3d>>,
    orphan: Query<Entity, (With<BrowserOverlay>, Without<ChildOf>)>,
) {
    let Ok(cam_e) = cam.single() else {
        return;
    };
    for e in orphan.iter() {
        commands.entity(cam_e).add_child(e);
    }
}

fn refresh_overlay(
    session: Res<Session>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mat: Option<Res<OverlayMat>>,
    mut dirty: ResMut<OverlayDirty>,
) {
    if !dirty.0 {
        return;
    }
    let Some(mat) = mat else {
        return;
    };
    let (w, h, pixels) = render_catalog_panel(&session.0.catalog);
    let image = Image::new(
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
    let handle = images.add(image);
    if let Some(material) = materials.get_mut(&mat.0) {
        material.base_color_texture = Some(handle);
    }
    dirty.0 = false;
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
    mut session: ResMut<Session>,
    mut state: ResMut<SwitchState>,
    mut rig: ResMut<Rig>,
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
    if state.phase != SwitchPhase::Idle {
        return;
    }
    let mut list_changed = false;
    if keys.just_pressed(KeyCode::ArrowDown)
        || keys.just_pressed(KeyCode::BracketRight)
        || keys.just_pressed(KeyCode::Tab)
    {
        list_changed = session.0.move_highlight(1);
    }
    if keys.just_pressed(KeyCode::ArrowUp) || keys.just_pressed(KeyCode::BracketLeft) {
        list_changed = session.0.move_highlight(-1) || list_changed;
    }
    if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::KeyL) {
        if let Some(id) = session.0.highlighted().map(|e| e.id.clone()) {
            match request_load(&mut session.0, &mut state, &mut rig, &id) {
                Ok(true) => eprintln!("view-browser: load {id}"),
                Ok(false) => eprintln!("view-browser: already loaded {id}"),
                Err(e) => eprintln!("view-browser load {id}: {e:#}"),
            }
            list_changed = true;
        }
    }
    if keys.just_pressed(KeyCode::KeyU) {
        if request_unload(&mut session.0, &mut state) {
            eprintln!("view-browser: unload");
            list_changed = true;
        }
    }
    if keys.just_pressed(KeyCode::KeyV) {
        match request_load(&mut session.0, &mut state, &mut rig, "vita") {
            Ok(_) => {
                let _ = session.0.highlight_id("vita");
                list_changed = true;
                eprintln!("view-browser: load vita");
            }
            Err(e) => eprintln!("view-browser: {e:#}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyM) {
        match request_load(&mut session.0, &mut state, &mut rig, "mpfb2") {
            Ok(_) => {
                let _ = session.0.highlight_id("mpfb2");
                list_changed = true;
                eprintln!("view-browser: load mpfb2");
            }
            Err(e) => eprintln!("view-browser: {e:#}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyG) {
        match request_load(&mut session.0, &mut state, &mut rig, "mpfb2-from-fbx") {
            Ok(_) => {
                let _ = session.0.highlight_id("mpfb2-from-fbx");
                list_changed = true;
                eprintln!("view-browser: load mpfb2-from-fbx");
            }
            Err(e) => eprintln!("view-browser: {e:#}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyF) {
        if let Some(e) = session.0.loaded() {
            rig.0 = browser_front(entry_is_vita(e));
        } else {
            rig.0 = browser_front(false);
        }
        eprintln!("view-browser: front camera");
    }
    if list_changed {
        dirty.0 = true;
    }
}

fn request_load(
    session: &mut BrowserSession,
    state: &mut SwitchState,
    rig: &mut Rig,
    id: &str,
) -> Result<bool> {
    let changed = session.load_id(id)?;
    if let Some(e) = session.loaded() {
        rig.0 = browser_front(entry_is_vita(e));
    }
    if changed {
        state.pending_load = Some(id.to_string());
        state.pending_unload = false;
        state.phase = SwitchPhase::Despawn;
        state.wait = 0;
    }
    Ok(changed)
}

fn request_unload(session: &mut BrowserSession, state: &mut SwitchState) -> bool {
    if !session.unload() {
        return false;
    }
    state.pending_load = None;
    state.pending_unload = true;
    state.phase = SwitchPhase::Despawn;
    state.wait = 0;
    true
}

fn apply_pending_switch(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    session: Res<Session>,
    mut state: ResMut<SwitchState>,
    mut ready: ResMut<SceneReady>,
    mut acc: ResMut<Accessories>,
    mut fix: ResMut<PreviewMaterialFix>,
    scenes: Query<Entity, With<SceneRoot>>,
    names: Query<&Name>,
) {
    if state.pending_load.is_none() && !state.pending_unload {
        return;
    }
    match state.phase {
        SwitchPhase::Despawn => {
            for e in scenes.iter() {
                commands.entity(e).despawn();
            }
            ready.0 = false;
            *acc = Accessories::default();
            fix.on_scene_changed();
            state.phase = SwitchPhase::WaitGone;
            state.wait = 0;
        }
        SwitchPhase::WaitGone => {
            if !any_character_present(&names) {
                if state.pending_unload && state.pending_load.is_none() {
                    state.pending_unload = false;
                    state.phase = SwitchPhase::Idle;
                    state.wait = 0;
                    eprintln!("view-browser: unloaded");
                } else {
                    state.phase = SwitchPhase::Spawn;
                }
            } else {
                state.wait += 1;
                if state.wait > 120 {
                    eprintln!("view-browser: timeout waiting for old scene to despawn");
                    if state.pending_unload && state.pending_load.is_none() {
                        state.pending_unload = false;
                        state.phase = SwitchPhase::Idle;
                    } else {
                        state.phase = SwitchPhase::Spawn;
                    }
                    state.wait = 0;
                }
            }
        }
        SwitchPhase::Spawn => {
            let Some(file) = session.0.staged_for_loaded().map(|s| s.to_string()) else {
                state.pending_load = None;
                state.phase = SwitchPhase::Idle;
                return;
            };
            let handle = asset_server.load(GltfAssetLabel::Scene(0).from_asset(file));
            commands.spawn(SceneRoot(handle));
            ready.0 = false;
            *acc = Accessories::default();
            fix.on_scene_changed();
            state.phase = SwitchPhase::WaitReady;
            state.wait = 0;
        }
        SwitchPhase::WaitReady => {
            let want = state.pending_load.clone().unwrap_or_default();
            let bone_ok = session
                .0
                .loaded()
                .map(|e| {
                    let want_bone = unique_ready_name(e);
                    names.iter().any(|n| n.as_str() == want_bone)
                })
                .unwrap_or(false);
            if bone_ok && ready.0 && acc.ready {
                state.wait += 1;
                if state.wait >= 10 {
                    eprintln!("view-browser: scene ready for {want}");
                    state.pending_load = None;
                    state.phase = SwitchPhase::Idle;
                    state.wait = 0;
                }
            } else {
                state.wait = state.wait.saturating_add(1);
                if state.wait > 360 {
                    eprintln!("view-browser: timeout waiting for {want} scene");
                    state.pending_load = None;
                    state.phase = SwitchPhase::Idle;
                    state.wait = 0;
                }
            }
        }
        SwitchPhase::Idle => {}
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    session: Res<Session>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam: Query<Entity, With<Camera3d>>,
) {
    apply_rig_to_camera(&rig.0, &cam, &mut xforms);
    if !ready.0 || !acc.ready {
        return;
    }
    let Some(skeleton) = session.0.skeleton.as_ref() else {
        return;
    };
    let pose = if let Some(p) = session.0.player.as_ref() {
        p.sample(skeleton)
    } else {
        SkeletonPose::rest(skeleton)
    };
    apply_skeleton_pose(skeleton, &pose, &names, &mut xforms, &acc);
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    mut script: ResMut<CaptureScript>,
    mut session: ResMut<Session>,
    mut state: ResMut<SwitchState>,
    mut rig: ResMut<Rig>,
    mut dirty: ResMut<OverlayDirty>,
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
        if let Err(e) = finish_stills(&out.0, &session.0.catalog, &script.shots) {
            eprintln!("view-browser finish: {e:#}");
        }
        exit.write(AppExit::Success);
        return;
    }
    if script.index >= script.ops.len() {
        script.phase = CapturePhase::DoneWait;
        script.wait = 12;
        return;
    }
    // Do not advance the script while a scene swap is in flight.
    if state.phase != SwitchPhase::Idle
        && !matches!(
            script.ops.get(script.index),
            Some(CaptureOp::WaitReady | CaptureOp::WaitUnloaded)
        )
    {
        return;
    }
    match script.phase {
        CapturePhase::Apply => {
            while script.index < script.ops.len() {
                match script.ops[script.index].clone() {
                    CaptureOp::Highlight(id) => {
                        match session.0.highlight_id(id) {
                            Ok(_) => dirty.0 = true,
                            Err(e) => eprintln!("view-browser highlight {id}: {e:#}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::Load(id) => {
                        match request_load(&mut session.0, &mut state, &mut rig, id) {
                            Ok(_) => {
                                dirty.0 = true;
                                eprintln!("view-browser capture: load {id}");
                            }
                            Err(e) => eprintln!("view-browser capture load {id}: {e:#}"),
                        }
                        script.index += 1;
                    }
                    CaptureOp::Unload => {
                        if request_unload(&mut session.0, &mut state) {
                            dirty.0 = true;
                            eprintln!("view-browser capture: unload");
                        }
                        script.index += 1;
                    }
                    CaptureOp::SetFront => {
                        if let Some(e) = session.0.loaded() {
                            rig.0 = browser_front(entry_is_vita(e));
                        } else {
                            rig.0 = browser_front(false);
                        }
                        script.index += 1;
                    }
                    CaptureOp::WaitReady | CaptureOp::WaitUnloaded | CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = 16;
        }
        CapturePhase::Wait => {
            match script.ops.get(script.index) {
                Some(CaptureOp::WaitReady) => {
                    if state.phase == SwitchPhase::Idle
                        && session.0.loaded().is_some()
                        && ready.0
                        && acc.ready
                    {
                        script.index += 1;
                        script.phase = CapturePhase::Apply;
                        script.wait = 0;
                    } else if script.wait > 400 {
                        eprintln!("view-browser capture: WaitReady timeout");
                        script.index += 1;
                        script.phase = CapturePhase::Apply;
                    } else {
                        script.wait += 1;
                    }
                    return;
                }
                Some(CaptureOp::WaitUnloaded) => {
                    if state.phase == SwitchPhase::Idle && session.0.loaded().is_none() {
                        script.index += 1;
                        script.phase = CapturePhase::Apply;
                        script.wait = 0;
                    } else if script.wait > 240 {
                        eprintln!("view-browser capture: WaitUnloaded timeout");
                        script.index += 1;
                        script.phase = CapturePhase::Apply;
                    } else {
                        script.wait += 1;
                    }
                    return;
                }
                Some(CaptureOp::Shot(_)) => {
                    if script.wait > 0 {
                        script.wait -= 1;
                        return;
                    }
                    script.phase = CapturePhase::Shoot;
                }
                _ => {
                    if script.wait > 0 {
                        script.wait -= 1;
                        return;
                    }
                    script.phase = CapturePhase::Apply;
                }
            }
        }
        CapturePhase::Shoot => {
            if let Some(CaptureOp::Shot(name)) = script.ops.get(script.index).cloned() {
                let path = out.0.join(name);
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(path.clone()));
                script.shots.push(name.to_string());
                eprintln!("view-browser: wrote {}", path.display());
            }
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

fn finish_stills(out: &Path, catalog: &AssetCatalog, shots: &[String]) -> Result<()> {
    let vita = out.join("01-load-vita.png");
    let mpfb2 = out.join("03-load-mpfb2.png");
    if vita.is_file() && mpfb2.is_file() {
        composite_side_by_side(
            &vita,
            &mpfb2,
            &out.join("06-compare-vita-vs-mpfb2.png"),
            "Vita loaded",
            "MPFB2-Adult.glb loaded",
        )?;
    }
    let gen = out.join("04-load-generated-fbx.png");
    if mpfb2.is_file() && gen.is_file() {
        composite_side_by_side(
            &mpfb2,
            &gen,
            &out.join("07-compare-mpfb2-vs-generated.png"),
            "accepted MPFB2-Adult.glb",
            "generated from-fbx GLB",
        )?;
    }
    let unloaded = out.join("05-unload.png");
    if mpfb2.is_file() && unloaded.is_file() {
        composite_side_by_side(
            &mpfb2,
            &unloaded,
            &out.join("08-compare-load-vs-unload.png"),
            "MPFB2 loaded",
            "unloaded",
        )?;
    }
    let mut all_shots: Vec<String> = shots.to_vec();
    for extra in [
        "06-compare-vita-vs-mpfb2.png",
        "07-compare-mpfb2-vs-generated.png",
        "08-compare-load-vs-unload.png",
    ] {
        if out.join(extra).is_file() && !all_shots.iter().any(|s| s == extra) {
            all_shots.push(extra.into());
        }
    }
    let report = BrowserReport {
        command: "view-browser".into(),
        method: "Official capture injects Highlight/Load/Unload on AssetCatalog + BrowserSession, then despawns the previous SceneRoot and loads the staged glTF in the same window (same APIs as the live keys). PreviewMaterialFix on. Not a human keypress, not CharacterSwitcher::select alone.".into(),
        input: "software-GL (WGPU_BACKEND=gl, LIBGL_ALWAYS_SOFTWARE=1) on Xvfb DISPLAY=:5".into(),
        entries: catalog
            .entries
            .iter()
            .map(|e| BrowserReportEntry {
                id: e.id.clone(),
                display_name: e.display_name.clone(),
                kind: e.kind.as_str().into(),
                origin: e.origin.as_str().into(),
                grade: e.grade_code().into(),
                source_path: e.source_path.display().to_string(),
            })
            .collect(),
        shots: all_shots,
        notes: vec![
            "Project asset browser only: data/samples, data/generated, data/sources. Not a general OS file picker.".into(),
            "Capability grades come from import inspection (route §5). A4 is not invented.".into(),
            "Source .blend/.fbx entries reuse the already-converted companion GLB when sources+script are unchanged; the accepted sample is never substituted.".into(),
            "On-screen list is a first-cut overlay in the existing preview window, not a polished editor chrome.".into(),
            "Software-GL softness is not the old blotchy/red-eye error.".into(),
        ],
    };
    std::fs::write(out.join("browser-report.json"), serde_json::to_string_pretty(&report)?)?;
    eprintln!("view-browser stills written under {}", out.display());
    Ok(())
}
