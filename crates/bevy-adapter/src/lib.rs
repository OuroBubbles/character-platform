//! Bevy rendering adapter. Applies engine-agnostic skeleton poses to a loaded glTF
//! character and writes stills. This crate depends on Bevy; core types do not.

use std::collections::HashMap;
use std::path::PathBuf;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::mesh::skinning::SkinnedMesh;
use bevy::render::settings::{RenderCreation, WgpuFeatures, WgpuSettings};
use bevy::render::RenderPlugin;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use character_core::math::Transform3;
use character_core::pose::SkeletonPose;
use character_core::{is_scene_ready_bone_name, Skeleton};

mod materials;
pub use materials::{apply_preview_material_fix, PreviewMaterialFix};

/// Bind-pose and current world transform of a bone that unskinned meshes follow.
#[derive(Clone, Debug)]
pub struct FollowBone {
    pub name: String,
    pub rest_world: Transform3,
    pub current_world: Transform3,
}

/// One still to capture after the glTF is loaded.
#[derive(Clone, Debug)]
pub struct StillJob {
    pub output: PathBuf,
    pub locals_by_name: HashMap<String, Transform3>,
    /// Unskinned accessory meshes (eyes, teeth, …) are parented to the rig, not
    /// the head, and have no skin joints. After bone locals are applied they are
    /// moved by `current * rest^{-1}` of this bone so they stay on the face.
    pub follow: Option<FollowBone>,
    /// Optional bind-pose vertex override for a skinned mesh (soft tissue).
    /// `positions` is the full bind-pose buffer of the named / counted mesh.
    pub soft_deform: Option<SoftMeshDeform>,
    /// Additional bind-pose overrides (e.g. hair + body on Vita L3). Each
    /// entry is applied to skinned meshes whose vertex count matches.
    pub soft_deforms: Vec<SoftMeshDeform>,
    /// Optional kinematic probe drawn as a translucent sphere.
    pub probe: Option<ProbeVisual>,
    /// Optional per-still camera (close-up vs full-body).
    pub camera_eye: Option<Vec3>,
    pub camera_look_at: Option<Vec3>,
}

/// Bind-pose positions to write onto a skinned mesh before GPU skinning.
#[derive(Clone, Debug)]
pub struct SoftMeshDeform {
    pub vertex_count: usize,
    pub positions: Vec<[f32; 3]>,
}

/// Visual for the kinematic press probe.
#[derive(Clone, Debug)]
pub struct ProbeVisual {
    pub translation: Vec3,
    pub radius: f32,
    pub visible: bool,
}

impl StillJob {
    pub fn from_pose(output: impl Into<PathBuf>, skeleton: &Skeleton, pose: &SkeletonPose) -> Self {
        let mut locals_by_name = HashMap::new();
        for (i, bone) in skeleton.bones.iter().enumerate() {
            if let Some(local) = pose.locals.get(i) {
                locals_by_name.insert(bone.name.clone(), *local);
            }
        }
        let follow = skeleton.find_by_name("head").and_then(|bone| {
            let rest = *skeleton.rest_world().get(bone.id.index())?;
            let current = *pose.worlds.get(bone.id.index())?;
            Some(FollowBone {
                name: "head".into(),
                rest_world: rest,
                current_world: current,
            })
        });
        Self {
            output: output.into(),
            locals_by_name,
            follow,
            soft_deform: None,
            soft_deforms: Vec::new(),
            probe: None,
            camera_eye: None,
            camera_look_at: None,
        }
    }

    pub fn deforms(&self) -> Vec<&SoftMeshDeform> {
        let mut out = Vec::new();
        if let Some(d) = self.soft_deform.as_ref() {
            out.push(d);
        }
        out.extend(self.soft_deforms.iter());
        out
    }
}

