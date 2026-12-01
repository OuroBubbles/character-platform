//! Stage 5 first-cut timeline: a visible playhead that plays and seeks
//! the accepted `arm_wave` clip. Official capture injects the same
//! Timeline::seek_mark / scrub / play APIs as the live keys — not autoplay
//! from a blank start, and not a fake screenshot.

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
use character_core::{Skeleton, SkeletonPose, Timeline, ARM_WAVE_MID, ARM_WAVE_PEAK};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::bitmap_font::{blit_text, fill_rect, FONT_CELL_H, FONT_CELL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};

pub struct TimelineViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub clip: String,
    pub capture: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct Playhead(Timeline);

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
    /// Seek a named mark and pause — the official proof of scrub, not autoplay.
    SeekMark(&'static str),
    Scrub(f32),
    Play,
    Pause,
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
    playing: bool,
    mark: String,
    eye: [f32; 3],
    look_at: [f32; 3],
    hand_l_y: f32,
}

#[derive(Serialize)]
struct TimelineReport {
    command: String,
    asset: String,
    clip: String,
    duration: f32,
    method: String,
    input: String,
    hand_rest_y: f32,
    hand_mid_y: f32,
    hand_peak_y: f32,
    hand_peak_dy_m: f32,
    mid_time: f32,
    peak_time: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

pub fn run(opts: TimelineViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-timeline: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
    let clip = asset
        .animation(&opts.clip)
        .cloned()
        .with_context(|| format!("no clip named '{}' on {}", opts.clip, asset_path.display()))?;
    let skeleton = asset.skeleton;
    let duration = clip.duration;
    let mut timeline = Timeline::from_clip(clip);

    let hand = skeleton
        .find_by_name("hand_l")
        .context("character has no hand_l")?;
    let rest_pose = SkeletonPose::rest(&skeleton);
    let hand_rest_y = rest_pose.worlds[hand.id.index()].translation.y;
    timeline.seek_mark("mid");
    let hand_mid_y = timeline.sample(&skeleton).worlds[hand.id.index()].translation.y;
    timeline.seek_mark("peak");
    let hand_peak_y = timeline.sample(&skeleton).worlds[hand.id.index()].translation.y;
    timeline.seek_mark("rest");
    eprintln!(
        "view-timeline: clip '{}' {:.2}s, left hand y rest {:.3} mid@{:.2}s {:.3} peak@{:.2}s {:.3} (peak dy {:.1} cm)",
        opts.clip,
        duration,
        hand_rest_y,
        ARM_WAVE_MID,
        hand_mid_y,
        ARM_WAVE_PEAK,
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

    // Official stills are reached by Timeline::seek_mark / scrub (same APIs
    // as the live 0 / M / P keys), not by playing from t=0 until the mark.
    let script = vec![
        CaptureOp::SetRigFront,
        CaptureOp::SeekMark("rest"),
        CaptureOp::Shot("00-rest.png"),
        CaptureOp::SeekMark("mid"),
        CaptureOp::Shot("01-mid.png"),
        CaptureOp::SeekMark("peak"),
        CaptureOp::Shot("02-peak.png"),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-timeline (Space play/pause, 0 rest, M mid, P peak, arrows step, click the bar to scrub, F front, Esc quit)",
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
        .insert_resource(Playhead(timeline))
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
                spawn_overlay,
                refresh_overlay,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-timeline capture: injected SeekMark/scrub through the same Timeline APIs as the live keys (not autoplay from t=0, not a human drag). PreviewMaterialFix on. stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-timeline: Space play/pause, 0/R rest, M/1 mid ({:.2}s), P/2 peak ({:.2}s), left/right or [ ] step 0.05s, click the bar to scrub, F front, LMB orbit, Esc quits. PreviewMaterialFix on.",
            ARM_WAVE_MID, ARM_WAVE_PEAK
        );
    }
    app.run();
    Ok(())
}

fn tick_playhead(time: Res<Time>, capture: Res<CaptureEnabled>, mut playhead: ResMut<Playhead>) {
    if capture.0 {
        return;
    }
    playhead.0.tick(time.delta_secs());
}

/// Bottom band of the window that maps clicks onto the time bar.
fn cursor_on_bar(pos: Vec2, width: f32, height: f32) -> Option<f32> {
    if width <= 1.0 || height <= 1.0 {
        return None;
    }
    let u = pos.x / width;
    let v = pos.y / height;
    // Overlay sits at the bottom ~22% of the frame; the bar itself has
    // left/right margins matching render_hud (80px / 1200px = 1/15).
    if !(0.78..=1.0).contains(&v) {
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
    mut playhead: ResMut<Playhead>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    if capture.0 {
        motion.clear();
        wheel.clear();
        return;
    }

    // Click-scrub on the time bar (same Timeline::scrub the official
    // capture uses). Do not start an orbit from a bar click.
    if buttons.just_pressed(MouseButton::Left) {
        if let Ok(window) = windows.single() {
            if let Some(pos) = window.cursor_position() {
                if let Some(frac) = cursor_on_bar(pos, window.width(), window.height()) {
                    playhead.0.scrub_fraction(frac);
                    pointer.orbit_down = false;
                    motion.clear();
                    wheel.clear();
                    eprintln!(
                        "view-timeline: scrub bar t={:.3}s",
                        playhead.0.time()
                    );
                    return;
                }
            }
        }
    }
    if buttons.pressed(MouseButton::Left) && !pointer.orbit_down {
        if let Ok(window) = windows.single() {
            if let Some(pos) = window.cursor_position() {
                if let Some(frac) = cursor_on_bar(pos, window.width(), window.height()) {
                    playhead.0.scrub_fraction(frac);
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
    mut playhead: ResMut<Playhead>,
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
        playhead.0.toggle();
        eprintln!(
            "view-timeline: {} at t={:.3}s",
            if playhead.0.playing() { "play" } else { "pause" },
            playhead.0.time()
        );
    }
    if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::KeyR) {
        playhead.0.seek_mark("rest");
        rig.0 = front.0;
        eprintln!("view-timeline: seek rest");
    }
    if keys.just_pressed(KeyCode::Digit1) || keys.just_pressed(KeyCode::KeyM) {
        let _ = playhead.0.seek_mark("mid");
        eprintln!("view-timeline: seek mid t={:.3}s", playhead.0.time());
    }
    if keys.just_pressed(KeyCode::Digit2) || keys.just_pressed(KeyCode::KeyP) {
        let _ = playhead.0.seek_mark("peak");
        eprintln!("view-timeline: seek peak t={:.3}s", playhead.0.time());
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        eprintln!("view-timeline: front");
    }
    if keys.just_pressed(KeyCode::ArrowLeft)
        || keys.just_pressed(KeyCode::Comma)
        || keys.just_pressed(KeyCode::BracketLeft)
    {
        playhead.0.step(-0.05);
        eprintln!("view-timeline: step t={:.3}s", playhead.0.time());
    }
    if keys.just_pressed(KeyCode::ArrowRight)
        || keys.just_pressed(KeyCode::Period)
        || keys.just_pressed(KeyCode::BracketRight)
    {
        playhead.0.step(0.05);
        eprintln!("view-timeline: step t={:.3}s", playhead.0.time());
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    playhead: Res<Playhead>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let pose = playhead.0.sample(&skeleton.0);
    apply_skeleton_pose(&skeleton.0, &pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

const HUD_W: u32 = 1200;
const HUD_H: u32 = 200;

fn render_hud(playhead: &Timeline, hands: &HandStats, skeleton: &Skeleton) -> (u32, u32, Vec<u8>) {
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
    fill_rect(&mut px, HUD_W, HUD_H, 0, 0, HUD_W as i32, 4, [90, 180, 220, 255]);

    let white = [236, 236, 236, 255];
    let cyan = [120, 210, 230, 255];
    let amber = [240, 200, 90, 255];
    let dim = [170, 176, 184, 255];
    let track = [40, 46, 56, 255];
    let fill = [70, 150, 190, 255];

    blit_text(&mut px, HUD_W, HUD_H, 16, 10, "TIMELINE", white, 2);
    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16 + (8 * FONT_CELL_W * 2 + 16) as i32,
        14,
        playhead.clip_name(),
        cyan,
        1,
    );

    let mark = playhead
        .nearest_mark()
        .map(|m| m.name.to_ascii_uppercase())
        .filter(|n| n != "START")
        .unwrap_or_default();
    let state = if playhead.playing() { "playing" } else { "paused" };
    let pose = playhead.sample(skeleton);
    let hand_y = skeleton
        .find_by_name("hand_l")
        .map(|h| pose.worlds[h.id.index()].translation.y)
        .unwrap_or(0.0);
    let line = format!(
        "t={:.2}s / {:.2}s  {}  {}  hand_l y={:.3}m",
        playhead.time(),
        playhead.duration(),
        if mark.is_empty() { "    " } else { &mark },
        state,
        hand_y
    );
    blit_text(&mut px, HUD_W, HUD_H, 16, 48, &line, amber, 2);

    // Time bar
    let bar_x = 80;
    let bar_y = 96;
    let bar_w = 1120 - 80;
    let bar_h = 28;
    fill_rect(&mut px, HUD_W, HUD_H, bar_x, bar_y, bar_w, bar_h, track);
    let filled = ((playhead.progress() * bar_w as f32).round() as i32).clamp(0, bar_w);
    if filled > 0 {
        fill_rect(&mut px, HUD_W, HUD_H, bar_x, bar_y, filled, bar_h, fill);
    }
    // Playhead caret
    let hx = bar_x + filled;
    fill_rect(&mut px, HUD_W, HUD_H, hx - 3, bar_y - 6, 7, bar_h + 12, amber);

    // Named marks under the bar (skip duplicate start)
    let duration = playhead.duration().max(1e-6);
    for m in playhead.marks() {
        if m.name == "start" {
            continue;
        }
        let mx = bar_x + ((m.time / duration) * bar_w as f32).round() as i32;
        fill_rect(&mut px, HUD_W, HUD_H, mx, bar_y - 4, 2, bar_h + 8, white);
        let label = match m.name.as_str() {
            "rest" => "REST",
            "mid" => "MID",
            "peak" => "PEAK",
            "end" => "END",
            other => other,
        };
        let lw = (label.len() as i32) * FONT_CELL_W as i32;
        blit_text(
            &mut px,
            HUD_W,
            HUD_H,
            (mx - lw / 2).clamp(8, HUD_W as i32 - lw - 8),
            bar_y + bar_h + 8,
            label,
            dim,
            1,
        );
    }

    blit_text(
        &mut px,
        HUD_W,
        HUD_H,
        16,
        HUD_H as i32 - (FONT_CELL_H as i32) - 8,
        "Space play/pause  0 rest  M mid  P peak  arrows/[ ] step  click bar to scrub  F front",
        dim,
        1,
    );
    let _ = (hands.rest_y, hands.mid_y, hands.peak_y);
    (HUD_W, HUD_H, px)
}

fn spawn_overlay(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    playhead: Res<Playhead>,
    hands: Res<HandStats>,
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
    let (w, h, pixels) = render_hud(&playhead.0, &hands, &skeleton.0);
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
    // Bottom-centered wide bar. At z=-1.15 a 45° camera sees ~1.69 x 0.95;
    // a 1200x200 panel in a 1280x720 window is about 0.94 x 0.28 of the frame.
    let aspect = P001_WIDTH as f32 / P001_HEIGHT as f32;
    let scale = Vec3::new(1.52, 1.52 * (h as f32 / w as f32) * aspect, 1.0);
    let x = 0.0;
    let y = -0.34;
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
    playhead: Res<Playhead>,
    hands: Res<HandStats>,
    skeleton: Res<SharedSkeleton>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<&OverlayMat, With<OverlayQuad>>,
) {
    let Ok(OverlayMat(mat_h)) = q.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&playhead.0, &hands, &skeleton.0);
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
    mut playhead: ResMut<Playhead>,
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
        finalize(&out.0, &asset.0, &clip_name.0, &hands, &playhead.0, &script);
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
                    CaptureOp::Play => {
                        playhead.0.play();
                        script.index += 1;
                    }
                    CaptureOp::Pause => {
                        playhead.0.pause();
                        script.index += 1;
                    }
                    CaptureOp::SeekMark(mark) => {
                        let ok = playhead.0.seek_mark(mark);
                        eprintln!(
                            "view-timeline: seek_mark '{mark}' -> t={:.3}s ok={ok}",
                            playhead.0.time()
                        );
                        script.index += 1;
                    }
                    CaptureOp::Scrub(t) => {
                        playhead.0.scrub(t);
                        eprintln!("view-timeline: scrub t={t:.3}s");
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
            // Wait long enough for the overlay texture to upload after a seek.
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
            let pose = playhead.0.sample(&skeleton.0);
            let hand_y = skeleton
                .0
                .find_by_name("hand_l")
                .map(|h| pose.worlds[h.id.index()].translation.y)
                .unwrap_or(0.0);
            let mark = playhead
                .0
                .nearest_mark()
                .map(|m| m.name.clone())
                .unwrap_or_default();
            script.shots.push(CapturedShot {
                name: name.to_string(),
                time: playhead.0.time(),
                playing: playhead.0.playing(),
                mark,
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                hand_l_y: hand_y,
            });
            eprintln!(
                "view-timeline shot {name} t={:.3}s hand_l_y={hand_y:.3}",
                playhead.0.time()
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
    timeline: &Timeline,
    script: &CaptureScript,
) {
    let report = TimelineReport {
        command: "view-timeline".into(),
        asset: asset.into(),
        clip: clip.into(),
        duration: timeline.duration(),
        method: "Live Bevy window on the existing preview path. A Bevy-free core Timeline wraps ClipPlayer; official stills are reached by Timeline::seek_mark / scrub (the same APIs as the live 0 / M / P keys and click-bar scrub), which sets the playhead and the visible pose immediately. Not autoplay from t=0, not PlayUntil, not a human drag. PreviewMaterialFix on. No Rapier, no PD, no L3.".into(),
        input: "Official stills are injected SeekMark/scrub through the same Timeline APIs as the live keys, not a human drag (Xvfb, WGPU_BACKEND=gl). Without --capture: Space play/pause, 0/R rest, M/1 mid, P/2 peak, arrows or [ ] step 0.05s, click the bar to scrub, F front, LMB orbit.".into(),
        hand_rest_y: hands.rest_y,
        hand_mid_y: hands.mid_y,
        hand_peak_y: hands.peak_y,
        hand_peak_dy_m: hands.peak_y - hands.rest_y,
        mid_time: ARM_WAVE_MID,
        peak_time: ARM_WAVE_PEAK,
        shots: script.shots.clone(),
        notes: vec![
            "00 rest via Timeline::seek_mark(rest) at t=0, arms down, timeline bar visible with playhead at REST.".into(),
            "01 mid via Timeline::seek_mark(mid) at t=0.45s, left arm mid-raised, playhead at MID.".into(),
            "02 peak via Timeline::seek_mark(peak) at t=0.90s, accepted full side raise, playhead at PEAK.".into(),
            "03 compare rest vs peak. 04 is a crop of the timeline bar from the peak still so the playhead at 0.90s is clearly readable.".into(),
            "This is a first-cut kinematic timeline, not a nonlinear editor: one clip, one playhead, no blending or trimming.".into(),
        ],
    };
    let _ = std::fs::write(
        out.join("timeline-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(
        &out.join("00-rest.png"),
        "timeline seek rest  t=0.00s  (playhead at REST)",
    );
    caption(
        &out.join("01-mid.png"),
        &format!("timeline seek mid  t={:.2}s  (playhead at MID)", ARM_WAVE_MID),
    );
    caption(
        &out.join("02-peak.png"),
        &format!(
            "timeline seek peak  t={:.2}s  (playhead at PEAK, full raise)",
            ARM_WAVE_PEAK
        ),
    );
    let _ = composite_side_by_side(
        &out.join("00-rest.png"),
        &out.join("02-peak.png"),
        &out.join("03-compare-rest-vs-peak.png"),
        "rest t=0 (seek)",
        "peak t=0.90s (seek)",
    );
    crop_timeline_bar(
        &out.join("02-peak.png"),
        &out.join("04-playhead-at-peak.png"),
        "timeline bar  playhead at peak t=0.90s  (crop of the seek-peak still)",
    );
    eprintln!("view-timeline stills written under {}", out.display());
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

fn crop_timeline_bar(src: &Path, dest: &Path, text: &str) {
    if !src.exists() {
        return;
    }
    const SCRIPT: &str = r#"
import sys
from PIL import Image, ImageDraw, ImageFont
src, dest, text = sys.argv[1], sys.argv[2], sys.argv[3]
im = Image.open(src).convert("RGB")
# The in-engine HUD sits in the bottom ~22% ; after a 32px caption bar the
# time bar is still in the lower portion of the saved still.
w, h = im.size
top = int(h * 0.68)
crop = im.crop((0, top, w, h))
bar = 36
canvas = Image.new("RGB", (crop.width, crop.height + bar), (28, 30, 36))
canvas.paste(crop, (0, bar))
draw = ImageDraw.Draw(canvas)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 16)
except Exception:
    font = ImageFont.load_default()
draw.text((12, 8), text, fill=(235, 235, 235), font=font)
canvas.save(dest)
"#;
    let _ = std::process::Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(src)
        .arg(dest)
        .arg(text)
        .status();
}
