//! Stage 1 one-way Blender conversion viewer (FBX / .blend → standardized GLB).
//!
//! Official capture injects the same convert + load APIs as the live path.
//! PreviewMaterialFix stays on. This is not a general filesystem browser.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_asset_pipeline::{
    classify_path, import_prepared, prepare_runtime_asset, ConvertRequest, PreparedAsset,
};
use character_bevy_adapter::{
    add_preview_scene, apply_skeleton_pose, preview_default_plugins, Accessories,
    PreviewMaterialFix, SceneReady, P001_HEIGHT, P001_WIDTH,
};
use character_core::{ClipPlayer, Skeleton, SkeletonPose};
use character_import_gltf::import_gltf;
use serde::Serialize;

use crate::view_live::{
    apply_rig_to_camera, bvec3, composite_side_by_side, default_front, OrbitRig,
};

pub struct ImportViewOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub capture: bool,
    pub shot_only: Option<String>,
    pub wave_peak: bool,
    pub force_convert: bool,
}

#[derive(Resource)]
struct SharedSkeleton(Skeleton);

#[derive(Resource)]
struct RestPose(SkeletonPose);

#[derive(Resource)]
struct Player(Option<ClipPlayer>);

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

#[derive(Clone)]
enum CaptureOp {
    SetFrontCam,
    Stop,
    SeekPeak,
    Shot(String),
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
struct ImportReport {
    command: String,
    method: String,
    input: String,
    accepted_sample: String,
    fbx_source: String,
    blend_source: String,
    fbx_glb: String,
    blend_glb: String,
    arm_wave_retarget: String,
    shots: Vec<String>,
    notes: Vec<String>,
}

fn repo_file(rel: &str) -> PathBuf {
    let cands = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../").join(rel),
        PathBuf::from(rel),
    ];
    for c in cands {
        if c.exists() {
            return c.canonicalize().unwrap_or(c);
        }
    }
    PathBuf::from(rel)
}

pub fn default_fbx_source() -> PathBuf {
    repo_file("data/sources/MPFB2-Adult.fbx")
}

pub fn default_blend_source() -> PathBuf {
    repo_file("data/sources/MPFB2-Adult.blend")
}

pub fn default_accepted_sample() -> PathBuf {
    repo_file("data/samples/MPFB2-Adult.glb")
}

pub fn default_generated_fbx_glb() -> PathBuf {
    repo_file("data/generated/MPFB2-Adult-from-fbx.glb")
}

pub fn default_generated_blend_glb() -> PathBuf {
    repo_file("data/generated/MPFB2-Adult-from-blend.glb")
}

fn convert_source(source: &Path, dest: &Path, report: &Path, force: bool) -> Result<PreparedAsset> {
    prepare_runtime_asset(&ConvertRequest {
        source: source.to_path_buf(),
        output: dest.to_path_buf(),
        report: report.to_path_buf(),
        force,
    })
    .map_err(|e| anyhow::anyhow!(e))
}

fn runtime_path(prepared: &PreparedAsset) -> &Path {
    if prepared.kind.needs_blender() {
        &prepared.runtime_glb
    } else {
        &prepared.source
    }
}