/// Preview camera used by Prototype 001 stills and the interactive window.
pub const P001_WIDTH: u32 = 1280;
pub const P001_HEIGHT: u32 = 720;
pub const P001_CAMERA_EYE: Vec3 = Vec3::new(1.65, 1.25, 2.35);
pub const P001_LOOK_AT: Vec3 = Vec3::new(0.0, 0.95, 0.05);
/// Vita (VRM) faces -Z at rest; this is the P001 eye with Z flipped
/// and a slightly higher look-at for her ~1.62 m height.
pub const VITA_CAMERA_EYE: Vec3 = Vec3::new(1.65, 1.35, -2.45);
pub const VITA_LOOK_AT: Vec3 = Vec3::new(0.0, 1.05, 0.0);

/// Software-GL-safe DefaultPlugins (Fifo present, no GPU culling).
pub fn preview_default_plugins(
    title: impl Into<String>,
    width: u32,
    height: u32,
    asset_dir: PathBuf,
) -> impl PluginGroup {
    let mut wgpu_settings = WgpuSettings::default();
    wgpu_settings.disabled_features = Some(
        WgpuFeatures::MULTI_DRAW_INDIRECT
            | WgpuFeatures::INDIRECT_FIRST_INSTANCE
            | WgpuFeatures::PUSH_CONSTANTS,
    );
    DefaultPlugins
        .set(RenderPlugin {
            render_creation: RenderCreation::Automatic(wgpu_settings),
            synchronous_pipeline_compilation: true,
            ..default()
        })
        .set(WindowPlugin {
            primary_window: Some(Window {
                title: title.into(),
                resolution: (width as f32, height as f32).into(),
                visible: true,
                present_mode: bevy::window::PresentMode::Fifo,
                ..default()
            }),
            ..default()
        })
        .set(AssetPlugin {
            file_path: asset_dir.to_string_lossy().into_owned(),
            ..default()
        })
        .set(bevy::log::LogPlugin {
            level: bevy::log::Level::WARN,
            filter: "wgpu=error,naga=error,bevy_render=warn".into(),
            ..default()
        })
}


/// Lights, camera, ground, and the glTF character. Call after `preview_default_plugins`.
pub fn add_preview_scene(
    app: &mut App,
    gltf_file: String,
    ground_y: f32,
    eye: Vec3,
    look_at: Vec3,
) {
    app.insert_resource(ClearColor(Color::srgb(0.16, 0.17, 0.20)))
        .insert_resource(AmbientLight {
            color: Color::WHITE,
            brightness: 400.0,
            affects_lightmapped_meshes: true,
        })
        .insert_resource(GroundY(ground_y))
        .insert_resource(CameraRig { eye, look_at })
        .insert_resource(GltfFileName(gltf_file))
        .insert_resource(Accessories::default())
        .insert_resource(SceneReady(false))
        .init_resource::<PreviewMaterialFix>()
        .add_systems(Startup, setup_preview_scene)
        .add_systems(
            Update,
            (detect_scene_ready, apply_preview_material_fix, record_accessories),
        );
}

#[derive(Clone, Debug)]
pub struct RenderConfig {

    pub asset_dir: PathBuf,
    pub gltf_file: String,
    pub width: u32,
    pub height: u32,
    pub ground_y: f32,
    pub look_at: Vec3,
    pub camera_eye: Vec3,
    pub jobs: Vec<StillJob>,
}

#[derive(Resource)]
struct Jobs(Vec<StillJob>);

#[derive(Resource)]
pub struct SceneReady(pub bool);

#[derive(Resource)]
struct WaitFrames(u32);

#[derive(Resource)]
struct GroundY(f32);

#[derive(Resource)]
struct CameraRig {
    eye: Vec3,
    look_at: Vec3,
}

#[derive(Resource)]
struct ShotState {
    index: usize,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Apply,
    Wait,
    Capture,
    AfterCapture,
}

#[derive(Resource)]
struct GltfFileName(String);

