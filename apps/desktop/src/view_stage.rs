//! First multi-character staging: Vita and MPFB2 visible at the same time
//! in one live window. Placement and framing only — not physics coupling,
//! not a second Rapier world, and not CharacterSwitcher (nothing is despawned).
//!
//! Click-to-select (`view-stage-pick`) uses the Bevy-free `pick_figure`
//! mesh/volume ray against each placed instance. Official stills inject a
//! screen click that is unprojected through the same camera path as a live
//! Ctrl+LMB, then that world ray is passed to `pick_figure`. This is not
//! `CharacterStage::select("mpfb2")` alone, and not a human click (Xvfb).
//!
//! Stage save/load (`view-stage-project`) uses a Bevy-free `StageProject`
//! document (`kind: "stage"`). Schema 2 adds per-figure visibility and morph
//! weights; schema 1 files still load (missing fields mean show-all / morph
//! reset). This is not a single-character CharacterProject (schema 1 or 2);
//! new saves must not rewrite those accepted files or the accepted schema 1
//! stage-project.json. Official stills inject Save/Load/Hide/SetWeight/
//! ShowAll/Reset through the same functions as the live keys.
//!
//! Stage recording (`view-stage-record`) records a short kinematic take on
//! this same window: one figure plays, the other stays put. A Bevy-free
//! `StageRecording` (`kind: "stage-clip"`) stores placements and each
//! figure's sampled pose. Playback restores those stored poses, not only by
//! reticking a blank Vita player. Official stills inject Record/Stop/Play/
//! Export through the same functions as the live R/T/P/E keys.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::mesh::morph::{MeshMorphWeights, MorphWeights};
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_bevy_adapter::{
    apply_accessories, preview_default_plugins, tf_from_core, Accessories, StillJob, P001_HEIGHT,
    P001_WIDTH,
};
use character_core::{
    figure_aim_point, is_accepted_character_project_path, is_accepted_stage_project_path,
    pick_figure, CharacterStage, ClipPlayer, FigureRef, MorphController, PartVisibility,
    PickMesh, PickRay, ProjectCamera, Skeleton, StageFigureState, StageProject,
    Vec3 as CoreVec3, ARM_WAVE_MID, ARM_WAVE_PEAK,
};
use character_import_gltf::{extract_pick_meshes, import_gltf};
use character_recording::{
    is_accepted_clip_recording_path, StageFigureSample, StageRecording,
};
use serde::Serialize;

use crate::view_adjust::PoseEditor;
use crate::view_live::{apply_rig_to_camera, bvec3, composite_side_by_side, OrbitRig};
use crate::view_switch::{default_mpfb2_path, default_vita_path};

/// Modest uncaptioned export grid: rest, in-betweens, mid (0.45 s), peak (0.90 s).
const STAGE_RECORD_SAMPLE_TIMES: &[f32] = &[0.00, 0.15, 0.30, 0.45, 0.60, 0.75, 0.90];

pub struct StageViewOptions {
    pub out: PathBuf,
    pub capture: bool,
    /// Official click-to-select script and report (`view-stage-pick`).
    pub pick: bool,
    /// Official stage save/load script and report (`view-stage-project`).
    pub project: bool,
    /// Stage project file (default: `<out>/stage-project.json`).
    pub project_file: PathBuf,
    /// Schema 2 official script: also restore per-figure visibility and morph.
    pub project_r2: bool,
    /// Official stage kinematic recording script (`view-stage-record`).
    pub record: bool,
    /// Stage recording file (default: `<out>/stage-recording.json`).
    pub record_file: PathBuf,
}

#[derive(Component, Clone, Debug)]
struct StageActor {
    id: String,
}

#[derive(Resource)]
struct Actors {
    vita: ActorState,
    mpfb2: ActorState,
}

struct ActorState {
    id: String,
    root: Entity,
    skeleton: Skeleton,
    editor: PoseEditor,
    player: ClipPlayer,
    accessories: Accessories,
    parts: PartVisibility,
    morphs: MorphController,
}

#[derive(Resource)]
struct Stage(CharacterStage);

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
struct RotateAxis(CoreVec3);

#[derive(Resource)]
struct OutDir(PathBuf);

#[derive(Resource)]
struct ProjectPath(PathBuf);

#[derive(Resource)]
struct CaptureEnabled(bool);

#[derive(Resource)]
struct StageRecordMode(bool);

#[derive(Resource)]
struct StageRecordState {
    rec_path: PathBuf,
    hand_index: usize,
    sample_times: Vec<f32>,
    active: bool,
    recording: StageRecording,
    playback_playing: bool,
    playback_index: usize,
    playback_wait: f32,
    export_pending: Vec<(usize, PathBuf)>,
    export_wait: u32,
    export_shooting: bool,
}

#[derive(Resource)]
struct FigureMeshes {
    vita: Vec<PickMesh>,
    mpfb2: Vec<PickMesh>,
}

#[derive(Resource)]
struct StageReady(bool);

#[derive(Component)]
struct StageMarker;

#[derive(Component)]
struct SceneProp;