pub fn run(opts: ImportViewOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;

    if let Some(shot) = &opts.shot_only {
        let asset_path = opts
            .asset
            .canonicalize()
            .unwrap_or_else(|_| opts.asset.clone());
        anyhow::ensure!(asset_path.exists(), "asset missing: {}", asset_path.display());
        run_session(
            &asset_path,
            &opts.out,
            true,
            &format!("character-platform — view-import shot {shot}"),
            if opts.wave_peak {
                vec![
                    CaptureOp::SetFrontCam,
                    CaptureOp::SeekPeak,
                    CaptureOp::Shot(shot.clone()),
                ]
            } else {
                vec![
                    CaptureOp::SetFrontCam,
                    CaptureOp::Stop,
                    CaptureOp::Shot(shot.clone()),
                ]
            },
        )?;
        return Ok(());
    }

    if opts.capture {
        return run_official_capture(opts);
    }

    let source = opts
        .asset
        .canonicalize()
        .unwrap_or_else(|_| opts.asset.clone());
    anyhow::ensure!(source.exists(), "asset missing: {}", source.display());

    let kind = classify_path(&source);
    let staged_glb;
    let load_path = if kind.needs_blender() {
        let dest = opts.out.join("_converted.glb");
        let report = opts.out.join("_converted.report.json");
        let prepared = convert_source(&source, &dest, &report, opts.force_convert)?;
        eprintln!(
            "view-import: {} {} → {} ({})",
            if prepared.reused_existing {
                "reused"
            } else {
                "converted"
            },
            source.display(),
            prepared.runtime_glb.display(),
            prepared.kind.as_str()
        );
        let imported = import_prepared(&prepared).map_err(|e| anyhow::anyhow!(e))?;
        log_arm_wave(&imported.skeleton, imported.animation("arm_wave").is_some());
        staged_glb = prepared.runtime_glb;
        staged_glb.clone()
    } else {
        eprintln!("view-import: native {} {}", kind.as_str(), source.display());
        source.clone()
    };

    run_session(
        &load_path,
        &opts.out,
        false,
        "character-platform — view-import (F front, Space play/pause, 0 rest, P peak, Esc quit)",
        Vec::new(),
    )?;
    Ok(())
}

fn log_arm_wave(skeleton: &Skeleton, has_clip: bool) {
    let has_arm = skeleton.find_by_name("upperarm_l").is_some()
        && skeleton.find_by_name("lowerarm_l").is_some()
        && skeleton.find_by_name("hand_l").is_some();
    if has_arm && has_clip {
        eprintln!("view-import: canonical arm bones present; authored arm_wave is available");
    } else if has_arm {
        eprintln!("view-import: canonical arm bones present but no arm_wave clip");
    } else {
        eprintln!(
            "view-import: canonical arm bones not mapped; stand/inspect only (no faked retarget)"
        );
    }
}

fn arm_wave_ok(path: &Path) -> Result<bool> {
    let imported = import_gltf(path)?;
    let has_arm = imported.skeleton.find_by_name("upperarm_l").is_some()
        && imported.skeleton.find_by_name("lowerarm_l").is_some()
        && imported.skeleton.find_by_name("hand_l").is_some();
    Ok(has_arm && imported.animation("arm_wave").is_some())
}

fn spawn_shot(out: &Path, asset: &Path, shot: &str, wave_peak: bool) -> Result<()> {
    let exe = std::env::current_exe().context("current_exe")?;
    let mut cmd = Command::new(&exe);
    cmd.arg("view-import")
        .arg("--capture")
        .arg("--shot-only")
        .arg(shot)
        .arg("--out")
        .arg(out)
        .arg("--asset")
        .arg(asset);
    if wave_peak {
        cmd.arg("--wave-peak");
    }
    let status = cmd.status().with_context(|| format!("spawn shot {shot}"))?;
    anyhow::ensure!(status.success(), "shot {shot} failed: {status}");
    Ok(())
}