/// Render a queue of stills and write PNG files. Blocks until the Bevy app exits.
pub fn render_stills(config: RenderConfig) -> Result<(), String> {
    if config.jobs.is_empty() {
        return Err("no still jobs".into());
    }
    let asset_dir = config.asset_dir.clone();
    if !asset_dir.join(&config.gltf_file).exists() {
        return Err(format!(
            "asset not found: {}",
            asset_dir.join(&config.gltf_file).display()
        ));
    }

    let mut app = App::new();
    app.add_plugins(preview_default_plugins(
        "character-platform p001",
        config.width,
        config.height,
        asset_dir,
    ))
    .insert_resource(ClearColor(Color::srgb(0.16, 0.17, 0.20)))
    .insert_resource(Jobs(config.jobs))
    .insert_resource(SceneReady(false))
    .insert_resource(WaitFrames(0))
    .insert_resource(GroundY(config.ground_y))
    .insert_resource(CameraRig {
        eye: config.camera_eye,
        look_at: config.look_at,
    })
    .insert_resource(ShotState {
        index: 0,
        phase: Phase::Apply,
    })
    .insert_resource(AmbientLight {
        color: Color::WHITE,
        brightness: 400.0,
        affects_lightmapped_meshes: true,
    })
    .insert_resource(GltfFileName(config.gltf_file))
    .insert_resource(Accessories::default())
    .insert_resource(BindPoseBackup::default())
    .init_resource::<PreviewMaterialFix>()
    .add_systems(Startup, setup_preview_scene)
    .add_systems(
        Update,
        (
            detect_scene_ready,
            apply_preview_material_fix,
            record_accessories,
            drive_stills,
        )
            .chain(),
    );

    app.run();
    Ok(())
}

pub(crate) fn setup_preview_scene(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    file: Res<GltfFileName>,
    ground_y: Res<GroundY>,
    camera: Res<CameraRig>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let scene = asset_server.load(GltfAssetLabel::Scene(0).from_asset(file.0.clone()));
    commands.spawn(SceneRoot(scene));

    commands.spawn((
        Camera3d::default(),
        Transform::from_translation(camera.eye).looking_at(camera.look_at, Vec3::Y),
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
        Mesh3d(meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(4.0)))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.42, 0.43, 0.45),
            perceptual_roughness: 0.95,
            metallic: 0.0,
            ..default()
        })),
        Transform::from_xyz(0.0, ground_y.0, 0.0),
        SceneProp,
    ));

    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.042))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.55, 0.75, 0.95, 0.38),
            perceptual_roughness: 0.4,
            metallic: 0.0,
            alpha_mode: AlphaMode::Blend,
            unlit: false,
            ..default()
        })),
        Transform::from_xyz(0.0, -10.0, 0.0),
        Visibility::Hidden,
        SoftProbeVis,
        SceneProp,
    ));
}

/// Marker for meshes we spawned (ground) that must not follow the head.
#[derive(Component)]
pub struct SceneProp;

#[derive(Component)]
struct SoftProbeVis;

#[derive(Resource, Default)]
struct BindPoseBackup(Vec<(Handle<Mesh>, Vec<[f32; 3]>)>);

#[derive(Resource, Default)]
pub struct Accessories {
    pub ready: bool,
    /// (entity, rest world transform)
    pub items: Vec<(Entity, Transform)>,
    /// Node / mesh names parallel to `items` (may be empty).
    pub names: Vec<String>,
    /// Optional rest-space refit (face accessories) applied *before* the
    /// head pose follow: `T_pose * T_refit * rest_world`. Empty or shorter
    /// than `items` means identity for those entries, so existing viewers
    /// keep the pose-follow-only behaviour.
    pub rest_refit: Vec<Transform>,
}