#[derive(Clone, Copy)]
enum CaptureOp {
    Select(&'static str),
    SetRigFront,
    /// Aim at this character, unproject through the live camera, run pick_figure.
    PickAim(&'static str),
    RotateSelected { axis: CoreVec3, angle_rad: f32 },
    Orbit { dyaw: f32, dpitch: f32 },
    ResetAll,
    Hide(&'static str),
    SetWeight(&'static str, f32),
    ShowAll,
    ResetMorph,
    Save,
    Load,
    RecordStart,
    PlayUntil(f32),
    RecordStop,
    LoadRecording,
    ApplySample(&'static str),
    ExportAll,
    Shot(&'static str),
}

#[derive(Resource)]
struct CaptureScript {
    ops: Vec<CaptureOp>,
    index: usize,
    wait: u32,
    phase: CapturePhase,
    shots: Vec<CapturedShot>,
    pick: bool,
    picks: Vec<FigurePickRecord>,
    pick_retries: u32,
    project: bool,
    project_r2: bool,
    project_file: PathBuf,
    save_reload_bit_identical: Option<bool>,
    record: bool,
    record_file: PathBuf,
    export_index: usize,
    live_vs_playback_peak: Option<bool>,
    export_vs_live_peak: Option<bool>,
    vita_mid_hand_y: Option<f32>,
    vita_peak_hand_y: Option<f32>,
}

#[derive(Clone, Serialize)]
struct FigurePickRecord {
    expected: String,
    character_id: String,
    method: String,
    t: f32,
    point: [f32; 3],
    screen: [f32; 2],
    used_viewport_unproject: bool,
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
    vita_pose: String,
    mpfb2_pose: String,
    eye: [f32; 3],
}

#[derive(Serialize)]
struct StageReport {
    command: String,
    method: String,
    input: String,
    placements: Vec<StagePlacementReport>,
    selected_for_adjust: String,
    adjustment: String,
    shots: Vec<CapturedShot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    picks: Vec<FigurePickRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_schema_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_selected: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_camera: Option<ProjectCamera>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save_reload_bit_identical: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording_schema_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording_samples: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vita_mid_hand_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vita_peak_hand_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    live_vs_playback_peak_bit_identical: Option<bool>,
    notes: Vec<String>,
}

#[derive(Serialize)]
#[derive(Clone)]
struct StagePlacementReport {
    character_id: String,
    translation: [f32; 3],
    yaw_deg: f32,
}

pub fn run(opts: StageViewOptions) -> Result<()> {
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

    let vita_asset = import_gltf(&vita_src)?;
    let mpfb2_asset = import_gltf(&mpfb2_src)?;
    let vita_clip = vita_asset
        .animation("arm_wave")
        .cloned()
        .context("Vita has no arm_wave")?;
    let mpfb2_clip = mpfb2_asset
        .animation("arm_wave")
        .cloned()
        .context("MPFB2 has no arm_wave")?;

    let mut stage = CharacterStage::vita_mpfb2_side_by_side();
    // Shared floor at y=0: lift each root so its authored ground meets the plane.
    if let Some(p) = vita_asset.physics.as_ref() {
        if let Some(pl) = stage
            .placements
            .iter_mut()
            .find(|pl| pl.character_id == "vita")
        {
            pl.translation[1] = -p.ground_y;
        }
    }
    if let Some(p) = mpfb2_asset.physics.as_ref() {
        if let Some(pl) = stage
            .placements
            .iter_mut()
            .find(|pl| pl.character_id == "mpfb2")
        {
            pl.translation[1] = -p.ground_y;
        }
    }

    // Front camera on -Z looks at the pair; pulled back so both full figures fit.
    let look = CoreVec3::new(0.0, 1.00, 0.0);
    let eye = CoreVec3::new(0.0, 1.35, -4.30);
    let front = OrbitRig::from_eye_look(eye, look);

    let vita_meshes = extract_pick_meshes(&vita_src)
        .with_context(|| format!("extract_pick_meshes {}", vita_src.display()))?;
    let mpfb2_meshes = extract_pick_meshes(&mpfb2_src)
        .with_context(|| format!("extract_pick_meshes {}", mpfb2_src.display()))?;
    eprintln!(
        "view-stage: pick meshes vita={} mpfb2={}",
        vita_meshes.len(),
        mpfb2_meshes.len()
    );

    let listing = {
        let mut s = String::from("# Multi-character stage (placement only)\n");
        s.push_str("# Vita (left, faces -Z) and MPFB2 (right, yaw 180 so she also faces -Z).\n");
        s.push_str("# Select a character, then adjust or play; the other stays put.\n");
        s.push_str("# Live: Ctrl+LMB picks a figure (mesh ray, volume fallback). Unmodified LMB orbits.\n\n");
        for (i, p) in stage.placements.iter().enumerate() {
            s.push_str(&format!(
                "{:2}  {:<8}  translation {:?}  yaw {:.1}°\n",
                i,
                p.character_id,
                p.translation,
                p.yaw.to_degrees()
            ));
        }
        s
    };
    std::fs::write(opts.out.join("stage.txt"), &listing)?;

    let mut project_file = if opts.project_file.as_os_str().is_empty() {
        opts.out.join("stage-project.json")
    } else {
        opts.project_file.clone()
    };
    if is_accepted_character_project_path(&project_file)
        || is_accepted_stage_project_path(&project_file)
    {
        let scratch = if opts.project_r2 {
            "/workspace/character-platform-preview-p001-stage-project-r2-scratch"
        } else {
            "/workspace/character-platform-preview-p001-stage-project-scratch"
        };
        eprintln!(
            "view-stage: refusing project path {} (accepted project); using scratch file",
            project_file.display()
        );
        project_file = PathBuf::from(scratch).join("stage-project.json");
    }

    let mut record_file = if opts.record_file.as_os_str().is_empty() {
        opts.out.join("stage-recording.json")
    } else {
        opts.record_file.clone()
    };
    if opts.record
        && (is_accepted_clip_recording_path(&record_file)
            || is_accepted_character_project_path(&record_file)
            || is_accepted_stage_project_path(&record_file))
    {
        eprintln!(
            "view-stage: refusing recording path {} (accepted file); using scratch file",
            record_file.display()
        );
        record_file = PathBuf::from(
            "/workspace/character-platform-preview-p001-stage-record-scratch",
        )
        .join("stage-recording.json");
    }
    if opts.record {
        std::fs::create_dir_all(opts.out.join("frames"))?;
    }

    let script = if opts.record {
        vec![
            CaptureOp::Select("vita"),
            CaptureOp::SetRigFront,
            CaptureOp::Shot("00-rest-front.png"),
            CaptureOp::RecordStart,
            CaptureOp::PlayUntil(ARM_WAVE_MID),
            CaptureOp::Shot("01-mid-vita-raise-front.png"),
            CaptureOp::PlayUntil(ARM_WAVE_PEAK),
            CaptureOp::Shot("_uncaptioned-live-peak.png"),
            CaptureOp::RecordStop,
            CaptureOp::LoadRecording,
            CaptureOp::ExportAll,
            CaptureOp::ResetAll,
            CaptureOp::LoadRecording,
            CaptureOp::ApplySample("peak"),
            CaptureOp::Shot("_uncaptioned-playback-peak.png"),
        ]
    } else if opts.project_r2 {
        vec![
            CaptureOp::Select("vita"),
            CaptureOp::SetRigFront,
            CaptureOp::Hide("hair"),
            CaptureOp::SetWeight("Blink", 1.0),
            CaptureOp::Save,
            CaptureOp::Shot("00-saved-vita-bald-blink-front.png"),
            CaptureOp::ShowAll,
            CaptureOp::ResetMorph,
            CaptureOp::ResetAll,
            CaptureOp::Select("mpfb2"),
            CaptureOp::SetRigFront,
            CaptureOp::Shot("01-away-show-all-mpfb2-selected.png"),
            CaptureOp::Load,
            CaptureOp::Shot("02-reloaded-vita-bald-blink-front.png"),
        ]
    } else if opts.project {
        vec![
            CaptureOp::Select("mpfb2"),
            CaptureOp::SetRigFront,
            CaptureOp::RotateSelected {
                axis: CoreVec3::Z,
                angle_rad: -80.0_f32.to_radians(),
            },
            CaptureOp::Orbit {
                dyaw: 50.0_f32.to_radians(),
                dpitch: 0.0,
            },
            CaptureOp::Save,
            CaptureOp::Shot("00-saved-mpfb2-raised-orbit.png"),
            CaptureOp::ResetAll,
            CaptureOp::Select("vita"),
            CaptureOp::SetRigFront,
            CaptureOp::Shot("01-away-vita-rest-front.png"),
            CaptureOp::Load,
            CaptureOp::Shot("02-reloaded-mpfb2-raised-orbit.png"),
        ]
    } else if opts.pick {
        vec![
            CaptureOp::Select("vita"),
            CaptureOp::SetRigFront,
            CaptureOp::Shot("00-both-rest-vita-selected.png"),
            CaptureOp::PickAim("mpfb2"),
            CaptureOp::Shot("01-picked-mpfb2.png"),
            CaptureOp::RotateSelected {
                axis: CoreVec3::Z,
                angle_rad: -80.0_f32.to_radians(),
            },
            CaptureOp::Shot("02-mpfb2-arm-dropped.png"),
        ]
    } else {
        vec![
            CaptureOp::Select("vita"),
            CaptureOp::SetRigFront,
            CaptureOp::Shot("00-both-rest-front.png"),
            CaptureOp::Select("vita"),
            CaptureOp::RotateSelected {
                axis: CoreVec3::Z,
                angle_rad: -80.0_f32.to_radians(),
            },
            CaptureOp::Shot("01-vita-arm-dropped-front.png"),
            CaptureOp::Orbit {
                dyaw: 50.0_f32.to_radians(),
                dpitch: 0.0,
            },
            CaptureOp::Shot("02-pair-orbit.png"),
        ]
    };

    let vita_skel = vita_asset.skeleton.clone();
    let mpfb2_skel = mpfb2_asset.skeleton.clone();
    let vita_hand = vita_skel
        .find_by_name("hand_l")
        .context("Vita has no hand_l")?;
    let vita_hand_index = vita_hand.id.index();
    if opts.record {
        let rest_y = character_core::SkeletonPose::rest(&vita_skel).worlds[vita_hand_index]
            .translation
            .y;
        let mut probe = ClipPlayer::new(vita_clip.clone());
        probe.seek_mark("mid");
        let mid_y = probe.sample(&vita_skel).worlds[vita_hand_index].translation.y;
        probe.seek_mark("peak");
        let peak_y = probe.sample(&vita_skel).worlds[vita_hand_index].translation.y;
        eprintln!(
            "view-stage-record: Vita arm_wave left hand y rest {:.3} mid@{:.2}s {:.3} peak@{:.2}s {:.3} (peak dy {:.1} cm)",
            rest_y,
            ARM_WAVE_MID,
            mid_y,
            ARM_WAVE_PEAK,
            peak_y,
            (peak_y - rest_y) * 100.0
        );
        if peak_y - rest_y < 0.15 {
            anyhow::bail!(
                "authored arm_wave peak does not raise Vita's left hand enough (dy {:.3} m); refusing a half-raise",
                peak_y - rest_y
            );
        }
    }
    let vita_parts = PartVisibility::from_primitives(&vita_asset.mesh_primitives);
    let mpfb2_parts = PartVisibility::from_primitives(&mpfb2_asset.mesh_primitives);
    let vita_morphs = MorphController::from_catalog(vita_asset.morphs.clone());
    let mpfb2_morphs = MorphController::from_catalog(mpfb2_asset.morphs.clone());
    let vita_placement = stage.placement("vita").unwrap().clone();
    let mpfb2_placement = stage.placement("mpfb2").unwrap().clone();

    let mut app = App::new();
    let title = if opts.record {
        "character-platform — view-stage-record (R record, T stop, P play back, E export, Space play selected, LMB orbit, Esc quit)"
    } else if opts.project_r2 {
        "character-platform — view-stage-project-r2 (S/L save/load, H hide hair, B Blink, A show all, K reset morph, [ ] select, LMB orbit, Esc quit)"
    } else if opts.project {
        "character-platform — view-stage-project (S/L save/load stage, [ ] select, LMB orbit, Esc quit)"
    } else if opts.pick {
        "character-platform — view-stage-pick (Ctrl+LMB pick figure, [ ] fallback, -/= rotate selected, LMB orbit, Esc quit)"
    } else {
        "character-platform — view-stage (Ctrl+LMB pick figure, S/L save/load, [ ] select, 1/2 Vita/MPFB2, LMB orbit, Esc quit)"
    };
    app.add_plugins(preview_default_plugins(
        title,
        P001_WIDTH,
        P001_HEIGHT,
        opts.out.clone(),
    ));
    app.insert_resource(ClearColor(Color::srgb(0.16, 0.17, 0.20)))
        .insert_resource(AmbientLight {
            color: Color::WHITE,
            brightness: 400.0,
            affects_lightmapped_meshes: true,
        })
        .insert_resource(Stage(stage))
        .insert_resource(Rig(front))
        .insert_resource(FrontRig(front))
        .insert_resource(Pointer {
            orbit_down: false,
            pan_down: false,
        })
        .insert_resource(RotateAxis(CoreVec3::Z))
        .insert_resource(OutDir(opts.out.clone()))
        .insert_resource(ProjectPath(project_file.clone()))
        .insert_resource(CaptureEnabled(opts.capture))
        .insert_resource(FigureMeshes {
            vita: vita_meshes,
            mpfb2: mpfb2_meshes,
        })
        .insert_resource(StageReady(false))
        .insert_resource(CaptureScript {
            ops: script,
            index: 0,
            wait: 0,
            phase: CapturePhase::Apply,
            shots: Vec::new(),
            pick: opts.pick,
            picks: Vec::new(),
            pick_retries: 0,
            project: opts.project || opts.project_r2,
            project_r2: opts.project_r2,
            project_file: project_file.clone(),
            save_reload_bit_identical: None,
            record: opts.record,
            record_file: record_file.clone(),
            export_index: 0,
            live_vs_playback_peak: None,
            export_vs_live_peak: None,
            vita_mid_hand_y: None,
            vita_peak_hand_y: None,
        })
        .insert_resource(StageRecordMode(opts.record))
        .insert_resource(StageRecordState {
            rec_path: record_file.clone(),
            hand_index: vita_hand_index,
            sample_times: STAGE_RECORD_SAMPLE_TIMES.to_vec(),
            active: false,
            recording: StageRecording::new(
                Vec::new(),
                "vita",
                "vita",
                "arm_wave",
                0.0,
                ARM_WAVE_PEAK,
            ),
            playback_playing: false,
            playback_index: 0,
            playback_wait: 0.0,
            export_pending: Vec::new(),
            export_wait: 0,
            export_shooting: false,
        })
        .add_systems(Startup, {
            let vita_gltf = vita_gltf.clone();
            let mpfb2_gltf = mpfb2_gltf.clone();
            move |mut commands: Commands,
                  asset_server: Res<AssetServer>,
                  mut meshes: ResMut<Assets<Mesh>>,
                  mut materials: ResMut<Assets<StandardMaterial>>| {
                let vita_scene =
                    asset_server.load(GltfAssetLabel::Scene(0).from_asset(vita_gltf.clone()));
                let mpfb2_scene =
                    asset_server.load(GltfAssetLabel::Scene(0).from_asset(mpfb2_gltf.clone()));
                let vita_root = spawn_placed_actor(
                    &mut commands,
                    vita_scene,
                    &vita_placement,
                    "vita",
                );
                let mpfb2_root = spawn_placed_actor(
                    &mut commands,
                    mpfb2_scene,
                    &mpfb2_placement,
                    "mpfb2",
                );
                commands.insert_resource(Actors {
                    vita: ActorState {
                        id: "vita".into(),
                        root: vita_root,
                        skeleton: vita_skel.clone(),
                        editor: PoseEditor::new(&vita_skel, Some("upperarm_r")).expect("vita editor"),
                        player: {
                            let mut p = ClipPlayer::new(vita_clip.clone());
                            p.stop();
                            p
                        },
                        accessories: Accessories::default(),
                        parts: vita_parts.clone(),
                        morphs: vita_morphs.clone(),
                    },
                    mpfb2: ActorState {
                        id: "mpfb2".into(),
                        root: mpfb2_root,
                        skeleton: mpfb2_skel.clone(),
                        editor: PoseEditor::new(&mpfb2_skel, Some("upperarm_r"))
                            .expect("mpfb2 editor"),
                        player: {
                            let mut p = ClipPlayer::new(mpfb2_clip.clone());
                            p.stop();
                            p
                        },
                        accessories: Accessories::default(),
                        parts: mpfb2_parts.clone(),
                        morphs: mpfb2_morphs.clone(),
                    },
                });

                commands.spawn((
                    Camera3d::default(),
                    Transform::from_translation(bvec3(eye)).looking_at(bvec3(look), Vec3::Y),
                ));
                commands.spawn((
                    DirectionalLight {
                        illuminance: 12_000.0,
                        shadows_enabled: false,
                        ..default()
                    },
                    Transform::from_xyz(2.4, 6.0, 3.2).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
                ));
                commands.spawn((
                    Mesh3d(meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(6.0)))),
                    MeshMaterial3d(materials.add(StandardMaterial {
                        base_color: Color::srgb(0.42, 0.43, 0.45),
                        perceptual_roughness: 0.95,
                        metallic: 0.0,
                        ..default()
                    })),
                    Transform::from_xyz(0.0, 0.0, 0.0),
                    SceneProp,
                ));
                commands.spawn((
                    Mesh3d(meshes.add(Sphere::new(0.055))),
                    MeshMaterial3d(materials.add(StandardMaterial {
                        base_color: Color::srgb(1.0, 0.85, 0.08),
                        emissive: LinearRgba::rgb(4.0, 3.2, 0.2),
                        unlit: true,
                        perceptual_roughness: 1.0,
                        metallic: 0.0,
                        ..default()
                    })),
                    Transform::from_translation(Vec3::new(0.0, -10.0, 0.0)),
                    Visibility::Hidden,
                    StageMarker,
                ));
            }
        })
        .add_systems(
            Update,
            (
                detect_stage_ready,
                record_actor_accessories,
                handle_mouse,
                handle_keys,
                tick_selected_player,
                tick_stage_record_playback,
                drive_stage_record_export,
                apply_stage_visibility,
                apply_stage_morph,
                apply_stage_poses_and_camera,
                update_marker,
                drive_capture,
            )
                .chain(),
        );

    if opts.capture && opts.record {
        eprintln!(
            "view-stage-record capture: injected Record/Stop/Play/Export through the same StageRecording functions as the live R/T/P/E keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else if opts.capture && (opts.project || opts.project_r2) {
        eprintln!(
            "view-stage-project{} capture: injected Save/Load{} through the same StageProject, PartVisibility, MorphController, and S/L keys (not a human keypress). stills under {}",
            if opts.project_r2 { "-r2" } else { "" },
            if opts.project_r2 { "/Hide/SetWeight/ShowAll/ResetMorph" } else { "/Select/Rotate/Orbit/Reset" },
            opts.out.display()
        );
    } else if opts.capture && opts.pick {
        eprintln!(
            "view-stage-pick capture: official stills inject a screen click through Camera::viewport_to_world, then pick_figure (mesh/volume ray hit). Not a human click (Xvfb), and not CharacterStage::select alone. stills under {}",
            opts.out.display()
        );
    } else if opts.capture {
        eprintln!(
            "view-stage capture: injected Select/Rotate/Orbit through the same CharacterStage, PoseEditor, and OrbitRig as the live keys (not a human keypress). stills under {}",
            opts.out.display()
        );
    } else {
        if opts.record {
            eprintln!(
                "view-stage-record: Vita (left) and MPFB2 (right) share this window. R starts a recording, T (or R again) stops and writes {}, P plays it back from stored poses (both figures), E exports a PNG sequence under frames/. Space plays arm_wave on the selected figure only (the other stays put). 0 resets that pose, F front camera, [ ] or 1/2 select, LMB orbit, RMB pan, Esc quits.",
                record_file.display()
            );
        } else {
            eprintln!(
                "view-stage: Vita (left) and MPFB2 (right) share this window. Ctrl+LMB picks a figure. Unmodified LMB orbits, RMB pans. [ ] or Tab / 1 / 2 select. S saves the stage project, L loads it. H hides hair on the selected figure, A show-all, B Blink=1.0, K morph reset. -/= rotates the selected figure, R/0 resets that pose, Space plays arm_wave, P peak, F front camera. Esc quits. Project file: {}",
                project_file.display()
            );
        }
    }
    app.run();
    Ok(())
}

fn placement_transform(p: &character_core::StagePlacement) -> Transform {
    tf_from_core(p.root_transform())
}

fn spawn_placed_actor(
    commands: &mut Commands,
    scene: Handle<Scene>,
    placement: &character_core::StagePlacement,
    id: &str,
) -> Entity {
    // Placement lives on a wrapper. The SceneRoot stays at identity so
    // MPFB2's unskinned accessories can use the same rest-world apply as
    // the solo viewer (those locals assume an identity rig parent).
    let root = commands
        .spawn((
            placement_transform(placement),
            Visibility::default(),
            StageActor { id: id.into() },
        ))
        .id();
    let scene_e = commands
        .spawn((SceneRoot(scene), Transform::IDENTITY))
        .id();
    commands.entity(root).add_child(scene_e);
    root
}

fn under_root(mut entity: Entity, root: Entity, child_of: &Query<&ChildOf>) -> bool {
    if entity == root {
        return true;
    }
    for _ in 0..80 {
        let Ok(parent) = child_of.get(entity) else {
            return false;
        };
        if parent.0 == root {
            return true;
        }
        entity = parent.0;
    }
    false
}

fn detect_stage_ready(mut ready: ResMut<StageReady>, names: Query<&Name>) {
    if ready.0 {
        return;
    }
    let has_vita = names.iter().any(|n| n.as_str() == "J_Bip_C_Hips");
    let has_mpfb2 = names.iter().any(|n| n.as_str() == "pelvis");
    if has_vita && has_mpfb2 {
        ready.0 = true;
        eprintln!("view-stage: both characters are in the scene");
    }
}

fn record_actor_accessories(
    ready: Res<StageReady>,
    mut actors: ResMut<Actors>,
    meshes: Query<(Entity, &GlobalTransform), (With<Mesh3d>, Without<bevy::render::mesh::skinning::SkinnedMesh>, Without<SceneProp>, Without<StageMarker>)>,
    child_of: Query<&ChildOf>,
    globals: Query<&GlobalTransform>,
) {
    if !ready.0 {
        return;
    }
    record_one(&mut actors.vita, &meshes, &child_of, &globals);
    record_one(&mut actors.mpfb2, &meshes, &child_of, &globals);
}

fn record_one(
    actor: &mut ActorState,
    meshes: &Query<(Entity, &GlobalTransform), (With<Mesh3d>, Without<bevy::render::mesh::skinning::SkinnedMesh>, Without<SceneProp>, Without<StageMarker>)>,
    child_of: &Query<&ChildOf>,
    globals: &Query<&GlobalTransform>,
) {
    if actor.accessories.ready {
        return;
    }
    let Ok(root_g) = globals.get(actor.root) else {
        return;
    };
    // Wait until the instance actually has descendants under the wrapper.
    let has_child = child_of.iter().any(|c| c.0 == actor.root);
    if !has_child {
        return;
    }
    let root_inv = root_g.affine().inverse();
    let items: Vec<(Entity, Transform)> = meshes
        .iter()
        .filter(|(e, _)| under_root(*e, actor.root, child_of))
        .map(|(e, g)| {
            let world = g.affine();
            let rig = root_inv * world;
            (e, Transform::from_matrix(rig.into()))
        })
        .collect();
    // Vita is fully skinned (empty is fine once the scene is parented).
    // MPFB2 records eyes/teeth in rig space, not world-with-placement.
    actor.accessories.items = items;
    actor.accessories.ready = true;
}

fn world_ray_from_screen(
    camera: &Camera,
    cam_tf: &GlobalTransform,
    screen: Vec2,
) -> Option<PickRay> {
    let ray = camera.viewport_to_world(cam_tf, screen).ok()?;
    let dir = ray.direction;
    Some(PickRay::new(
        CoreVec3::new(ray.origin.x, ray.origin.y, ray.origin.z),
        CoreVec3::new(dir.x, dir.y, dir.z),
    ))
}

fn stage_figures<'a>(
    stage: &'a CharacterStage,
    actors: &'a Actors,
    meshes: &'a FigureMeshes,
) -> [FigureRef<'a>; 2] {
    let vita_root = stage
        .placement("vita")
        .map(|p| p.root_transform())
        .unwrap_or(character_core::Transform3::IDENTITY);
    let mpfb_root = stage
        .placement("mpfb2")
        .map(|p| p.root_transform())
        .unwrap_or(character_core::Transform3::IDENTITY);
    [
        FigureRef {
            character_id: "vita",
            skeleton: &actors.vita.skeleton,
            pose: &actors.vita.editor.pose,
            meshes: &meshes.vita,
            root: vita_root,
        },
        FigureRef {
            character_id: "mpfb2",
            skeleton: &actors.mpfb2.skeleton,
            pose: &actors.mpfb2.editor.pose,
            meshes: &meshes.mpfb2,
            root: mpfb_root,
        },
    ]
}

fn try_injected_figure_pick(
    expected: &str,
    camera: &Camera,
    cam_tf: &GlobalTransform,
    stage: &CharacterStage,
    actors: &Actors,
    meshes: &FigureMeshes,
) -> Result<FigurePickRecord, String> {
    let actor = if expected.eq_ignore_ascii_case("mpfb2") {
        &actors.mpfb2
    } else {
        &actors.vita
    };
    let root = stage
        .placement(expected)
        .map(|p| p.root_transform())
        .ok_or_else(|| format!("no placement for {expected}"))?;
    let aim = figure_aim_point(&actor.skeleton, &actor.editor.pose, root)
        .ok_or_else(|| format!("no aim point for {expected}"))?;
    let aim_b = Vec3::new(aim.x, aim.y, aim.z);
    let (ray, screen, used_unproject) = if let Ok(screen) = camera.world_to_viewport(cam_tf, aim_b)
    {
        match world_ray_from_screen(camera, cam_tf, screen) {
            Some(ray) => (ray, [screen.x, screen.y], true),
            None => {
                let eye = cam_tf.translation();
                (
                    PickRay::through(CoreVec3::new(eye.x, eye.y, eye.z), aim),
                    [screen.x, screen.y],
                    false,
                )
            }
        }
    } else {
        let eye = cam_tf.translation();
        (
            PickRay::through(CoreVec3::new(eye.x, eye.y, eye.z), aim),
            [0.0, 0.0],
            false,
        )
    };
    let figs = stage_figures(stage, actors, meshes);
    let hit = pick_figure(&ray, &figs).ok_or_else(|| format!("pick_figure missed for {expected}"))?;
    if !hit.character_id.eq_ignore_ascii_case(expected) {
        return Err(format!(
            "aimed at {expected} but pick_figure hit {} via {} t={:.3}",
            hit.character_id, hit.method, hit.t
        ));
    }
    Ok(FigurePickRecord {
        expected: expected.into(),
        character_id: hit.character_id,
        method: hit.method.to_string(),
        t: hit.t,
        point: [hit.point.x, hit.point.y, hit.point.z],
        screen,
        used_viewport_unproject: used_unproject,
    })
}

fn handle_mouse(
    capture: Res<CaptureEnabled>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut motion: EventReader<MouseMotion>,
    mut wheel: EventReader<MouseWheel>,
    mut pointer: ResMut<Pointer>,
    mut rig: ResMut<Rig>,
    windows: Query<&Window>,
    cam_q: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    meshes: Res<FigureMeshes>,
    mut stage: ResMut<Stage>,
    actors: Res<Actors>,
) {
    if capture.0 {
        motion.clear();
        wheel.clear();
        return;
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    if buttons.just_pressed(MouseButton::Left) && ctrl {
        if let (Ok(window), Ok((camera, cam_tf))) = (windows.single(), cam_q.single()) {
            if let Some(screen) = window.cursor_position() {
                if let Some(ray) = world_ray_from_screen(camera, cam_tf, screen) {
                    let figs = stage_figures(&stage.0, &actors, &meshes);
                    if let Some(hit) = pick_figure(&ray, &figs) {
                        if stage.0.select(&hit.character_id) {
                            eprintln!(
                                "view-stage: Ctrl+LMB hit {} via {} t={:.3}",
                                hit.character_id, hit.method, hit.t
                            );
                        }
                    } else {
                        eprintln!("view-stage: Ctrl+LMB ray missed");
                    }
                }
            }
        }
    }
    pointer.orbit_down = buttons.pressed(MouseButton::Left)
        && !ctrl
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

fn selected_actor_mut<'a>(actors: &'a mut Actors, id: &str) -> &'a mut ActorState {
    if id == "mpfb2" {
        &mut actors.mpfb2
    } else {
        &mut actors.vita
    }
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

fn capture_stage_project(
    stage: &CharacterStage,
    actors: &Actors,
    rig: &OrbitRig,
) -> StageProject {
    StageProject::new(
        stage.placements.clone(),
        stage.current_id(),
        vec![
            {
                let mut fig = StageFigureState::new("vita", actors.vita.editor.pose.clone());
                fig.store_visibility(&actors.vita.parts);
                fig.store_morph(&actors.vita.morphs);
                fig
            },
            {
                let mut fig = StageFigureState::new("mpfb2", actors.mpfb2.editor.pose.clone());
                fig.store_visibility(&actors.mpfb2.parts);
                fig.store_morph(&actors.mpfb2.morphs);
                fig
            },
        ],
        camera_from_rig(rig),
    )
}

fn apply_stage_project(
    project: &StageProject,
    stage: &mut CharacterStage,
    actors: &mut Actors,
    rig: &mut OrbitRig,
) -> Result<()> {
    project
        .apply_stage(stage)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    for (id, actor) in [("vita", &mut actors.vita), ("mpfb2", &mut actors.mpfb2)] {
        if let Some(fig) = project.figure(id) {
            actor.player.pause();
            actor.editor.pose = fig.pose.recompute(&actor.skeleton);
            if let Err(e) = fig.apply_visibility(&mut actor.parts) {
                return Err(anyhow::anyhow!("{e}"));
            }
            if let Err(e) = fig.apply_morph(&mut actor.morphs) {
                return Err(anyhow::anyhow!("{e}"));
            }
        }
    }
    *rig = rig_from_camera(&project.camera);
    Ok(())
}

fn save_stage_project_to(
    path: &Path,
    stage: &CharacterStage,
    actors: &Actors,
    rig: &OrbitRig,
) -> Result<()> {
    if is_accepted_character_project_path(path) || is_accepted_stage_project_path(path) {
        anyhow::bail!(
            "refusing to write a stage project over accepted file {}",
            path.display()
        );
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let project = capture_stage_project(stage, actors, rig);
    project
        .save_json(path)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!(
        "view-stage: saved kind=stage schema={} selected={} vita hidden={:?} vita morph={:?} camera yaw={:.1}° → {}",
        project.schema_version,
        project.selected,
        project.figure("vita").map(|f| &f.visibility.hidden),
        project.figure("vita").map(|f| &f.morph.weights),
        project.camera.yaw.to_degrees(),
        path.display()
    );
    Ok(())
}

fn load_stage_project_from(
    path: &Path,
    stage: &mut CharacterStage,
    actors: &mut Actors,
    rig: &mut OrbitRig,
) -> Result<()> {
    let project = StageProject::load_json(path).map_err(|e| anyhow::anyhow!("{e}"))?;
    apply_stage_project(&project, stage, actors, rig)?;
    eprintln!(
        "view-stage: loaded kind=stage schema={} selected={} vita hidden={:?} vita morph={:?} camera yaw={:.1}° from {}",
        project.schema_version,
        project.selected,
        project.figure("vita").map(|f| &f.visibility.hidden),
        project.figure("vita").map(|f| &f.morph.weights),
        project.camera.yaw.to_degrees(),
        path.display()
    );
    Ok(())
}

fn reset_all_figures(actors: &mut Actors) {
    for actor in [&mut actors.vita, &mut actors.mpfb2] {
        actor.editor.reset();
        actor.player.stop();
        actor.parts.show_all();
        actor.morphs.reset();
    }
}

fn show_all_figures(actors: &mut Actors) {
    for actor in [&mut actors.vita, &mut actors.mpfb2] {
        actor.parts.show_all();
    }
}

fn reset_all_morphs(actors: &mut Actors) {
    for actor in [&mut actors.vita, &mut actors.mpfb2] {
        actor.morphs.reset();
    }
}


fn stage_sample_label(time: f32) -> String {
    if (time - 0.0).abs() < 1e-3 {
        "rest".into()
    } else if (time - ARM_WAVE_MID).abs() < 1e-3 {
        "mid".into()
    } else if (time - ARM_WAVE_PEAK).abs() < 1e-3 {
        "peak".into()
    } else {
        format!("frame{:03}", (time * 100.0).round() as i32)
    }
}

fn vita_hand_y(actors: &Actors, hand_index: usize) -> f32 {
    actors
        .vita
        .editor
        .pose
        .worlds
        .get(hand_index)
        .map(|t| t.translation.y)
        .or_else(|| {
            actors
                .vita
                .skeleton
                .find_by_name("hand_l")
                .and_then(|h| actors.vita.editor.pose.worlds.get(h.id.index()))
                .map(|t| t.translation.y)
        })
        .unwrap_or(0.0)
}

fn collect_stage_figures(
    actors: &Actors,
    playing_id: &str,
    hand_index: usize,
) -> Vec<StageFigureSample> {
    let vita_playing = playing_id.eq_ignore_ascii_case("vita");
    vec![
        StageFigureSample {
            character_id: "vita".into(),
            pose: actors.vita.editor.pose.clone(),
            hand_l_y: Some(vita_hand_y(actors, hand_index)),
            playing: vita_playing,
        },
        StageFigureSample {
            character_id: "mpfb2".into(),
            pose: actors.mpfb2.editor.pose.clone(),
            hand_l_y: None,
            playing: playing_id.eq_ignore_ascii_case("mpfb2"),
        },
    ]
}

fn push_stage_sample(
    rec: &mut StageRecording,
    actors: &Actors,
    time: f32,
    label: Option<&str>,
    hand_index: usize,
) {
    let label = label
        .map(|s| s.to_string())
        .unwrap_or_else(|| stage_sample_label(time));
    rec.push_sample(
        time,
        label,
        collect_stage_figures(actors, &rec.playing_id, hand_index),
    );
}

fn apply_stage_sample(
    sample: &character_recording::StageRecordingSample,
    actors: &mut Actors,
) {
    StageRecording::restore_player(&mut actors.vita.player, sample);
    StageRecording::restore_player(&mut actors.mpfb2.player, sample);
    if let Some(fig) = sample.figure("vita") {
        actors.vita.editor.pose = StageRecording::restored_pose(fig, &actors.vita.skeleton);
        actors.vita.player.pause();
    }
    if let Some(fig) = sample.figure("mpfb2") {
        actors.mpfb2.editor.pose = StageRecording::restored_pose(fig, &actors.mpfb2.skeleton);
        actors.mpfb2.player.pause();
    }
}

fn apply_named_stage_sample(
    rec: &StageRecording,
    name: &str,
    actors: &mut Actors,
) -> Result<(), String> {
    let sample = rec
        .sample_named(name)
        .ok_or_else(|| format!("stage recording has no sample labeled '{name}'"))?;
    apply_stage_sample(sample, actors);
    Ok(())
}

fn playing_actor_mut<'a>(actors: &'a mut Actors, id: &str) -> &'a mut ActorState {
    selected_actor_mut(actors, id)
}

fn sample_playing_pose(actors: &mut Actors, playing_id: &str) {
    let actor = selected_actor_mut(actors, playing_id);
    actor.editor.pose = actor.player.sample(&actor.skeleton);
}

fn start_stage_recording(
    recs: &mut StageRecordState,
    stage: &CharacterStage,
    actors: &mut Actors,
    rig: &OrbitRig,
) {
    let playing = stage.current_id().to_string();
    let mut recording = StageRecording::new(
        stage.placements.clone(),
        playing.clone(),
        playing.clone(),
        "arm_wave",
        0.0,
        ARM_WAVE_PEAK,
    );
    recording.camera = Some(camera_from_rig(rig));
    recs.recording = recording;
    recs.active = true;
    recs.playback_playing = false;
    {
        let actor = selected_actor_mut(actors, &playing);
        actor.player.stop();
        actor.editor.pose = actor.player.sample(&actor.skeleton);
    }
    let t = selected_actor_mut(actors, &playing).player.time;
    push_stage_sample(
        &mut recs.recording,
        actors,
        t,
        Some("rest"),
        recs.hand_index,
    );
    eprintln!(
        "view-stage-record: record start selected={} playing={} t={:.3}s → {}",
        stage.current_id(),
        recs.recording.playing_id,
        t,
        recs.rec_path.display()
    );
}

fn stop_stage_recording(recs: &mut StageRecordState, _actors: &Actors) -> anyhow::Result<()> {
    recs.active = false;
    recs.playback_playing = false;
    recs.recording.save_json(&recs.rec_path)?;
    let mid_y = recs
        .recording
        .sample_named("mid")
        .and_then(|s| s.figure("vita"))
        .and_then(|f| f.hand_l_y);
    let peak_y = recs
        .recording
        .sample_named("peak")
        .and_then(|s| s.figure("vita"))
        .and_then(|f| f.hand_l_y);
    eprintln!(
        "view-stage-record: saved kind={} schema={} {} samples vita mid={:?} peak={:?} → {}",
        recs.recording.kind,
        recs.recording.schema_version,
        recs.recording.samples.len(),
        mid_y,
        peak_y,
        recs.rec_path.display()
    );
    Ok(())
}

fn record_tick_until(recs: &mut StageRecordState, actors: &mut Actors, target: f32) {
    let playing_id = recs.recording.playing_id.clone();
    let hand_index = recs.hand_index;
    let mut grid: Vec<f32> = recs
        .sample_times
        .iter()
        .copied()
        .filter(|t| *t <= target + 1e-4)
        .collect();
    grid.retain(|t| recs.recording.sample_at(*t).is_none());
    {
        let actor = selected_actor_mut(actors, &playing_id);
        actor.player.play();
    }
    let dt = 1.0 / 120.0;
    let mut guard = 0;
    loop {
        let time = {
            let actor = selected_actor_mut(actors, &playing_id);
            actor.player.time
        };
        if time + 1e-4 >= target || guard >= 10_000 {
            break;
        }
        {
            let actor = selected_actor_mut(actors, &playing_id);
            actor.player.tick(dt);
            actor.editor.pose = actor.player.sample(&actor.skeleton);
        }
        guard += 1;
        let mut due = Vec::new();
        let time = {
            let actor = selected_actor_mut(actors, &playing_id);
            actor.player.time
        };
        let mut i = 0;
        while i < grid.len() {
            if time + 1e-4 >= grid[i] {
                due.push(grid.remove(i));
            } else {
                i += 1;
            }
        }
        for mark in due {
            {
                let actor = selected_actor_mut(actors, &playing_id);
                actor.player.seek(mark);
                actor.editor.pose = actor.player.sample(&actor.skeleton);
                actor.player.play();
            }
            push_stage_sample(&mut recs.recording, actors, mark, None, hand_index);
        }
    }
    {
        let actor = selected_actor_mut(actors, &playing_id);
        actor.player.seek(target);
        actor.player.pause();
        actor.editor.pose = actor.player.sample(&actor.skeleton);
    }
    push_stage_sample(&mut recs.recording, actors, target, None, hand_index);
    eprintln!(
        "view-stage-record: play-until t={target:.3}s ({} ticks, {} samples, hand_l y={:.3})",
        guard,
        recs.recording.samples.len(),
        vita_hand_y(actors, hand_index)
    );
}

fn begin_export(recs: &mut StageRecordState, out: &Path) {
    if recs.recording.samples.is_empty() {
        eprintln!("view-stage-record: nothing to export");
        return;
    }
    let frames = out.join("frames");
    let _ = std::fs::create_dir_all(&frames);
    recs.export_pending = recs
        .recording
        .samples
        .iter()
        .enumerate()
        .map(|(i, _)| (i, frames.join(format!("{i:02}.png"))))
        .collect();
    recs.export_wait = 2;
    recs.export_shooting = false;
    eprintln!(
        "view-stage-record: exporting {} frames under {}",
        recs.export_pending.len(),
        frames.display()
    );
}

fn handle_keys(
    capture: Res<CaptureEnabled>,
    keys: Res<ButtonInput<KeyCode>>,
    mut stage: ResMut<Stage>,
    mut actors: ResMut<Actors>,
    mut axis: ResMut<RotateAxis>,
    mut rig: ResMut<Rig>,
    front: Res<FrontRig>,
    project_path: Res<ProjectPath>,
    record_mode: Res<StageRecordMode>,
    mut recs: ResMut<StageRecordState>,
    out: Res<OutDir>,
    mut exit: EventWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
        return;
    }
    if capture.0 {
        return;
    }
    if keys.just_pressed(KeyCode::BracketLeft)
        || keys.just_pressed(KeyCode::BracketRight)
        || keys.just_pressed(KeyCode::Tab)
    {
        let dir = if keys.just_pressed(KeyCode::BracketLeft) {
            -1
        } else {
            1
        };
        if let Some(p) = stage.0.cycle(dir) {
            eprintln!("view-stage: selected {}", p.character_id);
        }
    }
    if keys.just_pressed(KeyCode::Digit1) || keys.just_pressed(KeyCode::KeyV) {
        if stage.0.select("vita") {
            eprintln!("view-stage: selected vita");
        }
    }
    if keys.just_pressed(KeyCode::Digit2) || keys.just_pressed(KeyCode::KeyM) {
        if stage.0.select("mpfb2") {
            eprintln!("view-stage: selected mpfb2");
        }
    }
    if keys.just_pressed(KeyCode::KeyS) {
        if let Err(e) = save_stage_project_to(&project_path.0, &stage.0, &actors, &rig.0) {
            eprintln!("view-stage save: {e:#}");
        }
    }
    if keys.just_pressed(KeyCode::KeyL) {
        if let Err(e) = load_stage_project_from(&project_path.0, &mut stage.0, &mut actors, &mut rig.0)
        {
            eprintln!("view-stage load: {e:#}");
        }
    }
    if keys.just_pressed(KeyCode::KeyX) {
        axis.0 = CoreVec3::X;
        eprintln!("view-stage: axis X");
    }
    if keys.just_pressed(KeyCode::KeyY) {
        axis.0 = CoreVec3::Y;
        eprintln!("view-stage: axis Y");
    }
    if keys.just_pressed(KeyCode::KeyZ) {
        axis.0 = CoreVec3::Z;
        eprintln!("view-stage: axis Z");
    }
    if record_mode.0 && (keys.just_pressed(KeyCode::KeyR) || keys.just_pressed(KeyCode::KeyT)) {
        if recs.active && (keys.just_pressed(KeyCode::KeyT) || keys.just_pressed(KeyCode::KeyR)) {
            if let Err(e) = stop_stage_recording(&mut recs, &actors) {
                eprintln!("view-stage-record save: {e:#}");
            }
        } else if keys.just_pressed(KeyCode::KeyR) {
            start_stage_recording(&mut recs, &stage.0, &mut actors, &rig.0);
        }
    }
    if record_mode.0 && keys.just_pressed(KeyCode::KeyP) {
        if recs.recording.samples.is_empty() {
            eprintln!("view-stage-record: nothing to play back (record a take first)");
        } else {
            recs.active = false;
            recs.playback_playing = true;
            recs.playback_index = 0;
            recs.playback_wait = 0.0;
            eprintln!(
                "view-stage-record: playback {} samples from stored poses",
                recs.recording.samples.len()
            );
        }
    }
    if record_mode.0 && keys.just_pressed(KeyCode::KeyE) {
        recs.active = false;
        recs.playback_playing = false;
        begin_export(&mut recs, &out.0);
    }
    let id = stage.0.current_id().to_string();
    let actor = selected_actor_mut(&mut actors, &id);
    let step = 10.0_f32.to_radians();
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::Period) {
        if let Err(e) = actor.editor.rotate_selected(&actor.skeleton, axis.0, step) {
            eprintln!("view-stage rotate: {e:#}");
        } else {
            actor.player.pause();
        }
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::Comma) {
        if let Err(e) = actor.editor.rotate_selected(&actor.skeleton, axis.0, -step) {
            eprintln!("view-stage rotate: {e:#}");
        } else {
            actor.player.pause();
        }
    }
    if keys.just_pressed(KeyCode::Digit0)
        || (!record_mode.0 && keys.just_pressed(KeyCode::KeyR))
    {
        actor.editor.reset();
        actor.player.stop();
        eprintln!("view-stage: {} pose reset to rest", actor.id);
    }
    if keys.just_pressed(KeyCode::Space) {
        actor.player.toggle();
        eprintln!(
            "view-stage: {} {}",
            actor.id,
            if actor.player.playing { "play" } else { "pause" }
        );
    }
    if !record_mode.0 && keys.just_pressed(KeyCode::KeyP) {
        actor.player.seek_mark("peak");
        actor.player.pause();
        actor.editor.pose = actor.player.sample(&actor.skeleton);
        eprintln!("view-stage: {} arm_wave peak", actor.id);
    }
    if keys.just_pressed(KeyCode::KeyF) {
        rig.0 = front.0;
    }
    if keys.just_pressed(KeyCode::KeyH) {
        match actor.parts.hide("hair") {
            Ok(_) => eprintln!("view-stage: {} hide hair ({:?})", actor.id, actor.parts.hidden),
            Err(e) => {
                // Already hidden? toggle back by show_all then... toggle if hide fails or if already hidden.
                if actor.parts.hidden.iter().any(|h| h.eq_ignore_ascii_case("hair")) {
                    let _ = actor.parts.show("hair");
                    eprintln!("view-stage: {} show hair", actor.id);
                } else {
                    eprintln!("view-stage hide hair: {e}");
                }
            }
        }
    }
    if keys.just_pressed(KeyCode::KeyA) {
        actor.parts.show_all();
        eprintln!("view-stage: {} show all", actor.id);
    }
    if keys.just_pressed(KeyCode::KeyB) {
        match actor.morphs.set_named("Blink", 1.0) {
            Ok(_) => eprintln!("view-stage: {} Blink=1.0", actor.id),
            Err(e) => eprintln!("view-stage Blink: {e}"),
        }
    }
    if keys.just_pressed(KeyCode::KeyK) {
        actor.morphs.reset();
        eprintln!("view-stage: {} morph reset", actor.id);
    }
}

fn tick_selected_player(
    time: Res<Time>,
    capture: Res<CaptureEnabled>,
    ready: Res<StageReady>,
    stage: Res<Stage>,
    mut actors: ResMut<Actors>,
    record_mode: Res<StageRecordMode>,
    mut recs: ResMut<StageRecordState>,
) {
    if capture.0 || !ready.0 {
        return;
    }
    if recs.playback_playing || !recs.export_pending.is_empty() || recs.export_shooting {
        return;
    }
    let id = stage.0.current_id().to_string();
    let before;
    {
        let actor = selected_actor_mut(&mut actors, &id);
        if !actor.player.playing {
            return;
        }
        before = actor.player.time;
        actor.player.tick(time.delta_secs());
        actor.editor.pose = actor.player.sample(&actor.skeleton);
    }
    if record_mode.0 && recs.active {
        let mut due = Vec::new();
        let now = selected_actor_mut(&mut actors, &id).player.time;
        for t in recs.sample_times.iter().copied() {
            if before < t - 1e-4 && now + 1e-4 >= t && recs.recording.sample_at(t).is_none() {
                due.push(t);
            }
        }
        for mark in due {
            {
                let actor = selected_actor_mut(&mut actors, &id);
                actor.player.seek(mark);
                actor.editor.pose = actor.player.sample(&actor.skeleton);
            }
            let hand_index = recs.hand_index;
            push_stage_sample(
                &mut recs.recording,
                &actors,
                mark,
                None,
                hand_index,
            );
            {
                let actor = selected_actor_mut(&mut actors, &id);
                actor.player.seek(now);
                actor.player.play();
                actor.editor.pose = actor.player.sample(&actor.skeleton);
            }
        }
    }
}

fn tick_stage_record_playback(
    time: Res<Time>,
    capture: Res<CaptureEnabled>,
    mut recs: ResMut<StageRecordState>,
    mut actors: ResMut<Actors>,
) {
    if capture.0 || !recs.playback_playing {
        return;
    }
    recs.playback_wait -= time.delta_secs();
    if recs.playback_wait > 0.0 {
        return;
    }
    if recs.playback_index >= recs.recording.samples.len() {
        recs.playback_playing = false;
        eprintln!("view-stage-record: playback finished");
        return;
    }
    let sample = recs.recording.samples[recs.playback_index].clone();
    apply_stage_sample(&sample, &mut actors);
    eprintln!(
        "view-stage-record: playback sample {} t={:.3}s label={} (restore both poses, not a tick from 0)",
        recs.playback_index, sample.time, sample.label
    );
    recs.playback_index += 1;
    recs.playback_wait = 0.15;
}

fn drive_stage_record_export(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<StageReady>,
    mut recs: ResMut<StageRecordState>,
    mut actors: ResMut<Actors>,
) {
    if capture.0 || !ready.0 {
        return;
    }
    if recs.export_pending.is_empty() && !recs.export_shooting {
        return;
    }
    if recs.export_wait > 0 {
        recs.export_wait -= 1;
        return;
    }
    if recs.export_shooting {
        recs.export_shooting = false;
        return;
    }
    let Some((idx, path)) = recs.export_pending.first().cloned() else {
        return;
    };
    let Some(sample) = recs.recording.samples.get(idx).cloned() else {
        recs.export_pending.remove(0);
        return;
    };
    apply_stage_sample(&sample, &mut actors);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path.clone()));
    eprintln!(
        "view-stage-record: export {} t={:.3}s {}",
        path.display(),
        sample.time,
        sample.label
    );
    recs.export_pending.remove(0);
    recs.export_shooting = true;
    recs.export_wait = 10;
}

