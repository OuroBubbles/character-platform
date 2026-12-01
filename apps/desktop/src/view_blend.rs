//! Stage 5 first-cut pose blending: interpolate two existing SkeletonPoses
//! by a weight in [0, 1]. Official capture injects the same PoseBlend
//! set_weight APIs as the live keys. This is not a Timeline::seek relabel
//! and not a newly invented motion.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories,
    PreviewMaterialFix, SceneProp, SceneReady, P001_HEIGHT, P001_WIDTH,
};
use character_core::{
    author_left_arm_push, PoseBlend, Skeleton, SkeletonPose, ARM_WAVE_MID, ARM_WAVE_PEAK,
    LEFT_ARM_PUSH_PEAK,
};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::bitmap_font::{blit_text, fill_rect, FONT_CELL_H, FONT_CELL_W};
use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, is_vita_asset,
    stage_render_asset, OrbitRig,
};

pub struct BlendViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
}

#[derive(Clone)]
struct BlendPair {
    name_a: String,
    name_b: String,
    pose_a: SkeletonPose,
    pose_b: SkeletonPose,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DisplayMode {
    Blend,
    /// Show an arm_wave clip sample (used only for the official mid-vs-blend compare).
    ClipMid,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct Pairs {
    items: Vec<BlendPair>,
    index: usize,
    clip_mid: SkeletonPose,
}

#[derive(Resource)]
struct Blend(PoseBlend);

#[derive(Resource)]
struct Mode(DisplayMode);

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

#[derive(Component)]
struct OverlayQuad;

#[derive(Component)]
struct OverlayMat(Handle<StandardMaterial>);

#[derive(Clone, Copy)]
enum CaptureOp {
    SetWeight(f32),
    SetPair(usize),
    ShowClipMid,
    ShowBlend,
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
    weight: f32,
    mode: String,
    pair: String,
    eye: [f32; 3],
    look_at: [f32; 3],
    hand_l_y: f32,
}

#[derive(Serialize)]
struct BlendReport {
    command: String,
    asset: String,
    pair_a: String,
    pair_b: String,
    method: String,
    input: String,
    hand_a_y: f32,
    hand_mid_blend_y: f32,
    hand_b_y: f32,
    hand_clip_mid_y: f32,
    shots: Vec<CapturedShot>,
    notes: Vec<String>,
}

fn hand_y(skeleton: &Skeleton, pose: &SkeletonPose) -> f32 {
    skeleton
        .find_by_name("hand_l")
        .map(|h| pose.worlds[h.id.index()].translation.y)
        .unwrap_or(0.0)
}

fn current_pose(pairs: &Pairs, blend: &PoseBlend, mode: DisplayMode, skeleton: &Skeleton) -> SkeletonPose {
    match mode {
        DisplayMode::ClipMid => pairs.clip_mid.clone(),
        DisplayMode::Blend => {
            let p = &pairs.items[pairs.index];
            blend.sample(skeleton, &p.pose_a, &p.pose_b)
        }
    }
}

pub fn run(opts: BlendViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts.asset.canonicalize().unwrap_or(opts.asset.clone());
    eprintln!("view-blend: importing {}", asset_path.display());
    let asset = import_gltf(&asset_path)?;
    let vita = is_vita_asset(&asset_path);
    let wave = asset
        .animation("arm_wave")
        .cloned()
        .context("asset has no arm_wave clip")?;
    let skeleton = asset.skeleton;

    let rest = wave.sample(&skeleton, 0.0);
    let clip_mid = wave.sample(&skeleton, ARM_WAVE_MID);
    let peak = wave.sample(&skeleton, ARM_WAVE_PEAK);
    let mut pairs = vec![BlendPair {
        name_a: "arm_wave rest".into(),
        name_b: "arm_wave peak".into(),
        pose_a: rest.clone(),
        pose_b: peak.clone(),
    }];
    if skeleton.find_by_name("upperarm_l").is_some() && skeleton.find_by_name("lowerarm_l").is_some()
    {
        let push = author_left_arm_push(&skeleton);
        let push_peak = push.sample(&skeleton, LEFT_ARM_PUSH_PEAK);
        pairs.push(BlendPair {
            name_a: "arm_wave rest".into(),
            name_b: "left_arm_push peak".into(),
            pose_a: rest.clone(),
            pose_b: push_peak,
        });
    }

    let hand_a = hand_y(&skeleton, &rest);
    let hand_b = hand_y(&skeleton, &peak);
    let hand_clip_mid = hand_y(&skeleton, &clip_mid);
    let mid_blend = character_core::blend_poses(&skeleton, &rest, &peak, 0.5);
    let hand_mid = hand_y(&skeleton, &mid_blend);
    eprintln!(
        "view-blend: rest vs arm_wave peak, hand_l y A {:.3}  blend 0.5 {:.3}  B {:.3}  (clip mid t={:.2}s {:.3}, peak dy {:.1} cm)",
        hand_a,
        hand_mid,
        hand_b,
        ARM_WAVE_MID,
        hand_clip_mid,
        (hand_b - hand_a) * 100.0
    );
    if hand_b - hand_a < 0.15 {
        anyhow::bail!(
            "pose B is not a full raise (dy {:.3} m); refusing a half-raise",
            hand_b - hand_a
        );
    }

    let (asset_dir, gltf_file) = stage_render_asset(&asset_path, &opts.out)?;
    let ground_y = asset.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    let (front_eye, look) = default_front(vita);
    let front_rig = OrbitRig::from_eye_look(front_eye, look);

    // Official stills use PoseBlend::set_weight (same API as the live 0 / 5 / 1
    // keys). Clip mid is shown only for the compare still, and is labeled as a
    // clip seek, not as a blend.
    let script = vec![
        CaptureOp::SetRigFront,
        CaptureOp::SetPair(0),
        CaptureOp::ShowBlend,
        CaptureOp::SetWeight(0.0),
        CaptureOp::Shot("00-weight-0.png"),
        CaptureOp::SetWeight(0.5),
        CaptureOp::Shot("01-weight-0.5.png"),
        CaptureOp::SetWeight(1.0),
        CaptureOp::Shot("02-weight-1.png"),
        CaptureOp::ShowClipMid,
        CaptureOp::Shot("05-clip-mid.png"),
        CaptureOp::ShowBlend,
        CaptureOp::SetWeight(0.5),
    ];

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform — view-blend (-/= weight, 0/1 endpoints, 5/M mid, [ ] pair, F front, Esc quit)",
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
        .insert_resource(Pairs {
            items: pairs,
            index: 0,
            clip_mid,
        })
        .insert_resource(Blend(PoseBlend::new()))
        .insert_resource(Mode(DisplayMode::Blend))
        .insert_resource(Rig(front_rig))
        .insert_resource(FrontRig(front_rig))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(AssetLabel(asset_path.to_string_lossy().into()))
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
                apply_pose_and_camera,
                spawn_overlay,
                refresh_overlay,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture {
        eprintln!(
            "view-blend capture: injected PoseBlend::set_weight through the same APIs as the live 0 / 5 / 1 keys (not a timeline seek, not a human drag). PreviewMaterialFix on. stills under {}",
            opts.out.display()
        );
    } else {
        eprintln!(
            "view-blend: -/= weight, 0 pose A, 1 pose B, 5/M mid 0.5, [ ] cycle pair (rest/peak or rest/push), F front, LMB orbit, Esc quits. PreviewMaterialFix on."
        );
    }
    app.run();
    Ok(())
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
    mut blend: ResMut<Blend>,
    mut pairs: ResMut<Pairs>,
    mut mode: ResMut<Mode>,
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
    mode.0 = DisplayMode::Blend;
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
        blend.0.step(-0.05);
        eprintln!("view-blend: weight {:.2}", blend.0.weight());
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
        blend.0.step(0.05);
        eprintln!("view-blend: weight {:.2}", blend.0.weight());
    }
    if keys.just_pressed(KeyCode::Digit0) {
        blend.0.set_weight(0.0);
        eprintln!("view-blend: weight 0 (pose A)");
    }
    if keys.just_pressed(KeyCode::Digit1) {
        blend.0.set_weight(1.0);
        eprintln!("view-blend: weight 1 (pose B)");
    }
    if keys.just_pressed(KeyCode::Digit5) || keys.just_pressed(KeyCode::KeyM) {
        blend.0.set_weight(0.5);
        eprintln!("view-blend: weight 0.5 (mid blend)");
    }
    if keys.just_pressed(KeyCode::BracketLeft) || keys.just_pressed(KeyCode::BracketRight) {
        if !pairs.items.is_empty() {
            pairs.index = (pairs.index + 1) % pairs.items.len();
            let p = &pairs.items[pairs.index];
            eprintln!("view-blend: pair {} vs {}", p.name_a, p.name_b);
        }
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        eprintln!("view-blend: front");
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    pairs: Res<Pairs>,
    blend: Res<Blend>,
    mode: Res<Mode>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let pose = current_pose(&pairs, &blend.0, mode.0, &skeleton.0);
    apply_skeleton_pose(&skeleton.0, &pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

const HUD_W: u32 = 1200;
const HUD_H: u32 = 180;

fn render_hud(pairs: &Pairs, blend: &PoseBlend, mode: DisplayMode, skeleton: &Skeleton) -> (u32, u32, Vec<u8>) {
    let mut px = vec![0u8; (HUD_W * HUD_H * 4) as usize];
    fill_rect(&mut px, HUD_W, HUD_H, 0, 0, HUD_W as i32, HUD_H as i32, [16, 18, 24, 220]);
    fill_rect(&mut px, HUD_W, HUD_H, 0, 0, HUD_W as i32, 4, [90, 180, 220, 255]);

    let white = [236, 236, 236, 255];
    let cyan = [120, 210, 230, 255];
    let amber = [240, 200, 90, 255];
    let dim = [170, 176, 184, 255];
    let track = [40, 46, 56, 255];
    let fill = [70, 150, 190, 255];

    blit_text(&mut px, HUD_W, HUD_H, 16, 10, "POSE BLEND", white, 2);
    let pair = &pairs.items[pairs.index];
    let pose = current_pose(pairs, blend, mode, skeleton);
    let hy = hand_y(skeleton, &pose);

    match mode {
        DisplayMode::ClipMid => {
            blit_text(
                &mut px,
                HUD_W,
                HUD_H,
                16 + (11 * FONT_CELL_W * 2 + 16) as i32,
                14,
                "arm_wave mid  (clip seek, not a blend)",
                cyan,
                1,
            );
            let line = format!(
                "CLIP SEEK  t={:.2}s  hand_l y={:.3}m   (compare with blend 0.5)",
                ARM_WAVE_MID, hy
            );
            blit_text(&mut px, HUD_W, HUD_H, 16, 48, &line, amber, 2);
        }
        DisplayMode::Blend => {
            blit_text(
                &mut px,
                HUD_W,
                HUD_H,
                16 + (11 * FONT_CELL_W * 2 + 16) as i32,
                14,
                &format!("{}  ->  {}", pair.name_a, pair.name_b),
                cyan,
                1,
            );
            let line = format!(
                "weight={:.2}  hand_l y={:.3}m   (0=A  0.5=blend  1=B)",
                blend.weight(),
                hy
            );
            blit_text(&mut px, HUD_W, HUD_H, 16, 48, &line, amber, 2);
        }
    }

    let bar_x = 80;
    let bar_y = 92;
    let bar_w = 1120 - 80;
    let bar_h = 28;
    fill_rect(&mut px, HUD_W, HUD_H, bar_x, bar_y, bar_w, bar_h, track);
    let frac = match mode {
        DisplayMode::Blend => blend.weight().clamp(0.0, 1.0),
        DisplayMode::ClipMid => ARM_WAVE_MID / 2.0, // not a blend; mark 0.45 on a 0..1 bar would be misleading
    };
    if mode == DisplayMode::Blend {
        let filled = ((frac * bar_w as f32).round() as i32).clamp(0, bar_w);
        if filled > 0 {
            fill_rect(&mut px, HUD_W, HUD_H, bar_x, bar_y, filled, bar_h, fill);
        }
        let hx = bar_x + filled;
        fill_rect(&mut px, HUD_W, HUD_H, hx - 3, bar_y - 6, 7, bar_h + 12, amber);
        for (t, label) in [(0.0, "0"), (0.5, "0.5"), (1.0, "1")] {
            let mx = bar_x + ((t * bar_w as f32).round() as i32);
            fill_rect(&mut px, HUD_W, HUD_H, mx, bar_y - 4, 2, bar_h + 8, white);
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
    } else {
        blit_text(
            &mut px,
            HUD_W,
            HUD_H,
            bar_x,
            bar_y + 6,
            "this still is a clip seek to mid, not a pose-blend weight",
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
        "-/= weight   0 pose A   5/M mid 0.5   1 pose B   [ ] pair   F front",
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
    pairs: Res<Pairs>,
    blend: Res<Blend>,
    mode: Res<Mode>,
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
    let (w, h, pixels) = render_hud(&pairs, &blend.0, mode.0, &skeleton.0);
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
    let y = -0.36;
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
    pairs: Res<Pairs>,
    blend: Res<Blend>,
    mode: Res<Mode>,
    skeleton: Res<SharedSkeleton>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<&OverlayMat, With<OverlayQuad>>,
) {
    let Ok(OverlayMat(mat_h)) = q.single() else {
        return;
    };
    let (w, h, pixels) = render_hud(&pairs, &blend.0, mode.0, &skeleton.0);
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
    skeleton: Res<SharedSkeleton>,
    mut script: ResMut<CaptureScript>,
    mut blend: ResMut<Blend>,
    mut pairs: ResMut<Pairs>,
    mut mode: ResMut<Mode>,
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
        finalize(&out.0, &asset.0, &pairs, &blend.0, &skeleton.0, &script);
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
                    CaptureOp::SetWeight(w) => {
                        blend.0.set_weight(w);
                        mode.0 = DisplayMode::Blend;
                        eprintln!("view-blend: set_weight {w:.2}");
                        script.index += 1;
                    }
                    CaptureOp::SetPair(i) => {
                        if i < pairs.items.len() {
                            pairs.index = i;
                        }
                        script.index += 1;
                    }
                    CaptureOp::ShowClipMid => {
                        mode.0 = DisplayMode::ClipMid;
                        eprintln!("view-blend: show clip mid (seek, not a blend)");
                        script.index += 1;
                    }
                    CaptureOp::ShowBlend => {
                        mode.0 = DisplayMode::Blend;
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
            let pose = current_pose(&pairs, &blend.0, mode.0, &skeleton.0);
            let hy = hand_y(&skeleton.0, &pose);
            let p = &pairs.items[pairs.index];
            let mode_s = match mode.0 {
                DisplayMode::Blend => "blend",
                DisplayMode::ClipMid => "clip_mid",
            };
            script.shots.push(CapturedShot {
                name: name.to_string(),
                weight: blend.0.weight(),
                mode: mode_s.into(),
                pair: format!("{} vs {}", p.name_a, p.name_b),
                eye: [eye.x, eye.y, eye.z],
                look_at: [rig.0.look_at.x, rig.0.look_at.y, rig.0.look_at.z],
                hand_l_y: hy,
            });
            eprintln!(
                "view-blend shot {name} mode={mode_s} weight={:.2} hand_l_y={hy:.3}",
                blend.0.weight()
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
    pairs: &Pairs,
    blend: &PoseBlend,
    skeleton: &Skeleton,
    script: &CaptureScript,
) {
    let pair = &pairs.items[pairs.index.min(pairs.items.len().saturating_sub(1))];
    let mid = character_core::blend_poses(skeleton, &pair.pose_a, &pair.pose_b, 0.5);
    let report = BlendReport {
        command: "view-blend".into(),
        asset: asset.into(),
        pair_a: pair.name_a.clone(),
        pair_b: pair.name_b.clone(),
        method: "Live Bevy window on the existing preview path. A Bevy-free core PoseBlend interpolates two existing SkeletonPoses in local space (lerp translation/scale, slerp rotation) and recomputes worlds. Official stills are reached by PoseBlend::set_weight (the same API as the live 0 / 5 / 1 keys). Weight 0 is pose A (arm_wave rest), weight 1 is pose B (arm_wave peak). Mid weight 0.5 is a real pose blend, not Timeline::seek to 0.45s. PreviewMaterialFix on. No Rapier, no PD, no L3.".into(),
        input: "Official stills are injected SetWeight / ShowClipMid through the same PoseBlend APIs as the live keys, not a human drag (Xvfb, WGPU_BACKEND=gl). Without --capture: -/= weight, 0 pose A, 5/M mid 0.5, 1 pose B, [ ] cycle pair, F front, LMB orbit.".into(),
        hand_a_y: hand_y(skeleton, &pair.pose_a),
        hand_mid_blend_y: hand_y(skeleton, &mid),
        hand_b_y: hand_y(skeleton, &pair.pose_b),
        hand_clip_mid_y: hand_y(skeleton, &pairs.clip_mid),
        shots: script.shots.clone(),
        notes: vec![
            "00 weight 0 = arm_wave rest (arms down). 01 weight 0.5 = linear local blend, arm partway up. 02 weight 1 = arm_wave peak, accepted full side raise.".into(),
            "03 compare weight 0 vs 1. 04 compare weight 0 vs 0.5 vs 1. 06 compares clip mid (seek t=0.45s) vs blend 0.5 so the mid-weight is not a timeline seek in disguise.".into(),
            "05 is the clip-mid still used in that compare, labeled as a clip seek, not a blend. [ ] in the live window also offers rest vs left_arm_push peak; official stills stay on rest vs peak.".into(),
            "First-cut only: one character, two existing poses, a weight slider. No NLE, no additive layers, no new physics.".into(),
        ],
    };
    let _ = (blend.weight(),);
    let _ = std::fs::write(
        out.join("blend-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );
    caption(&out.join("00-weight-0.png"), "blend weight=0  pose A  arm_wave rest");
    caption(
        &out.join("01-weight-0.5.png"),
        "blend weight=0.5  mid-weight local slerp  (not a clip seek)",
    );
    caption(
        &out.join("02-weight-1.png"),
        "blend weight=1  pose B  arm_wave peak  (accepted full raise)",
    );
    caption(
        &out.join("05-clip-mid.png"),
        &format!(
            "clip seek mid  t={:.2}s  (for compare; not a blend)",
            ARM_WAVE_MID
        ),
    );
    let _ = composite_side_by_side(
        &out.join("00-weight-0.png"),
        &out.join("02-weight-1.png"),
        &out.join("03-compare-0-vs-1.png"),
        "weight 0  rest",
        "weight 1  peak",
    );
    composite_triple(
        &out.join("00-weight-0.png"),
        &out.join("01-weight-0.5.png"),
        &out.join("02-weight-1.png"),
        &out.join("04-compare-0-vs-0.5-vs-1.png"),
        "weight 0",
        "weight 0.5  (blend)",
        "weight 1",
    );
    let _ = composite_side_by_side(
        &out.join("05-clip-mid.png"),
        &out.join("01-weight-0.5.png"),
        &out.join("06-compare-clip-mid-vs-blend-0.5.png"),
        "clip mid  t=0.45s  (seek)",
        "pose blend  weight=0.5",
    );
    eprintln!("view-blend stills written under {}", out.display());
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

fn composite_triple(a: &Path, b: &Path, c: &Path, dest: &Path, la: &str, lb: &str, lc: &str) {
    if !(a.exists() && b.exists() && c.exists()) {
        return;
    }
    const SCRIPT: &str = r#"
import sys
from PIL import Image, ImageDraw, ImageFont
paths = sys.argv[1:4]
dest = sys.argv[4]
labels = sys.argv[5:8]
ims = [Image.open(p).convert("RGB") for p in paths]
h = min(im.height for im in ims)
w = min(im.width for im in ims)
ims = [im.resize((w, h)) for im in ims]
bar = 28
gap = 8
canvas = Image.new("RGB", (w * 3 + gap * 2, h + bar), (28, 30, 36))
draw = ImageDraw.Draw(canvas)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 15)
except Exception:
    font = ImageFont.load_default()
x = 0
for im, lab in zip(ims, labels):
    canvas.paste(im, (x, bar))
    draw.text((x + 10, 6), lab, fill=(235, 235, 235), font=font)
    x += w + gap
canvas.save(dest)
"#;
    let _ = std::process::Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(a)
        .arg(b)
        .arg(c)
        .arg(dest)
        .arg(la)
        .arg(lb)
        .arg(lc)
        .status();
}