/// Apply a skeleton pose plus head-followed accessories to the loaded glTF scene.
pub fn apply_skeleton_pose(
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    names: &Query<(Entity, &Name)>,
    transforms: &mut Query<&mut Transform>,
    accessories: &Accessories,
) {
    let job = StillJob::from_pose(std::path::PathBuf::from("unused"), skeleton, pose);
    apply_locals(&job.locals_by_name, names, transforms);
    if let Some(follow) = job.follow.as_ref() {
        apply_accessories(follow, accessories, transforms);
    }
}

/// Bevy 0.16 fires `SceneInstanceReady` as an observer Trigger, not a regular
/// EventReader event. Detect readiness by waiting for a known bone Name instead.
pub fn detect_scene_ready(mut ready: ResMut<SceneReady>, names: Query<&Name>) {
    if ready.0 {
        return;
    }
    if names.iter().any(|n| is_scene_ready_bone_name(n.as_str())) {
        ready.0 = true;
    }
}

pub fn tf_from_core(t: Transform3) -> Transform {
    Transform {
        translation: Vec3::new(t.translation.x, t.translation.y, t.translation.z),
        rotation: Quat::from_xyzw(t.rotation.x, t.rotation.y, t.rotation.z, t.rotation.w),
        scale: Vec3::new(t.scale.x, t.scale.y, t.scale.z),
    }
}

pub fn apply_locals(
    locals: &HashMap<String, Transform3>,
    names: &Query<(Entity, &Name)>,
    transforms: &mut Query<&mut Transform>,
) {
    for (entity, name) in names.iter() {
        if let Some(local) = locals.get(name.as_str()) {
            if let Ok(mut tf) = transforms.get_mut(entity) {
                *tf = tf_from_core(*local);
            }
        }
    }
}

/// Cache rest-world poses of unskinned character meshes (eyes, lashes, brows,
/// teeth, tongue). They are siblings of the skinned body under the rig, not
/// children of `head`, so applying bone locals alone leaves them at rest.
pub fn record_accessories(
    ready: Res<SceneReady>,
    mut acc: ResMut<Accessories>,
    meshes: Query<(Entity, &GlobalTransform, Option<&Name>), (With<Mesh3d>, Without<SkinnedMesh>, Without<SceneProp>)>,
    skinned: Query<Entity, (With<Mesh3d>, With<SkinnedMesh>)>,
) {
    if acc.ready || !ready.0 {
        return;
    }
    let mut items: Vec<(Entity, Transform)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (e, g, name) in meshes.iter() {
        items.push((e, g.compute_transform()));
        names.push(name.map(|n| n.to_string()).unwrap_or_default());
    }
    // Vita (and other VRMs) are fully skinned — Face/Body/Hair have joints.
    // There are no unskinned accessories to wait for; an empty list is correct
    // and we must not stall still capture. MPFB2 still records eyes/teeth here.
    if items.is_empty() {
        if skinned.iter().count() == 0 {
            return;
        }
        acc.items = vec![];
        acc.names = vec![];
        acc.rest_refit = vec![];
        acc.ready = true;
        return;
    }
    acc.items = items;
    acc.names = names;
    acc.rest_refit = vec![];
    acc.ready = true;
}

pub fn apply_accessories(follow: &FollowBone, acc: &Accessories, transforms: &mut Query<&mut Transform>) {
    let delta = tf_from_core(follow.current_world.mul_transform(follow.rest_world.inverse()));
    for (i, (entity, rest_world)) in acc.items.iter().enumerate() {
        if let Ok(mut tf) = transforms.get_mut(*entity) {
            // Accessories were authored in rig/world space (identity local on
            // an identity rig). Applying the head's rest→current delta keeps
            // them attached when the head moves. An optional rest-space
            // face-shape refit is applied first so morphs and pose compose
            // as T_pose * T_refit * rest, and is identity when unset.
            let rest = if let Some(r) = acc.rest_refit.get(i) {
                r.mul_transform(*rest_world)
            } else {
                *rest_world
            };
            *tf = delta.mul_transform(rest);
        }
    }
}