fn apply_stage_poses_and_camera(
    ready: Res<StageReady>,
    stage: Res<Stage>,
    actors: Res<Actors>,
    rig: Res<Rig>,
    names: Query<(Entity, &Name)>,
    child_of: Query<&ChildOf>,
    mut xforms: Query<&mut Transform>,
    cam_e: Query<Entity, With<Camera3d>>,
) {
    if !ready.0 || !actors.vita.accessories.ready || !actors.mpfb2.accessories.ready {
        return;
    }
    // Keep wrappers at their stage placement (do not let a shared "Root"
    // local overwrite the instance offset).
    if let Some(p) = stage.0.placement("vita") {
        if let Ok(mut tf) = xforms.get_mut(actors.vita.root) {
            *tf = placement_transform(p);
        }
    }
    if let Some(p) = stage.0.placement("mpfb2") {
        if let Ok(mut tf) = xforms.get_mut(actors.mpfb2.root) {
            *tf = placement_transform(p);
        }
    }
    for actor in [&actors.vita, &actors.mpfb2] {
        let job = StillJob::from_pose(PathBuf::from("unused"), &actor.skeleton, &actor.editor.pose);
        for (entity, name) in names.iter() {
            if !under_root(entity, actor.root, &child_of) {
                continue;
            }
            if let Some(local) = job.locals_by_name.get(name.as_str()) {
                if let Ok(mut tf) = xforms.get_mut(entity) {
                    *tf = tf_from_core(*local);
                }
            }
        }
        if let Some(follow) = job.follow.as_ref() {
            apply_accessories(follow, &actor.accessories, &mut xforms);
        }
    }
    apply_rig_to_camera(&rig.0, &cam_e, &mut xforms);
}