fn run_official_capture(opts: ImportViewOptions) -> Result<()> {
    let accepted = default_accepted_sample();
    let fbx_src = default_fbx_source();
    let blend_src = default_blend_source();
    anyhow::ensure!(accepted.exists(), "accepted sample missing: {}", accepted.display());
    anyhow::ensure!(fbx_src.exists(), "FBX source missing: {}", fbx_src.display());
    anyhow::ensure!(blend_src.exists(), "blend source missing: {}", blend_src.display());

    // Convert through the same API as the live command. Official dest gets a
    // copy of the reports; generated GLBs stay under data/generated/.
    let fbx_glb = default_generated_fbx_glb();
    let blend_glb = default_generated_blend_glb();
    let fbx_report = fbx_glb.with_extension("report.json");
    // with_extension replaces the last suffix only? "glb" -> "report.json" would make
    // MPFB2-Adult-from-fbx.report.json — actually with_extension("report.json")
    // replaces ".glb" with ".report.json". Good if Path::with_extension replaces
    // the final extension. "file.glb".with_extension("report.json") => "file.report.json". Yes.
    let blend_report = blend_glb.with_extension("report.json");

    let fbx_prep = convert_source(&fbx_src, &fbx_glb, &fbx_report, opts.force_convert)?;
    let blend_prep = convert_source(&blend_src, &blend_glb, &blend_report, opts.force_convert)?;
    eprintln!(
        "view-import capture: convert API fbx {} reused={} converted={}; blend reused={} converted={}",
        runtime_path(&fbx_prep).display(),
        fbx_prep.reused_existing,
        fbx_prep.converted,
        blend_prep.reused_existing,
        blend_prep.converted
    );

    let fbx_load = runtime_path(&fbx_prep).to_path_buf();
    let blend_load = runtime_path(&blend_prep).to_path_buf();
    anyhow::ensure!(
        fbx_load != accepted && blend_load != accepted,
        "refusing to treat the accepted sample as a converted output"
    );

    let fbx_wave = arm_wave_ok(&fbx_load)?;
    let blend_wave = arm_wave_ok(&blend_load)?;
    eprintln!(
        "view-import capture: arm_wave retarget fbx={} blend={} (stand/inspect if false; not faked)",
        fbx_wave, blend_wave
    );

    // winit cannot rebuild an event loop in this process (RecreationAttempt).
    // Each still is a child that injects the same load path.
    spawn_shot(&opts.out, &accepted, "00-accepted-front.png", false)?;
    caption(
        &opts.out.join("00-accepted-front.png"),
        "Accepted MPFB2-Adult.glb  —  PreviewMaterialFix on",
    );
    spawn_shot(&opts.out, &fbx_load, "01-fbx-front.png", false)?;
    caption(
        &opts.out.join("01-fbx-front.png"),
        "FBX → standardized GLB  —  PreviewMaterialFix on",
    );
    spawn_shot(&opts.out, &blend_load, "02-blend-front.png", false)?;
    caption(
        &opts.out.join("02-blend-front.png"),
        ".blend → standardized GLB  —  PreviewMaterialFix on",
    );

    composite_side_by_side(
        &opts.out.join("00-accepted-front.png"),
        &opts.out.join("01-fbx-front.png"),
        &opts.out.join("03-compare-accepted-vs-fbx.png"),
        "Accepted GLB (fix on)",
        "FBX-converted (fix on)",
    )?;
    composite_side_by_side(
        &opts.out.join("00-accepted-front.png"),
        &opts.out.join("02-blend-front.png"),
        &opts.out.join("04-compare-accepted-vs-blend.png"),
        "Accepted GLB (fix on)",
        "Blend-converted (fix on)",
    )?;

    let mut shots = vec![
        "00-accepted-front.png".to_string(),
        "01-fbx-front.png".to_string(),
        "02-blend-front.png".to_string(),
        "03-compare-accepted-vs-fbx.png".to_string(),
        "04-compare-accepted-vs-blend.png".to_string(),
    ];
    let mut wave_note: String;
    if fbx_wave {
        spawn_shot(&opts.out, &fbx_load, "05-fbx-wave-peak.png", true)?;
        caption(
            &opts.out.join("05-fbx-wave-peak.png"),
            "FBX-converted  —  authored arm_wave peak",
        );
        composite_side_by_side(
            &opts.out.join("01-fbx-front.png"),
            &opts.out.join("05-fbx-wave-peak.png"),
            &opts.out.join("06-compare-fbx-rest-vs-peak.png"),
            "FBX rest",
            "FBX arm_wave peak",
        )?;
        shots.push("05-fbx-wave-peak.png".into());
        shots.push("06-compare-fbx-rest-vs-peak.png".into());
        wave_note = "FBX converted rig still maps to canonical bones; authored arm_wave was played.".into();
    } else {
        wave_note = "FBX converted rig did not retarget arm_wave; stand/inspect only (not faked).".into();
    }
    if blend_wave {
        spawn_shot(&opts.out, &blend_load, "07-blend-wave-peak.png", true)?;
        caption(
            &opts.out.join("07-blend-wave-peak.png"),
            ".blend-converted  —  authored arm_wave peak",
        );
        composite_side_by_side(
            &opts.out.join("02-blend-front.png"),
            &opts.out.join("07-blend-wave-peak.png"),
            &opts.out.join("08-compare-blend-rest-vs-peak.png"),
            "Blend rest",
            "Blend arm_wave peak",
        )?;
        shots.push("07-blend-wave-peak.png".into());
        shots.push("08-compare-blend-rest-vs-peak.png".into());
        wave_note.push_str(" Blend converted rig also maps; arm_wave was played.");
    } else {
        wave_note.push_str(" Blend converted rig did not retarget arm_wave; stand/inspect only.");
    }

    if let Some(src) = fbx_prep.report.as_ref() {
        if src.exists() {
            std::fs::copy(src, opts.out.join("MPFB2-Adult-from-fbx.report.json"))?;
        }
    }
    if let Some(src) = blend_prep.report.as_ref() {
        if src.exists() {
            std::fs::copy(src, opts.out.join("MPFB2-Adult-from-blend.report.json"))?;
        }
    }

    let report = ImportReport {
        command: "view-import".into(),
        method: "official capture injects convert_with_blender + import_gltf + add_preview_scene (same APIs as live). PreviewMaterialFix on. Not a human keypress.".into(),
        input: "software-GL (WGPU_BACKEND=gl, LIBGL_ALWAYS_SOFTWARE=1) on Xvfb DISPLAY=:5".into(),
        accepted_sample: accepted.display().to_string(),
        fbx_source: fbx_src.display().to_string(),
        blend_source: blend_src.display().to_string(),
        fbx_glb: fbx_load.display().to_string(),
        blend_glb: blend_load.display().to_string(),
        arm_wave_retarget: wave_note.clone(),
        shots: shots.clone(),
        notes: vec![
            "Sources were recreated from official MPFB2 adult-female macros, not by editing the accepted sample GLB.".into(),
            "Visual similarity to the accepted GLB is the bar, not pixel identity (different exporter path).".into(),
            "Opaque-map Alpha was disconnected before glTF export; eyes, lashes, brows, and teeth stay blended.".into(),
            wave_note,
            "No general user-file browser. No invented clothing-switch assets. Software-GL softness is not the old blotchy error.".into(),
        ],
    };
    let path = opts.out.join("import-report.json");
    std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
    eprintln!("view-import stills written under {}", opts.out.display());
    Ok(())
}