fn drive_stills(
    mut commands: Commands,
    ready: Res<SceneReady>,
    acc: Res<Accessories>,
    jobs: Res<Jobs>,
    mut state: ResMut<ShotState>,
    mut wait: ResMut<WaitFrames>,
    names: Query<(Entity, &Name)>,
    mut xforms: Query<&mut Transform>,
    mut exit: EventWriter<AppExit>,
    mut meshes: ResMut<Assets<Mesh>>,
    skinned: Query<&Mesh3d, With<SkinnedMesh>>,
    mut backup: ResMut<BindPoseBackup>,
    probe_e: Query<Entity, With<SoftProbeVis>>,
    cam_e: Query<Entity, With<Camera3d>>,
    mut vis_q: Query<&mut Visibility>,
) {
    if !ready.0 || !acc.ready {
        return;
    }
    if state.index >= jobs.0.len() {
        if wait.0 == 0 {
            wait.0 = 12;
            return;
        }
        wait.0 -= 1;
        if wait.0 == 0 {
            exit.write(AppExit::Success);
        }
        return;
    }

    match state.phase {
        Phase::Apply => {
            let job = &jobs.0[state.index];
            apply_locals(&job.locals_by_name, &names, &mut xforms);
            if let Some(follow) = job.follow.as_ref() {
                apply_accessories(follow, &acc, &mut xforms);
            }
            apply_soft_deform(job.deforms(), &mut meshes, &skinned, &mut backup);
            if let Ok(entity) = probe_e.single() {
                if let Some(probe) = job.probe.as_ref() {
                    if let Ok(mut tf) = xforms.get_mut(entity) {
                        tf.translation = probe.translation;
                        let s = probe.radius / 0.042;
                        tf.scale = Vec3::splat(s);
                    }
                    if let Ok(mut vis) = vis_q.get_mut(entity) {
                        *vis = if probe.visible { Visibility::Visible } else { Visibility::Hidden };
                    }
                } else if let Ok(mut vis) = vis_q.get_mut(entity) {
                    *vis = Visibility::Hidden;
                }
            }
            if let (Some(eye), Some(look)) = (job.camera_eye, job.camera_look_at) {
                if let Ok(entity) = cam_e.single() {
                    if let Ok(mut tf) = xforms.get_mut(entity) {
                        *tf = Transform::from_translation(eye).looking_at(look, Vec3::Y);
                    }
                }
            }
            state.phase = Phase::Wait;
            wait.0 = 8;
        }
        Phase::Wait => {
            if wait.0 > 0 {
                wait.0 -= 1;
                return;
            }
            state.phase = Phase::Capture;
        }
        Phase::Capture => {
            let path = jobs.0[state.index].output.clone();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path));
            state.phase = Phase::AfterCapture;
            wait.0 = 12;
        }
        Phase::AfterCapture => {
            if wait.0 > 0 {
                wait.0 -= 1;
                return;
            }
            state.index += 1;
            state.phase = Phase::Apply;
            wait.0 = 0;
        }
    }
}


fn apply_soft_deform(
    deforms: Vec<&SoftMeshDeform>,
    meshes: &mut Assets<Mesh>,
    skinned: &Query<&Mesh3d, With<SkinnedMesh>>,
    backup: &mut BindPoseBackup,
) {
    // Snapshot every skinned bind pose once so Vita's multi-primitive
    // Body.baked (seven meshes with the same vertex count) can all be
    // restored and rewritten together. MPFB2 still has a single `base`.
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
    // Restore original bind pose first so a still without a deform is clean.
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
    if deforms.is_empty() {
        return;
    }
    for d in deforms {
        for (handle, orig) in &backup.0 {
            if orig.len() != d.vertex_count {
                continue;
            }
            if let Some(mesh) = meshes.get_mut(handle) {
                if let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(pos)) =
                    mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                {
                    let n = pos.len().min(d.positions.len());
                    pos[..n].copy_from_slice(&d.positions[..n]);
                }
            }
        }
    }
}