fn apply_stage_visibility(
    ready: Res<StageReady>,
    actors: Res<Actors>,
    names: Query<(Entity, &Name), With<Mesh3d>>,
    child_of: Query<&ChildOf>,
    mut vis: Query<&mut Visibility>,
) {
    if !ready.0 || !actors.vita.accessories.ready || !actors.mpfb2.accessories.ready {
        return;
    }
    for actor in [&actors.vita, &actors.mpfb2] {
        for (e, name) in names.iter() {
            if !under_root(e, actor.root, &child_of) {
                continue;
            }
            let n = name.as_str();
            if !actor.parts.manages_entity(n) {
                continue;
            }
            let Ok(mut v) = vis.get_mut(e) else {
                continue;
            };
            *v = if actor.parts.hides_entity(n) {
                Visibility::Hidden
            } else {
                Visibility::Visible
            };
        }
    }
}

fn apply_stage_morph(
    ready: Res<StageReady>,
    actors: Res<Actors>,
    child_of: Query<&ChildOf>,
    mut parents: Query<(Entity, &mut MorphWeights)>,
    mut prims: Query<(Entity, &mut MeshMorphWeights)>,
) {
    if !ready.0 || !actors.vita.accessories.ready || !actors.mpfb2.accessories.ready {
        return;
    }
    for actor in [&actors.vita, &actors.mpfb2] {
        let src = &actor.morphs.weights;
        for (e, mut mw) in &mut parents {
            if !under_root(e, actor.root, &child_of) {
                continue;
            }
            let dst = mw.weights_mut();
            let n = dst.len().min(src.len());
            if n > 0 {
                dst[..n].copy_from_slice(&src[..n]);
            }
        }
        for (e, mut mw) in &mut prims {
            if !under_root(e, actor.root, &child_of) {
                continue;
            }
            let dst = mw.weights_mut();
            let n = dst.len().min(src.len());
            if n > 0 {
                dst[..n].copy_from_slice(&src[..n]);
            }
        }
    }
}