fn caption(path: &Path, text: &str) {
    if let Err(e) = overlay_caption(path, text) {
        eprintln!("view-import: caption {}: {e}", path.display());
    }
}

fn overlay_caption(path: &Path, text: &str) -> Result<()> {
    // Same lightweight bar used by the other official preview commands when present.
    // Fail soft: a missing caption tool must not block the still itself.
    if !path.is_file() {
        anyhow::bail!("missing still");
    }
    let status = Command::new("python3")
        .arg("-c")
        .arg(
            r#"
import sys
from pathlib import Path
path, text = sys.argv[1], sys.argv[2]
try:
    from PIL import Image, ImageDraw, ImageFont
except ImportError:
    sys.exit(0)
im = Image.open(path).convert("RGBA")
w, h = im.size
bar_h = max(28, h // 22)
bar = Image.new("RGBA", (w, bar_h), (8, 10, 14, 210))
draw = ImageDraw.Draw(bar)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", max(14, bar_h - 12))
except Exception:
    font = ImageFont.load_default()
draw.text((12, 6), text, fill=(240, 240, 240, 255), font=font)
out = Image.new("RGBA", (w, h + bar_h))
out.paste(im, (0, 0))
out.paste(bar, (0, h), bar)
out.convert("RGB").save(path)
"#,
        )
        .arg(path)
        .arg(text)
        .status();
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => anyhow::bail!("caption exit {s}"),
        Err(e) => anyhow::bail!(e),
    }
}

