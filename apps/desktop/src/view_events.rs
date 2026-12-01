//! Stage 5 first-cut interaction events: named markers on the accepted
//! `arm_wave` timeline. Crossing a marker (play or seek/scrub past it)
//! fires a visible event — a lighting preset change plus a colored cue
//! banner and a lit marker on the time bar. Official capture injects the
//! same EventedTimeline::seek_mark / reset APIs as the live keys.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use bevy::window::PrimaryWindow;
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories,
    PreviewMaterialFix, SceneProp, SceneReady, P001_HEIGHT, P001_WIDTH,
};
use character_core::{
    event_lighting, EventedTimeline, SceneLighting, Skeleton, ARM_WAVE_MID, ARM_WAVE_PEAK,
};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::bitmap_font::{blit_text, fill_rect, FONT_CELL_H, FONT_CELL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};

pub struct EventsViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub clip: String,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct Session(EventedTimeline);

#[derive(Resource)]
struct Lights(SceneLighting);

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
struct ClipName(String);

#[derive(Resource, Clone, Copy)]
struct HandStats {
    rest_y: f32,
    mid_y: f32,
    peak_y: f32,
}

#[derive(Component)]
struct OverlayQuad;

#[derive(Component)]
struct OverlayMat(Handle<StandardMaterial>);

#[derive(Clone, Copy)]
enum CaptureOp {
    /// Seek a named mark (and fire any crossed events) — same API as 0/M/P.
    SeekMark(&'static str),
    Reset,
    SetRigFront,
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
    time: f32,
    mark: String,
    fired: Vec<String>,
    last_event: String,
    lighting: String,
    eye: [f32; 3],
    look_at: [f32; 3],
    hand_l_y: f32,
}

#[derive(Serialize)]
struct EventsReport {
    command: String,
    asset: String,
    clip: String,
    duration: f32,
    method: String,
    input: String,
    semantics: String,
    hand_rest_y: f32,
    hand_mid_y: f32,
    hand_peak_y: f32,
    hand_peak_dy_m: f32,
    mid_time: f32,
    peak_time: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: EventsViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-events: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
    let clip = asset
        .animation(&opts.clip)
        .cloned()
        .with_context(|| format!("no clip named '{}' on {}", opts.clip, asset_path.display()))?;
    let skeleton = asset.skeleton;
    let duration = clip.duration;
    let mut session = EventedTimeline::from_clip(clip);

    let hand = skeleton
        .find_by_name("hand_l")
        .context("character has no hand_l")?;
    session.reset();
    let hand_rest_y = session.sample(&skeleton).worlds[hand.id.index()].translation.y;
    let _ = session.seek_mark("mid");
    let hand_mid_y = session.sample(&skeleton).worlds[hand.id.index()].translation.y;
    session.reset();
    let _ = session.seek_mark("peak");
    let hand_peak_y = session.sample(&skeleton).worlds[hand.id.index()].translation.y;
    session.reset();
    eprintln!(
        "view-events: clip '{}' {:.2}s, markers mid@{:.2}s peak@{:.2}s, left hand y rest {:.3} mid {:.3} peak {:.3} (peak dy {:.1} cm). fire-on-cross: seek/play past a marker fires it once until reset; seeking backward before a marker arms it again; rest has no events fired.",
        opts.clip,
        duration,
        ARM_WAVE_MID,
        ARM_WAVE_PEAK,
        hand_rest_y,
        hand_mid_y,
        hand_peak_y,
        (hand_peak_y - hand_rest_y) * 100.0
    );
    if hand_peak_y - hand_rest_y < 0.15 {
        anyhow::bail!(
            "clip {} peak does not raise the left hand enough (dy {:.3} m); refusing a half-raise",
            opts.clip,
            hand_peak_y - hand_rest_y
        );
    }

    let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
    let ground_y = asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let (front_eye, look) = default_front(vita);
    let front_rig = OrbitRig::from_eye_look(front_eye, look);