fn update_marker(
    ready: Res<StageReady>,
    stage: Res<Stage>,
    mut q: Query<(&mut Transform, &mut Visibility), With<StageMarker>>,
) {
    let Ok((mut tf, mut vis)) = q.single_mut() else {
        return;
    };
    if !ready.0 {
        *vis = Visibility::Hidden;
        return;
    }
    let Some(p) = stage.0.current() else {
        *vis = Visibility::Hidden;
        return;
    };
    // Small cue on the floor, slightly toward the camera, at the selected root.
    let x = p.translation[0];
    let z = p.translation[2] - 0.22;
    *tf = Transform::from_translation(Vec3::new(x, 0.06, z));
    *vis = Visibility::Visible;
}

fn drive_capture(
    mut commands: Commands,
    capture: Res<CaptureEnabled>,
    ready: Res<StageReady>,
    out: Res<OutDir>,
    front: Res<FrontRig>,
    meshes: Res<FigureMeshes>,
    cam_q: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut script: ResMut<CaptureScript>,
    mut stage: ResMut<Stage>,
    mut actors: ResMut<Actors>,
    mut rig: ResMut<Rig>,
    mut recs: ResMut<StageRecordState>,
    mut exit: EventWriter<AppExit>,
) {
    if !capture.0 {
        return;
    }
    if !ready.0 || !actors.vita.accessories.ready || !actors.mpfb2.accessories.ready {
        return;
    }
    if script.phase == CapturePhase::DoneWait {
        if script.wait > 0 {
            script.wait -= 1;
            return;
        }
        finalize(&out.0, &stage.0, &script, &recs);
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
                    CaptureOp::Select(id) => {
                        if stage.0.select(id) {
                            eprintln!("view-stage: selected {id}");
                        } else {
                            eprintln!("view-stage: select '{id}' failed");
                        }
                        script.index += 1;
                    }
                    CaptureOp::SetRigFront => {
                        rig.0 = front.0;
                        script.index += 1;
                        // Settle the camera before a following pick or shot.
                        if script.pick
                            || matches!(script.ops.get(script.index), Some(CaptureOp::Shot(_)))
                        {
                            break;
                        }
                    }
                    CaptureOp::ResetAll => {
                        reset_all_figures(&mut actors);
                        eprintln!("view-stage: reset both poses to rest (and show-all / morph reset)");
                        script.index += 1;
                    }
                    CaptureOp::Hide(name) => {
                        let id = stage.0.current_id().to_string();
                        let actor = selected_actor_mut(&mut actors, &id);
                        match actor.parts.hide(name) {
                            Ok(_) => eprintln!(
                                "view-stage: {} hide {name} ({:?})",
                                actor.id, actor.parts.hidden
                            ),
                            Err(e) => {
                                eprintln!("view-stage hide {name}: {e}");
                                exit.write(AppExit::from_code(2));
                                return;
                            }
                        }
                        script.index += 1;
                    }
                    CaptureOp::SetWeight(name, w) => {
                        let id = stage.0.current_id().to_string();
                        let actor = selected_actor_mut(&mut actors, &id);
                        match actor.morphs.set_named(name, w) {
                            Ok(_) => eprintln!("view-stage: {} {name}={w}", actor.id),
                            Err(e) => {
                                eprintln!("view-stage set {name}: {e}");
                                exit.write(AppExit::from_code(2));
                                return;
                            }
                        }
                        script.index += 1;
                    }
                    CaptureOp::ShowAll => {
                        show_all_figures(&mut actors);
                        eprintln!("view-stage: show all on both figures");
                        script.index += 1;
                    }
                    CaptureOp::ResetMorph => {
                        reset_all_morphs(&mut actors);
                        eprintln!("view-stage: morph reset on both figures");
                        script.index += 1;
                    }
                    CaptureOp::Save => {
                        if let Err(e) = save_stage_project_to(
                            &script.project_file,
                            &stage.0,
                            &actors,
                            &rig.0,
                        ) {
                            eprintln!("view-stage-project save: {e:#}");
                            exit.write(AppExit::from_code(2));
                            return;
                        }
                        script.index += 1;
                    }
                    CaptureOp::Load => {
                        if let Err(e) = load_stage_project_from(
                            &script.project_file,
                            &mut stage.0,
                            &mut actors,
                            &mut rig.0,
                        ) {
                            eprintln!("view-stage-project load: {e:#}");
                            exit.write(AppExit::from_code(2));
                            return;
                        }
                        script.index += 1;
                    }
                    CaptureOp::PickAim(id) => {
                        let Ok((camera, cam_tf)) = cam_q.single() else {
                            script.pick_retries += 1;
                            if script.pick_retries > 60 {
                                eprintln!("view-stage-pick: no camera for injected pick of {id}");
                                exit.write(AppExit::from_code(2));
                            }
                            return;
                        };
                        match try_injected_figure_pick(
                            id,
                            camera,
                            cam_tf,
                            &stage.0,
                            &actors,
                            &meshes,
                        ) {
                            Ok(rec) => {
                                if !stage.0.select(&rec.character_id) {
                                    eprintln!(
                                        "view-stage-pick: pick hit {} but CharacterStage::select failed",
                                        rec.character_id
                                    );
                                    exit.write(AppExit::from_code(2));
                                    return;
                                }
                                eprintln!(
                                    "view-stage-pick: injected click at screen ({:.1},{:.1}) unproject={} → {} via {} t={:.3}",
                                    rec.screen[0],
                                    rec.screen[1],
                                    rec.used_viewport_unproject,
                                    rec.character_id,
                                    rec.method,
                                    rec.t
                                );
                                script.picks.push(rec);
                                script.pick_retries = 0;
                                script.index += 1;
                            }
                            Err(e) => {
                                script.pick_retries += 1;
                                if script.pick_retries > 45 {
                                    eprintln!("view-stage-pick: injected pick failed after retries: {e}");
                                    exit.write(AppExit::from_code(2));
                                    return;
                                }
                                return;
                            }
                        }
                    }
                    CaptureOp::RotateSelected { axis, angle_rad } => {
                        let id = stage.0.current_id().to_string();
                        let actor = selected_actor_mut(&mut actors, &id);
                        actor.player.pause();
                        if let Err(e) =
                            actor.editor.rotate_selected(&actor.skeleton, axis, angle_rad)
                        {
                            eprintln!("view-stage rotate: {e:#}");
                        } else {
                            eprintln!(
                                "view-stage: rotated {} {} by {:.1}°",
                                actor.id,
                                actor.editor.current().name,
                                angle_rad.to_degrees()
                            );
                        }
                        script.index += 1;
                    }
                    CaptureOp::Orbit { dyaw, dpitch } => {
                        rig.0.orbit(dyaw, dpitch);
                        script.index += 1;
                    }
                    CaptureOp::RecordStart => {
                        start_stage_recording(&mut recs, &stage.0, &mut actors, &rig.0);
                        script.index += 1;
                    }
                    CaptureOp::PlayUntil(t) => {
                        let target = t;
                        record_tick_until(&mut recs, &mut actors, target);
                        if (target - ARM_WAVE_MID).abs() < 1e-3 {
                            script.vita_mid_hand_y = Some(vita_hand_y(&actors, recs.hand_index));
                        }
                        if (target - ARM_WAVE_PEAK).abs() < 1e-3 {
                            script.vita_peak_hand_y = Some(vita_hand_y(&actors, recs.hand_index));
                        }
                        script.index += 1;
                    }
                    CaptureOp::RecordStop => {
                        if let Err(e) = stop_stage_recording(&mut recs, &actors) {
                            eprintln!("view-stage-record save: {e:#}");
                            exit.write(AppExit::from_code(2));
                            return;
                        }
                        script.vita_mid_hand_y = recs
                            .recording
                            .sample_named("mid")
                            .and_then(|s| s.figure("vita"))
                            .and_then(|f| f.hand_l_y)
                            .or(script.vita_mid_hand_y);
                        script.vita_peak_hand_y = recs
                            .recording
                            .sample_named("peak")
                            .and_then(|s| s.figure("vita"))
                            .and_then(|f| f.hand_l_y)
                            .or(script.vita_peak_hand_y);
                        script.index += 1;
                    }
                    CaptureOp::LoadRecording => {
                        match StageRecording::load_json(&recs.rec_path) {
                            Ok(loaded) => {
                                recs.recording = loaded;
                                recs.active = false;
                                eprintln!(
                                    "view-stage-record: loaded kind={} schema={} {} samples from {}",
                                    recs.recording.kind,
                                    recs.recording.schema_version,
                                    recs.recording.samples.len(),
                                    recs.rec_path.display()
                                );
                                script.index += 1;
                            }
                            Err(e) => {
                                eprintln!("view-stage-record load failed: {e}");
                                exit.write(AppExit::from_code(2));
                                return;
                            }
                        }
                    }
                    CaptureOp::ApplySample(name) => {
                        match apply_named_stage_sample(&recs.recording, name, &mut actors) {
                            Ok(()) => {
                                eprintln!(
                                    "view-stage-record: apply sample '{name}' (restore both poses, not a tick from 0)"
                                );
                                script.index += 1;
                            }
                            Err(e) => {
                                eprintln!("view-stage-record: {e}");
                                exit.write(AppExit::from_code(2));
                                return;
                            }
                        }
                    }
                    CaptureOp::ExportAll => {
                        if script.export_index >= recs.recording.samples.len() {
                            script.index += 1;
                            continue;
                        }
                        let sample = recs.recording.samples[script.export_index].clone();
                        apply_stage_sample(&sample, &mut actors);
                        eprintln!(
                            "view-stage-record: export-all {}/{} t={:.3}s {} (restore both poses, not a tick from 0)",
                            script.export_index + 1,
                            recs.recording.samples.len(),
                            sample.time,
                            sample.label
                        );
                        break;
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
            match script.ops[script.index] {
                CaptureOp::ExportAll => {
                    let path = out.0.join(format!("frames/{:02}.png", script.export_index));
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    commands
                        .spawn(Screenshot::primary_window())
                        .observe(save_to_disk(path.clone()));
                    eprintln!("view-stage-record shot export {}", path.display());
                    script.phase = CapturePhase::After;
                    script.wait = 12;
                }
                CaptureOp::Shot(name) => {
                    let path = out.0.join(name);
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    commands
                        .spawn(Screenshot::primary_window())
                        .observe(save_to_disk(path));
                    let eye = rig.0.eye();
                    script.shots.push(CapturedShot {
                        name: name.to_string(),
                        selected: stage.0.current_id().to_string(),
                        vita_pose: pose_label(&actors.vita),
                        mpfb2_pose: pose_label(&actors.mpfb2),
                        eye: [eye.x, eye.y, eye.z],
                    });
                    eprintln!(
                        "view-stage shot {name} selected={} vita={} mpfb2={}",
                        stage.0.current_id(),
                        pose_label(&actors.vita),
                        pose_label(&actors.mpfb2)
                    );
                    script.phase = CapturePhase::After;
                    script.wait = 14;
                }
                _ => {
                    script.index += 1;
                    script.phase = CapturePhase::Apply;
                }
            }
        }
        CapturePhase::After => {
            if script.wait > 0 {
                script.wait -= 1;
                return;
            }
            if matches!(script.ops.get(script.index), Some(CaptureOp::ExportAll)) {
                script.export_index += 1;
                // Stay on ExportAll until every sample has been written.
                script.phase = CapturePhase::Apply;
                return;
            }
            script.index += 1;
            script.phase = CapturePhase::Apply;
        }
        CapturePhase::DoneWait => {}
    }
}

