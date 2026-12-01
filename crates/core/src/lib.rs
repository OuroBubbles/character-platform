//! Engine-agnostic character data model.
//!
//! This crate must not depend on Bevy or Rapier. Skeleton, joints, animation
//! clips, physics definitions, and scene types live here so they can be stored,
//! versioned, and reused behind engine adapters.

pub mod animation;
pub mod asset;
pub mod catalog;
pub mod error;
pub mod humanoid;
pub mod math;
pub mod morph;
pub mod pick;
pub mod physics;
pub mod pose;
pub mod project;
pub mod visibility;
pub mod scene;
pub mod props;
pub mod lights;
pub mod body_shape;
pub mod stage;
pub mod stage_project;
pub mod skeleton;
pub mod soft;
pub mod shape_proxies;
pub mod cloth;
pub mod hair;
pub mod bust;
pub mod writeback;
pub mod timeline;
pub mod blend;
pub mod events;
pub mod face_refit;

pub use animation::{author_arm_wave, author_left_arm_push, author_rest_clip, AnimationClip, AnimationTrack, ClipPlayer, ARM_WAVE_MID, ARM_WAVE_PEAK, LEFT_ARM_PUSH_PEAK};
pub use asset::{AssetCapability, CharacterAsset, CharacterIdentity};
pub use catalog::{grade_from_asset, AssetCatalog, AssetKind, CatalogEntry, CatalogOrigin};
pub use error::CoreError;
pub use humanoid::{adjustable_bones, AdjustableBone, HumanoidMap, HUMANOID_ROLES, is_scene_ready_bone_name};
pub use math::{Transform3, Vec3, Quat, Mat4};
pub use morph::{MorphBind, MorphCatalog, MorphController, MorphExpression, MorphTargetDef};
pub use pick::{bone_aim_point, figure_aim_point, pick_bone, pick_figure, BoneHit, FigureHit, FigureRef, PickMesh, Ray as PickRay};
pub use physics::{
    generate_humanoid, ColliderShape, CollisionProxy, JointDef, JointKind, PdGains,
    PhysicsDefinition, PhysicsGenConfig, RigidBodyDef, DEFAULT_PHYSICS_HZ,
};
pub use pose::{max_world_translation_error, skeleton_pose_from_bodies, BodyState, PoseBuffer, SkeletonPose};
pub use project::{CharacterProject, ProjectCamera, ProjectClip, ProjectMorph, ProjectMorphWeight, ProjectVisibility, PROJECT_SCHEMA_VERSION, PROJECT_SCHEMA_VERSION_MIN};
pub use visibility::{MeshPart, MeshPrimitiveRef, PartVisibility};
pub use scene::{SceneInstance, SceneNode};
pub use props::{shove_target, PropMotion, PropShape, PropState, RigidProp, SceneProps, SHOVE_DELTA, SHOVE_DURATION};
pub use lights::{imported_material_names, AmbientLightParams, DirectionalKey, LightSetup, SceneLighting};
pub use body_shape::{canonical_body_shape_id, is_body_shape_name, is_face_shape_name, is_official_shape_name, BodyShape, KNOWN_BODY_SHAPE_IDS, KNOWN_FACE_SHAPE_IDS};
pub use stage::{CharacterStage, StagePlacement, STAGE_HALF_SPACING_M, STAGE_SCHEMA_VERSION};
pub use stage_project::{
    StageFigureState, StageProject, STAGE_PROJECT_KIND, STAGE_PROJECT_SCHEMA_VERSION,
    STAGE_PROJECT_SCHEMA_VERSION_MIN, accepted_character_project_paths,
    accepted_stage_project_paths, is_accepted_character_project_path,
    is_accepted_stage_project_path,
};
pub use skeleton::{Bone, BoneId, Skeleton};
pub use soft::{
    build_front_thigh_region, deform_bind_positions, deform_world_positions, poisson_bulge_forces, volume_forces,
    SkinnedMeshData, SkinnedMorphTarget, SoftRegionDef, SoftParticleDef, SoftSpringDef, SoftVertexBind,
};
pub use shape_proxies::{
    apply_morph_bind_positions, build_front_thigh_region_shaped, mesh_with_body_shape,
    refit_proxies_from_shaped_mesh, skin_mesh_positions, ProxyRefitDelta, ProxyRefitReport,
};
pub use cloth::{build_vita_skirt_region, VITA_SKIRT_PRESS_COL};
pub use hair::{build_vita_hair_region, hair_tip_indices, is_vita_hair_joint, welded_hair_positions};
pub use bust::build_vita_bust_region;
pub use writeback::{writeback_document, WritebackDocument, WRITEBACK_FPS};
pub use timeline::{default_marks_for, Timeline, TimelineMark};
pub use blend::{blend_clip_samples, blend_poses, PoseBlend};
pub use events::{event_lighting, EventedTimeline, FiredEvent, InteractionMarker, InteractionTrack};
pub use face_refit::{is_face_accessory_name, FaceAccessoryRefit, UnskinnedMesh, FACE_ACCESSORY_MESH_NAMES};

pub const DATA_FORMAT_VERSION: u32 = 1;