    // Official stills inject Reset / SeekMark through the same
    // EventedTimeline APIs as the live 0 / M / P keys.
    let script = vec![
        CaptureOp::SetRigFront,
        CaptureOp::Reset,
        CaptureOp::Shot("00-rest.png"),
        CaptureOp::SeekMark("mid"),
        CaptureOp::Shot("01-mid.png"),
        CaptureOp::SeekMark("peak"),
        CaptureOp::Shot("02-peak.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-events (Space play/pause, 0/R reset, M/1 mid, P/2 peak, arrows step, F front, Esc quit)",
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
    app.insert_resource(PreviewMaterialFix::enabled());
    app.insert_resource(SharedSkeleton(skeleton))
        .insert_resource(Session(session))
        .insert_resource(Lights(event_lighting()))
        .insert_resource(Rig(front_rig))
        .insert_resource(FrontRig(front_rig))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.to_string_lossy().into()))
        .insert_resource(ClipName(opts.clip.clone()))
        .insert_resource(HandStats {
            rest_y: hand_rest_y,
            mid_y: hand_mid_y,
            peak_y: hand_peak_y,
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
                tick_playhead,
                handle_mouse,
                handle_keys,
                apply_pose_and_camera,
                apply_scene_lighting,
                spawn_overlay,
                refresh_overlay,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-events capture: injected Reset/SeekMark through the same EventedTimeline APIs as the live 0 / M / P keys (not a human drag). PreviewMaterialFix on. stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-events: Space play/pause, 0/R reset (rest, events cleared), M/1 seek mid ({:.2}s, fires mid), P/2 seek peak ({:.2}s, fires mid and peak if seeking forward across both), arrows or [ ] step 0.05s, click the bar to scrub, F front, LMB orbit, Esc quits. PreviewMaterialFix on.",
            ARM_WAVE_MID, ARM_WAVE_PEAK
        );
    }
    app.run();
    Ok(())
}

fn tick_playhead(time: Res<Time>, capture: Res<CaptureEnabled>, mut session: ResMut<Session>) {
    if capture.0 {
        return;
    }
    let newly = session.0.tick(time.delta_secs());
    for ev in newly {
        eprintln!(
            "view-events: FIRE {} at t={:.3}s (play)",
            ev.name, ev.time
        );
    }
}

/// Bottom band of the window that maps clicks onto the time bar.
fn cursor_on_bar(pos: Vec2, width: f32, height: f32) -> Option<f32> {
    if width <= 1.0 || height <= 1.0 {
        return None;
    }
    let u = pos.x / width;
    let v = pos.y / height;
    if !(0.76..=1.0).contains(&v) {
        return None;
    }
    let left = 80.0 / 1200.0;
    let right = 1120.0 / 1200.0;
    if u < left || u > right {
        return None;
    }
    Some(((u - left) / (right - left)).clamp(0.0, 1.0))
}

fn handle_mouse(
    capture: Res<CaptureEnabled>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut motion: EventReader<MouseMotion>,
    mut wheel: EventReader<MouseWheel>,
    mut pointer: ResMut<Pointer>,
    mut rig: ResMut<Rig>,
    mut session: ResMut<Session>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    if capture.0 {
        motion.clear();
        wheel.clear();
        return;
    }

    if buttons.just_pressed(MouseButton::Left) {
        if let Ok(window) = windows.single() {
            if let Some(pos) = window.cursor_position() {
                if let Some(frac) = cursor_on_bar(pos, window.width(), window.height()) {
                    let newly = session.0.scrub_fraction(frac);
                    pointer.orbit_down = false;
                    motion.clear();
                    wheel.clear();
                    eprintln!(
                        "view-events: scrub bar t={:.3}s fired={:?}",
                        session.0.time(),
                        session.0.events().fired()
                    );
                    for ev in newly {
                        eprintln!("view-events: FIRE {} at t={:.3}s (scrub)", ev.name, ev.time);
                    }
                    return;
                }
            }
        }
    }
    if buttons.pressed(MouseButton::Left) && !pointer.orbit_down {
        if let Ok(window) = windows.single() {
            if let Some(pos) = window.cursor_position() {
                if let Some(frac) = cursor_on_bar(pos, window.width(), window.height()) {
                    let newly = session.0.scrub_fraction(frac);
                    for ev in newly {
                        eprintln!("view-events: FIRE {} at t={:.3}s (scrub)", ev.name, ev.time);
                    }
                    motion.clear();
                    return;
                }
            }
        }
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
    mut session: ResMut<Session>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::Space) {
        session.0.toggle();
        eprintln!(
            "view-events: {} at t={:.3}s",
            if session.0.playing() { "play" } else { "pause" },
            session.0.time()
        );
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        session.0.reset();
        rig.0 = front.0;
        eprintln!("view-events: reset rest, events cleared");
    }
    if keys.just_pressed(KeyCode::Digit1) || keys.just_pressed(KeyCode::KeyM) {
        let (ok, newly) = session.0.seek_mark("mid");
        eprintln!(
            "view-events: seek mid t={:.3}s ok={ok} fired={:?}",
            session.0.time(),
            session.0.events().fired()
        );
        for ev in newly {
            eprintln!("view-events: FIRE {} at t={:.3}s (seek)", ev.name, ev.time);
        }
    }
    if keys.just_pressed(KeyCode::Digit2) || keys.just_pressed(KeyCode::KeyP) {
        let (ok, newly) = session.0.seek_mark("peak");
        eprintln!(
            "view-events: seek peak t={:.3}s ok={ok} fired={:?}",
            session.0.time(),
            session.0.events().fired()
        );
        for ev in newly {
            eprintln!("view-events: FIRE {} at t={:.3}s (seek)", ev.name, ev.time);
        }
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        eprintln!("view-events: front");
    }
    if keys.just_pressed(KeyCode::ArrowLeft)
        || keys.just_pressed(KeyCode::Comma)
        || keys.just_pressed(KeyCode::BracketLeft)
    {
        let newly = session.0.step(-0.05);
        eprintln!(
            "view-events: step t={:.3}s fired={:?}",
            session.0.time(),
            session.0.events().fired()
        );
        for ev in newly {
            eprintln!("view-events: FIRE {} at t={:.3}s (step)", ev.name, ev.time);
        }
    }
    if keys.just_pressed(KeyCode::ArrowRight)
        || keys.just_pressed(KeyCode::Period)
        || keys.just_pressed(KeyCode::BracketRight)
    {
        let newly = session.0.step(0.05);
        eprintln!(
            "view-events: step t={:.3}s fired={:?}",
            session.0.time(),
            session.0.events().fired()
        );
        for ev in newly {
            eprintln!("view-events: FIRE {} at t={:.3}s (step)", ev.name, ev.time);
        }
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    session: Res<Session>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let pose = session.0.sample(&skeleton.0);
    apply_skeleton_pose(&skeleton.0, &pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

fn apply_scene_lighting(
    session: Res<Session>,
    mut lights: ResMut<Lights>,
    mut ambient: ResMut<AmbientLight>,
    mut keys: Query<(&mut DirectionalLight, &mut Transform)>,
) {
    let id = session.0.events().lighting_id();
    if lights.0.current_id() != id {
        if let Err(e) = lights.0.select(id) {
            eprintln!("view-events: light select '{id}' failed: {e}");
            return;
        }
    }
    let setup = lights.0.current();
    let c = setup.ambient.color;
    ambient.color = Color::srgb(c[0], c[1], c[2]);
    ambient.brightness = lights.0.effective_ambient();
    let kc = setup.key.color;
    let pos = bvec3(setup.key.position_vec());
    let look = bvec3(setup.key.look_at_vec());
    let illum = lights.0.effective_illuminance();
    for (mut light, mut tf) in &mut keys {
        light.color = Color::srgb(kc[0], kc[1], kc[2]);
        light.illuminance = illum;
        *tf = Transform::from_translation(pos).looking_at(look, Vec3::Y);
    }
}

const HUD_W: u32 = 1200;
const HUD_H: u32 = 220;

fn render_hud(session: &EventedTimeline, skeleton: &Skeleton) -> (u32, u32, Vec<u8>) {
    let mut px = vec![0u8; (HUD_W * HUD_H * 4) as usize];
    fill_rect(
        &mut px,
        HUD_W,
        HUD_H,
        0,
        0,
        HUD_W as i32,
        HUD_H as i32,
        [16, 18, 24, 220],
    );

    let mid_fired = session.events().is_fired("mid");
    let peak_fired = session.events().is_fired("peak");
    let (banner, banner_fg, accent) = if peak_fired {
        (
            "PEAK EVENT FIRED",
            [255u8, 255, 255, 255],
            [20u8, 130, 200, 255],
        )
    } else if mid_fired {
        (
            "MID EVENT FIRED",
            [255u8, 255, 255, 255],
            [210u8, 110, 20, 255],
        )
    } else {
        (
            "NO EVENT  markers idle",
            [210u8, 214, 220, 255],
            [48u8, 52, 62, 255],
        )
    };
    fill_rect(&mut px, HUD_W, HUD_H, 0, 0, HUD_W as i32, 56, accent);
    // Scale-2 title is 16px*2=32 high; center-ish in the 56px banner.
    let bw = (banner.len() as i32) * FONT_CELL_W as i32 * 2;
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        ((HUD_W as i32 - bw) / 2).max(12),
        12,
        banner,
        banner_fg,
        2,
    );

    let white = [236, 236, 236, 255];
    let cyan = [120, 210, 230, 255];
    let amber = [240, 200, 90, 255];
    let dim = [170, 176, 184, 255];
    let track = [40, 46, 56, 255];
    let fill = [70, 150, 190, 255];

    blit_text(&mut px, HUD_W, HUD_H, 16, 64, "EVENTS", white, 2);
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16 + (6 * FONT_CELL_W * 2 + 16) as i32,
        68,
        session.clip_name(),
        cyan,
        1,
    );

    let light = session.events().lighting_id();
    let pose = session.sample(skeleton);
    let hand_y = skeleton
        .find_by_name("hand_l")
        .map(|h| pose.worlds[h.id.index()].translation.y)
        .unwrap_or(0.0);
    let line = format!(
        "t={:.2}s / {:.2}s  light={}  hand_l y={:.3}m",
        session.time(),
        session.duration(),
        light,
        hand_y
    );
    blit_text(&mut px, HUD_W, HUD_H, 16, 100, &line, amber, 2);

    // Time bar
    let bar_x = 80;
    let bar_y = 140;
    let bar_w = 1120 - 80;
    let bar_h = 26;
    fill_rect(&mut px, HUD_W, HUD_H, bar_x, bar_y, bar_w, bar_h, track);
    let filled = ((session.progress() * bar_w as f32).round() as i32).clamp(0, bar_w);
    if filled > 0 {
        fill_rect(&mut px, HUD_W, HUD_H, bar_x, bar_y, filled, bar_h, fill);
    }
    let hx = bar_x + filled;
    fill_rect(&mut px, HUD_W, HUD_H, hx - 3, bar_y - 6, 7, bar_h + 12, amber);

    let duration = session.duration().max(1e-6);
    for m in session.marks() {
        if m.name == "start" {
            continue;
        }
        let mx = bar_x + ((m.time / duration) * bar_w as f32).round() as i32;
        let is_event = m.name == "mid" || m.name == "peak";
        let fired = session.events().is_fired(&m.name);
        if is_event {
            let (w, hcol) = if m.name == "peak" {
                if fired {
                    (14, [20u8, 160, 230, 255])
                } else {
                    (10, [80u8, 90, 100, 255])
                }
            } else if fired {
                (14, [230u8, 140, 20, 255])
            } else {
                (10, [80u8, 90, 100, 255])
            };
            fill_rect(
                &mut px,
                HUD_W,
                HUD_H,
                mx - w / 2,
                bar_y - 8,
                w,
                bar_h + 16,
                hcol,
            );
        } else {
            fill_rect(&mut px, HUD_W, HUD_H, mx, bar_y - 4, 2, bar_h + 8, white);
        }
        let label = match m.name.as_str() {
            "rest" => "REST",
            "mid" => {
                if fired {
                    "MID*"
                } else {
                    "MID"
                }
            }
            "peak" => {
                if fired {
                    "PEAK*"
                } else {
                    "PEAK"
                }
            }
            "end" => "END",
            other => other,
        };
        let color = if fired && is_event {
            if m.name == "peak" {
                [120, 220, 255, 255]
            } else {
                [255, 190, 80, 255]
            }
        } else {
            dim
        };
        let lw = (label.len() as i32) * FONT_CELL_W as i32;
        blit_text(
            &mut px,
            HUD_W,
            HUD_H,
            (mx - lw / 2).clamp(8, HUD_W as i32 - lw - 8),
            bar_y + bar_h + 8,
            label,
            color,
            1,
        );
    }

    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        HUD_H as i32 - (FONT_CELL_H as i32) - 6,
        "Space play/pause  0/R reset  M mid  P peak  arrows/[ ] step  click bar  F front",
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
    session: Res<Session>,
    skeleton: Res<SharedSkeleton>,
    cam: Query<Entity, With<Camera3d>>,
    existing: Query<Entity, With<OverlayQuad>>,
) {
    if !ready.0 || !acc.ready || !existing.is_empty() {
        return;
    }
    let Ok(cam_e) = cam.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&session.0, &skeleton.0);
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
    let scale = Vec3::new(1.52, 1.52 * (h as f32 / w as f32) * aspect, 1.0);
    let x = 0.0;
    let y = -0.33;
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
    session: Res<Session>,
    skeleton: Res<SharedSkeleton>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<&OverlayMat, With<OverlayQuad>>,
) {
    let Ok(OverlayMat(mat_h)) = q.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&session.0, &skeleton.0);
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
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    front: Res<FrontRig>,
    asset: Res<AssetLabel>,
    clip_name: Res<ClipName>,
    hands: Res<HandStats>,
    skeleton: Res<SharedSkeleton>,
    mut script: ResMut<CaptureScript>,
    mut session: ResMut<Session>,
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
        finalize(&out.0, &asset.0, &clip_name.0, &hands, &session.0, &script);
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
                        session.0.reset();
                        eprintln!("view-events: reset rest, events cleared");
                        script.index += 1;
                    }
                    CaptureOp::SeekMark(mark) => {
                        let (ok, newly) = session.0.seek_mark(mark);
                        eprintln!(
                            "view-events: seek_mark '{mark}' -> t={:.3}s ok={ok} fired={:?}",
                            session.0.time(),
                            session.0.events().fired()
                        );
                        for ev in newly {
                            eprintln!(
                                "view-events: FIRE {} at t={:.3}s (capture seek)",
                                ev.name, ev.time
                            );
                        }
                        script.index += 1;
                    }
                    CaptureOp::SetRigFront => {
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = if script.shots.is_empty() { 22 } else { 12 };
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
            let pose = session.0.sample(&skeleton.0);
            let hand_y = skeleton
                .0
                .find_by_name("hand_l")
                .map(|h| pose.worlds[h.id.index()].translation.y)
                .unwrap_or(0.0);
            let mark = session
                .0
                .nearest_mark()
                .map(|m| m.name.clone())
                .unwrap_or_default();
            script.shots.push(CapturedShot {
                name: name.to_string(),
                time: session.0.time(),
                mark,
                fired: session.0.events().fired().to_vec(),
                last_event: session
                    .0
                    .events()
                    .last()
                    .map(|e| e.name.clone())
                    .unwrap_or_default(),
                lighting: session.0.events().lighting_id().to_string(),
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                hand_l_y: hand_y,
            });
            eprintln!(
                "view-events shot {name} t={:.3}s light={} fired={:?} hand_l_y={hand_y:.3}",
                session.0.time(),
                session.0.events().lighting_id(),
                session.0.events().fired()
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
    clip: &str,
    hands: &HandStats,
    session: &EventedTimeline,
    script: &CaptureScript,
) {
    let report = EventsReport {
        command: "view-events".into(),
        asset: asset.into(),
        clip: clip.into(),
        duration: session.duration(),
        method: "Live Bevy window on the existing preview path. A Bevy-free core EventedTimeline composes the accepted Timeline with an InteractionTrack. Official stills are reached by EventedTimeline::reset / seek_mark (the same APIs as the live 0 / M / P keys). Crossing a marker fires it once until reset; seeking backward before a marker arms it again. The visible fire is a SceneLighting preset change (studio / warm-side / cool-peak) plus a colored cue banner and lit markers on the time bar. Not a log-only event, not a human drag. PreviewMaterialFix on. No Rapier, no PD, no L3.".into(),
        input: "Official stills are injected Reset/SeekMark through the same EventedTimeline APIs as the live keys, not a human drag (Xvfb, WGPU_BACKEND=gl). Without --capture: Space play/pause, 0/R reset (rest, events cleared), M/1 mid, P/2 peak, arrows or [ ] step 0.05s, click the bar to scrub, F front, LMB orbit.".into(),
        semantics: "Markers at arm_wave mid 0.45s and peak 0.90s. Forward play or seek/scrub with from < t <= to fires each crossed marker once. Seeking from rest to peak fires mid then peak. Seeking backward before a marker arms it again. Reset / seek rest clears every fired event. A looping wrap past the clip end arms all markers.".into(),
        hand_rest_y: hands.rest_y,
        hand_mid_y: hands.mid_y,
        hand_peak_y: hands.peak_y,
        hand_peak_dy_m: hands.peak_y - hands.rest_y,
        mid_time: ARM_WAVE_MID,
        peak_time: ARM_WAVE_PEAK,
        shots: script.shots.clone(),
        notes: vec![
            "00 rest via EventedTimeline::reset at t=0, arms down, no events fired, markers idle, studio lighting.".into(),
            "01 mid via EventedTimeline::seek_mark(mid) at t=0.45s, mid event fired, accepted mid raise, warm-side lighting, amber cue banner, mid marker lit.".into(),
            "02 peak via EventedTimeline::seek_mark(peak) at t=0.90s (crosses from mid, so mid stays fired and peak fires), accepted full side raise, cool-peak lighting, cyan cue banner, mid and peak markers lit.".into(),
            "03 compare rest (idle, studio) vs peak-event (both events fired, cool-peak). 04 compare mid-event vs peak-event so the second lighting/cue change is also obvious.".into(),
            "First-cut only: one character, one accepted clip, two named markers, a visible fire. No NLE, no new physics, no clothing.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("events-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(
        &out.join("00-rest.png"),
        "events  rest t=0  no event fired  markers idle  studio lighting",
    );
    caption(
        &out.join("01-mid.png"),
        &format!(
            "events  seek mid t={:.2}s  MID EVENT FIRED  warm-side lighting",
            ARM_WAVE_MID
        ),
    );
    caption(
        &out.join("02-peak.png"),
        &format!(
            "events  seek peak t={:.2}s  PEAK EVENT FIRED  cool-peak lighting  (full raise)",
            ARM_WAVE_PEAK
        ),
    );
    let _ = composite_side_by_side(
        &out.join("00-rest.png"),
        &out.join("02-peak.png"),
        &out.join("03-compare-rest-vs-peak.png"),
        "rest  no event  studio",
        "peak event fired  cool-peak",
    );
    let _ = composite_side_by_side(
        &out.join("01-mid.png"),
        &out.join("02-peak.png"),
        &out.join("04-compare-mid-vs-peak.png"),
        "mid event fired  warm-side",
        "peak event fired  cool-peak",
    );
    eprintln!("view-events stills written under {}", out.display());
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