fn pose_label(actor: &ActorState) -> String {
    let err = character_core::max_world_translation_error(&actor.editor.rest, &actor.editor.pose);
    if err < 1e-4 {
        "rest".into()
    } else {
        format!("{} adjusted ({err:.3} m)", actor.editor.current().name)
    }
}

fn finalize(out: &Path, stage: &CharacterStage, script: &CaptureScript, recs: &StageRecordState) {
    let placements: Vec<StagePlacementReport> = stage
        .placements
        .iter()
        .map(|p| StagePlacementReport {
            character_id: p.character_id.clone(),
            translation: p.translation,
            yaw_deg: p.yaw.to_degrees(),
        })
        .collect();
    let (command, method, input, selected_for_adjust, adjustment, notes, _project_meta) =
        if script.record {
            (
                "view-stage-record".into(),
                "One live Bevy window on the accepted view-stage path. A Bevy-free StageRecording document (kind \"stage-clip\", schema_version 1) stores both placements and each figure's sampled SkeletonPose (the playing Vita arm_wave take and the held MPFB2 rest pose). Playback restores those stored poses — it is not enough to retick a blank Vita ClipPlayer from t = 0. Official stills inject Record/Stop/Play/Export through the same functions as the live R/T/P/E keys — not a human keypress. Nothing is despawned. No Rapier, no PD, no L3.".into(),
                "Live without --capture: R starts a recording, T (or R again) stops and writes stage-recording.json, P plays it back from stored poses (both figures), E exports a PNG sequence under frames/. Space plays arm_wave on the selected figure only (the other stays put). Official capture injects Record/Stop/Play/Export through those same APIs.".into(),
                "vita".into(),
                "Vita plays the accepted arm_wave full raise; MPFB2 stays at rest for the whole take. Front camera, accepted placements, yellow marker under the selected/playing figure.".into(),
                vec![
                    "00 both at rest, front. 01 Vita mid-raise, MPFB2 unmoved. 02 Vita full peak, MPFB2 still unmoved. 03 rest vs peak. 04 live peak vs playback peak.".into(),
                    "Uncaptioned export is frames/00–06.png (0.00, 0.15, 0.30, 0.45 mid, 0.60, 0.75, 0.90 peak). Playback and export restore stored poses for both figures.".into(),
                ],
                false,
            )
        } else if script.project_r2 {
            (
                "view-stage-project-r2".into(),
                "One live Bevy window on the accepted view-stage-project path. A Bevy-free StageProject document (kind \"stage\", schema_version 2) stores placements, the selected character, each figure's SkeletonPose, the OrbitRig camera, and per-figure PartVisibility hidden ids plus MorphController catalog weights. Schema 1 files still load (missing visibility/morph mean show-all and morph reset). New saves refuse the accepted schema 1 stage-project.json and accepted single-character project files. Official stills inject Hide/SetWeight/ShowAll/ResetMorph/Save/Load through the same functions as the live H/B/A/K/S/L keys — not a human keypress. Nothing is despawned. No Rapier, no PD, no L3.".into(),
                "Live without --capture: S saves, L loads; H hides hair on the selected figure, A show-all, B Blink=1.0, K morph reset; Ctrl+LMB picks a figure; LMB orbits, RMB pans; [ ] or Tab / 1 / 2 select; -/= rotates; R/0 resets pose; F front camera. Official capture injects Hide/SetWeight/ShowAll/ResetMorph/Save/Load through those same APIs.".into(),
                "vita".into(),
                "Vita hair hidden and Blink=1.0 (bald head, both eyes closed); MPFB2 at rest and fully visible; front camera. Leave-state: show-all, morph reset, both at rest, MPFB2 selected. Then load restores the saved visibility and morph.".into(),
                vec![
                    "00 saved: Vita hair hidden, Blink=1.0, MPFB2 rest and visible, front, marker under Vita. 01 away: show-all, morph reset, both at rest, MPFB2 selected. 02 reloaded saved state. 03/04 are comparisons.".into(),
                    "Yellow floor marker is the live selection cue under the selected character.".into(),
                ],
                true,
            )
        } else if script.project {
            (
                "view-stage-project".into(),
                "One live Bevy window on the accepted view-stage path. A Bevy-free StageProject document (kind \"stage\", schema_version 1) stores both placements (character id + translation + yaw), the selected character id, each figure's SkeletonPose, and the OrbitRig camera (look_at/yaw/pitch/distance), consistent with the accepted single-character project camera. This is not CharacterProject schema 1 or 2; new saves refuse to write the accepted p001-view-project and p001-view-project-r2 files. Official stills inject Save/Load/Select/Rotate/Orbit/Reset through the same functions as the live S/L keys — not a human keypress. Nothing is despawned. No Rapier, no PD, no L3.".into(),
                "Live without --capture: S saves the stage project, L loads it; Ctrl+LMB picks a figure; LMB orbits, RMB pans; [ ] or Tab / 1 / 2 select; -/= rotates the selected figure; R/0 resets that pose; F front camera. Official capture injects Save/Load through those same APIs.".into(),
                "mpfb2".into(),
                "MPFB2 selected, upperarm_r −80° world Z (accepted pick-slice raise), Vita at rest, camera orbited 50°. Leave-state: both poses reset, Vita selected, front camera. Then load restores the saved stage.".into(),
                vec![
                    "00 saved state: both in accepted placements, MPFB2 selected (marker), her right arm raised, Vita at rest, orbit camera. 01 away: both at rest, Vita selected, front camera. 02 reloaded saved state. 03/04 are comparisons.".into(),
                    "Yellow floor marker is the live selection cue under the selected character.".into(),
                ],
                true,
            )
        } else if script.pick {
            (
                "view-stage-pick".into(),
                "One live Bevy window on the accepted view-stage path. Bevy-free pick_figure tests a world ray against each placed character: skinned-mesh triangles first, then bone capsules / a standing placement volume. The live window unprojects Ctrl+LMB with Camera::viewport_to_world and calls that same function, then CharacterStage::select on the hit id. Official stills aim at MPFB2 (who starts unselected), project that point to the screen, unproject, and run pick_figure — not CharacterStage::select(\"mpfb2\") alone, and not a human click (Xvfb). Nothing is despawned. No Rapier, no PD, no L3.".into(),
                "Live without --capture: Ctrl+LMB picks a figure (unmodified LMB still orbits, RMB pans). [ ] or Tab / 1 / 2 remain a keyboard fallback. After a pick, -/= rotates the selected figure, Space plays arm_wave on that figure only. Official capture injects PickAim through the same unproject + pick_figure path.".into(),
                "mpfb2".into(),
                "After the MPFB2 ray pick, upperarm_r −80° world Z (accepted adjust family). On the yawed MPFB2 this raises her right arm; Vita stays at rest.".into(),
                vec![
                    "00 both at rest, front, yellow marker under Vita (initial selection). 01 after pick_figure on an unprojected aim at MPFB2: marker under MPFB2, Vita unedited. 02 MPFB2 upperarm_r −80° world Z (arm raised toward Vita), Vita still unedited. 03/04 are comparisons.".into(),
                    "Yellow floor marker is the live selection cue under the selected character.".into(),
                ],
                false,
            )
        } else {
            (
                "view-stage".into(),
                "One live Bevy window on the existing preview_default_plugins path. Both CC0 characters are spawned as SceneRoots with a Bevy-free CharacterStage placement (translation + yaw). Poses are applied only under each instance's root (they share a bone name Root). Official stills inject Select / PoseEditor::rotate_selected / OrbitRig::orbit, the same functions as the live keys — not a human click, and not CharacterSwitcher (nothing is despawned). No Rapier, no PD, no L3.".into(),
                "Live without --capture: LMB orbit, RMB pan; Ctrl+LMB picks a figure; [ ] or Tab cycles the selected character; 1/V Vita, 2/M MPFB2; -/= rotates the selected figure 10°; X/Y/Z sets the axis; R/0 resets that pose; Space plays arm_wave on the selected figure only; P seeks peak. Official capture injects Select/Rotate/Orbit through those same APIs.".into(),
                "vita".into(),
                "upperarm_r −80° world Z (accepted adjust family); MPFB2 stays at rest.".into(),
                vec![
                    "00 both at rest, front, facing the camera (MPFB2 yawed 180°). 01 Vita's right arm dropped, MPFB2 unchanged. 02 same state after a 50° orbit. 03/04 are comparisons.".into(),
                    "Yellow floor marker is the live selection cue under the selected character.".into(),
                ],
                false,
            )
        };

    let mut bit_identical = None;
    if script.record {
        caption(
            &out.join("00-rest-front.png"),
            "stage  both at rest, front  (Vita left, MPFB2 right)",
        );
        caption(
            &out.join("01-mid-vita-raise-front.png"),
            "stage  Vita mid-raise (~1.56 m);  MPFB2 unmoved",
        );
        // Official peak is the live peak, captioned. Uncaptioned live/playback/export stay for identity checks.
        let live_peak = out.join("_uncaptioned-live-peak.png");
        let play_peak = out.join("_uncaptioned-playback-peak.png");
        let export_peak = out.join("frames/06.png");
        let official_peak = out.join("02-peak-vita-raise-front.png");
        if live_peak.exists() {
            let _ = std::fs::copy(&live_peak, &official_peak);
        }
        caption(
            &official_peak,
            "stage  Vita full peak (~1.63 m);  MPFB2 still unmoved",
        );
        let _ = composite_side_by_side(
            &out.join("00-rest-front.png"),
            &official_peak,
            &out.join("03-compare-rest-vs-peak.png"),
            "both at rest",
            "Vita peak, MPFB2 unmoved",
        );
        let _ = composite_side_by_side(
            &live_peak,
            &play_peak,
            &out.join("04-compare-live-vs-playback-peak.png"),
            "live peak",
            "playback peak (stored poses)",
        );
        bit_identical = files_identical(&live_peak, &play_peak);
        let export_vs_live = files_identical(&live_peak, &export_peak);
        eprintln!(
            "view-stage-record: live vs playback peak bit_identical={:?}, live vs export 06 bit_identical={:?}",
            bit_identical, export_vs_live
        );
    } else if script.project_r2 {
        // Identical captions on 00 and 02 so bit-identity of the restore can be judged.
        let saved_label = "stage  Vita hair hidden, Blink=1.0 (bald, eyes closed);  MPFB2 rest, visible";
        caption(&out.join("00-saved-vita-bald-blink-front.png"), saved_label);
        caption(
            &out.join("01-away-show-all-mpfb2-selected.png"),
            "away  show-all, morph reset, both at rest, MPFB2 selected",
        );
        caption(&out.join("02-reloaded-vita-bald-blink-front.png"), saved_label);
        let _ = composite_side_by_side(
            &out.join("00-saved-vita-bald-blink-front.png"),
            &out.join("02-reloaded-vita-bald-blink-front.png"),
            &out.join("03-compare-save-vs-reload.png"),
            "saved",
            "reloaded",
        );
        let _ = composite_side_by_side(
            &out.join("01-away-show-all-mpfb2-selected.png"),
            &out.join("02-reloaded-vita-bald-blink-front.png"),
            &out.join("04-compare-away-vs-reload.png"),
            "away",
            "reloaded",
        );
        bit_identical = files_identical(
            &out.join("00-saved-vita-bald-blink-front.png"),
            &out.join("02-reloaded-vita-bald-blink-front.png"),
        );
    } else if script.project {
        // Identical captions on 00 and 02 so bit-identity of the restore can be judged.
        let saved_label = "stage  MPFB2 selected, right arm raised, orbit;  Vita at rest";
        caption(&out.join("00-saved-mpfb2-raised-orbit.png"), saved_label);
        caption(
            &out.join("01-away-vita-rest-front.png"),
            "away  Vita selected, both at rest, front",
        );
        caption(&out.join("02-reloaded-mpfb2-raised-orbit.png"), saved_label);
        let _ = composite_side_by_side(
            &out.join("00-saved-mpfb2-raised-orbit.png"),
            &out.join("02-reloaded-mpfb2-raised-orbit.png"),
            &out.join("03-compare-save-vs-reload.png"),
            "saved",
            "reloaded",
        );
        let _ = composite_side_by_side(
            &out.join("01-away-vita-rest-front.png"),
            &out.join("02-reloaded-mpfb2-raised-orbit.png"),
            &out.join("04-compare-away-vs-reload.png"),
            "away",
            "reloaded",
        );
        bit_identical = files_identical(
            &out.join("00-saved-mpfb2-raised-orbit.png"),
            &out.join("02-reloaded-mpfb2-raised-orbit.png"),
        );
    }

    let saved = if script.project {
        StageProject::load_json(&script.project_file).ok()
    } else {
        None
    };
    let report = StageReport {
        command,
        method,
        input,
        placements,
        selected_for_adjust,
        adjustment,
        shots: script.shots.clone(),
        picks: script.picks.clone(),
        project_file: script.project.then(|| script.project_file.display().to_string()),
        project_kind: saved.as_ref().map(|p| p.kind.clone()),
        project_schema_version: saved.as_ref().map(|p| p.schema_version),
        saved_selected: saved.as_ref().map(|p| p.selected.clone()),
        saved_camera: saved.as_ref().map(|p| p.camera),
        save_reload_bit_identical: bit_identical,
        recording_file: script.record.then(|| recs.rec_path.display().to_string()),
        recording_kind: script.record.then(|| recs.recording.kind.clone()),
        recording_schema_version: script.record.then_some(recs.recording.schema_version),
        recording_samples: script.record.then_some(recs.recording.samples.len()),
        vita_mid_hand_y: script.vita_mid_hand_y,
        vita_peak_hand_y: script.vita_peak_hand_y,
        live_vs_playback_peak_bit_identical: if script.record { bit_identical } else { None },
        notes,
    };
    let _ = std::fs::write(
        out.join("stage-report.json"),
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into()),
    );

    if script.record {
        eprintln!(
            "view-stage-record stills written under {} (live_vs_playback_peak={:?}, vita mid={:?} peak={:?})",
            out.display(),
            bit_identical,
            script.vita_mid_hand_y,
            script.vita_peak_hand_y
        );
    } else if script.project_r2 {
        eprintln!(
            "view-stage-project-r2 stills written under {} (bit_identical={:?})",
            out.display(),
            bit_identical
        );
    } else if script.project {
        eprintln!(
            "view-stage-project stills written under {} (bit_identical={:?})",
            out.display(),
            bit_identical
        );
    } else if script.pick {
        caption(
            &out.join("00-both-rest-vita-selected.png"),
            "stage  Vita selected (yellow marker);  both at rest, front",
        );
        caption(
            &out.join("01-picked-mpfb2.png"),
            "picked MPFB2 by ray (marker moved);  Vita still at rest",
        );
        caption(
            &out.join("02-mpfb2-arm-dropped.png"),
            "selected MPFB2  upperarm_r −80° world Z (arm raised);  Vita still at rest",
        );
        let _ = composite_side_by_side(
            &out.join("00-both-rest-vita-selected.png"),
            &out.join("01-picked-mpfb2.png"),
            &out.join("03-compare-marker-moved.png"),
            "Vita selected, both at rest",
            "after pick: marker under MPFB2, Vita unedited",
        );
        let _ = composite_side_by_side(
            &out.join("01-picked-mpfb2.png"),
            &out.join("02-mpfb2-arm-dropped.png"),
            &out.join("04-compare-mpfb2-adjust.png"),
            "after pick, both still at rest",
            "MPFB2 arm raised, Vita unedited",
        );
        eprintln!("view-stage-pick stills written under {}", out.display());
    } else {
        caption(
            &out.join("00-both-rest-front.png"),
            "stage  Vita (left) + MPFB2 (right)  both at rest, front",
        );
        caption(
            &out.join("01-vita-arm-dropped-front.png"),
            "selected Vita  upperarm_r −80° world Z;  MPFB2 still at rest",
        );
        caption(
            &out.join("02-pair-orbit.png"),
            "same stage after orbit  (Vita arm dropped, MPFB2 rest)",
        );
        let _ = composite_side_by_side(
            &out.join("00-both-rest-front.png"),
            &out.join("01-vita-arm-dropped-front.png"),
            &out.join("03-compare-rest-vs-vita-adjust.png"),
            "both at rest",
            "Vita arm dropped, MPFB2 stays put",
        );
        let _ = composite_side_by_side(
            &out.join("01-vita-arm-dropped-front.png"),
            &out.join("02-pair-orbit.png"),
            &out.join("04-compare-front-vs-orbit.png"),
            "front",
            "after orbit",
        );
        eprintln!("view-stage stills written under {}", out.display());
    }
}

fn files_identical(a: &Path, b: &Path) -> Option<bool> {
    let (Ok(x), Ok(y)) = (std::fs::read(a), std::fs::read(b)) else {
        return None;
    };
    Some(x == y)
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