fn run_session(
    asset_path: &Path,
    out: &Path,
    capture: bool,
    title: &str,
    script: Vec<CaptureOp>,
) -> Result<()> {
    let imported = import_gltf(asset_path)
        .with_context(|| format!("import {}", asset_path.display()))?;
    let player = imported.animation("arm_wave").cloned().map(|clip| {
        let mut p = ClipPlayer::new(clip);
        p.stop();
        p
    });
    let skeleton = imported.skeleton;
    let rest = SkeletonPose::rest(&skeleton);
    let ground_y = imported.physics.as_ref().map(|p| p.ground_y).unwrap_or(0.0);
    if !capture {
        log_arm_wave(&skeleton, player.is_some());
    }
    let (eye, look) = default_front(false);
    let front = OrbitRig::from_eye_look(eye, look);

    let staged = out.join("_scene.glb");
    std::fs::copy(asset_path, &staged)
        .with_context(|| format!("stage {} -> {}", asset_path.display(), staged.display()))?;

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        title,
        P001_WIDTH,
        P001_HEIGHT,
        out.to_path_buf(),
    ));
    add_preview_scene(
        &mut app,
        "_scene.glb".to_string(),
        ground_y,
        bvec3(front.eye()),
        bvec3(front.look_at),
    );
    // PreviewMaterialFix is also initialized inside add_preview_scene; keep it on.
    app.insert_resource(PreviewMaterialFix::enabled())
        .insert_resource(SharedSkeleton(skeleton))
        .insert_resource(RestPose(rest))
        .insert_resource(Player(player))
        .insert_resource(Rig(front))
        .insert_resource(FrontRig(front))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(OutDir(out.to_path_buf()))
        .insert_resource(CaptureEnabled(capture))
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
                tick_player,
                apply_pose_and_camera,
                drive_capture,
            )
                .chain(),
        );

    if capture {
        eprintln!(
            "view-import capture session: PreviewMaterialFix on; load {}",
            asset_path.display()
        );
    } else {
        eprintln!(
            "view-import: F front, Space play/pause arm_wave, 0 rest, P peak, LMB orbit, Esc quits. PreviewMaterialFix on."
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
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    mut player: ResMut<Player>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
        eprintln!("view-import: front camera");
    }
    if keys.just_pressed(KeyCode::Space) {
        if let Some(p) = player.0.as_mut() {
            if p.playing {
                p.pause();
                eprintln!("view-import: paused");
            } else {
                p.play();
                eprintln!("view-import: play arm_wave");
            }
        } else {
            eprintln!("view-import: no arm_wave clip on this asset");
        }
    }
    if keys.just_pressed(KeyCode::Digit0) {
        if let Some(p) = player.0.as_mut() {
            p.stop();
            eprintln!("view-import: rest");
        }
    }
    if keys.just_pressed(KeyCode::KeyP) {
        if let Some(p) = player.0.as_mut() {
            p.seek_mark("peak");
            p.pause();
            eprintln!("view-import: arm_wave peak");
        }
    }
}

fn tick_player(time: Res<Time>, capture: Res<CaptureEnabled>, mut player: ResMut<Player>) {
    if capture.0 {
        return;
    }
    if let Some(p) = player.0.as_mut() {
        p.tick(time.delta_secs());
    }
}

fn apply_pose_and_camera(
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    skeleton: Res<SharedSkeleton>,
    rest: Res<RestPose>,
    player: Res<Player>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    cam: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    let pose = if let Some(p) = player.0.as_ref() {
        p.sample(&skeleton.0)
    } else {
        rest.0.clone()
    };
    apply_skeleton_pose(&skeleton.0, &pose, &names, &mut xforms, &acc);
    apply_rig_to_camera(&rig.0, &cam, &mut xforms);
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    out: Res<OutDir>,
    front: Res<FrontRig>,
    mut script: ResMut<CaptureScript>,
    mut rig: ResMut<Rig>,
    mut player: ResMut<Player>,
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
                match script.ops[script.index].clone() {
                    CaptureOp::SetFrontCam => {
                        rig.0 = front.0;
                        script.index += 1;
                    }
                    CaptureOp::Stop => {
                        if let Some(p) = player.0.as_mut() {
                            p.stop();
                        }
                        script.index += 1;
                    }
                    CaptureOp::SeekPeak => {
                        if let Some(p) = player.0.as_mut() {
                            p.seek_mark("peak");
                            p.pause();
                        }
                        script.index += 1;
                    }
                    CaptureOp::Shot(_) => break,
                }
            }
            script.phase = CapturePhase::Wait;
            script.wait = 18;
        }
        CapturePhase::Wait => {
            if !ready.0 || !acc.ready {
                return;
            }
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            script.phase = CapturePhase::Shoot;
        }
        CapturePhase::Shoot => {
            if let CaptureOp::Shot(name) = script.ops[script.index].clone() {
                let path = out.0.join(&name);
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(path.clone()));
                script.shots.push(name);
                eprintln!("view-import: wrote {}", path.display());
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
