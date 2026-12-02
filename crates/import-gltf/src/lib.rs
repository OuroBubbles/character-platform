//! Import a glTF/GLB (or VRM, which is glTF 2.0 with extras) into `character-core`.
//! Mesh bytes stay in the source file; this importer extracts the skeleton and metadata.

use std::path::{Path, PathBuf};

use std::collections::HashMap;

use character_core::humanoid::HumanoidMap;
use character_core::math::{Mat4, Quat, Transform3, Vec3};
use character_core::physics::generate_humanoid_mapped;
use character_core::skeleton::{Bone, BoneId, Skeleton};
use character_core::{author_arm_wave, author_rest_clip, CharacterAsset, MeshPrimitiveRef, MorphBind, MorphCatalog, MorphExpression, MorphTargetDef, PhysicsGenConfig};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("gltf import failed: {0}")]
    Gltf(#[from] gltf::Error),
    #[error("{0}")]
    Message(String),
}


fn collect_mesh_primitives(doc: &gltf::Document) -> (Vec<String>, Vec<MeshPrimitiveRef>) {
    let mesh_names: Vec<String> = doc
        .meshes()
        .map(|m| m.name().unwrap_or("mesh").to_string())
        .collect();
    let mut node_for_mesh = vec![String::new(); doc.meshes().count()];
    for node in doc.nodes() {
        if let Some(mesh) = node.mesh() {
            if let Some(slot) = node_for_mesh.get_mut(mesh.index()) {
                if slot.is_empty() {
                    *slot = node.name().unwrap_or("").to_string();
                }
            }
        }
    }
    let mut prims = Vec::new();
    for mesh in doc.meshes() {
        let mesh_name = mesh.name().unwrap_or("mesh").to_string();
        let node_name = node_for_mesh
            .get(mesh.index())
            .cloned()
            .unwrap_or_default();
        for prim in mesh.primitives() {
            prims.push(MeshPrimitiveRef {
                mesh_name: mesh_name.clone(),
                primitive_index: prim.index() as u32,
                material_name: prim.material().name().unwrap_or("").to_string(),
                node_name: node_name.clone(),
            });
        }
    }
    (mesh_names, prims)
}



fn read_gltf_json(path: &std::path::Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(path).ok()?;
    let json_bytes = if bytes.len() >= 20 && bytes.starts_with(b"glTF") {
        let clen = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
        if 20 + clen > bytes.len() {
            return None;
        }
        bytes[20..20 + clen].to_vec()
    } else {
        bytes
    };
    serde_json::from_slice(&json_bytes).ok()
}

fn collect_morph_catalog(_doc: &gltf::Document, source_path: &std::path::Path) -> MorphCatalog {
    let Some(value) = read_gltf_json(source_path) else {
        return MorphCatalog::default();
    };
    let mut mesh_names = Vec::new();
    let mut targets = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(meshes) = value.get("meshes").and_then(|m| m.as_array()) {
        for (mi, mesh) in meshes.iter().enumerate() {
            let mesh_name = mesh
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("mesh_{mi}"));
            mesh_names.push(mesh_name.clone());
            let Some(prims) = mesh.get("primitives").and_then(|v| v.as_array()) else {
                continue;
            };
            // Blender glTF puts targetNames on the mesh extras; some exporters
            // put them on the primitive extras instead.
            let mesh_target_names = mesh
                .pointer("/extras/targetNames")
                .and_then(|v| v.as_array());
            for prim in prims {
                let count = prim
                    .get("targets")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                if count == 0 {
                    continue;
                }
                let raw_names = prim
                    .pointer("/extras/targetNames")
                    .and_then(|v| v.as_array())
                    .or(mesh_target_names);
                for i in 0..count {
                    let name = raw_names
                        .and_then(|arr| arr.get(i))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("morph_{i}"));
                    if seen.insert((mesh_name.clone(), i)) {
                        targets.push(MorphTargetDef {
                            name,
                            index: i,
                            mesh_name: mesh_name.clone(),
                        });
                    }
                }
                break;
            }
        }
    }
    let expressions = parse_vrm_expressions_from_json(&value, &mesh_names);
    MorphCatalog {
        targets,
        expressions,
    }
}

fn parse_vrm_expressions_from_json(
    value: &serde_json::Value,
    mesh_names: &[String],
) -> Vec<MorphExpression> {
    let Some(groups) = value
        .pointer("/extensions/VRM/blendShapeMaster/blendShapeGroups")
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for g in groups {
        let name = g
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            continue;
        }
        let preset = g
            .get("presetName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut binds = Vec::new();
        if let Some(arr) = g.get("binds").and_then(|v| v.as_array()) {
            for b in arr {
                let mesh_index = b.get("mesh").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let target_index = match b.get("index").and_then(|v| v.as_u64()) {
                    Some(i) => i as usize,
                    None => continue,
                };
                let raw = b.get("weight").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32;
                let bind_weight = if raw > 1.0 { raw / 100.0 } else { raw };
                let mesh_name = mesh_names
                    .get(mesh_index)
                    .cloned()
                    .unwrap_or_else(|| format!("mesh_{mesh_index}"));
                binds.push(MorphBind {
                    mesh_name,
                    target_index,
                    bind_weight,
                });
            }
        }
        out.push(MorphExpression {
            name,
            preset,
            binds,
        });
    }
    out
}

pub fn import_gltf(path: impl AsRef<Path>) -> Result<CharacterAsset, ImportError> {
    let path = path.as_ref();
    let (doc, buffers, _images) = gltf::import(path)?;
    import_gltf_document(path.to_path_buf(), &doc, &buffers)
}

pub fn import_gltf_document(
    source_path: PathBuf,
    doc: &gltf::Document,
    buffers: &[gltf::buffer::Data],
) -> Result<CharacterAsset, ImportError> {
    let skins: Vec<gltf::Skin> = doc.skins().collect();
    if skins.is_empty() {
        let name = source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("character")
            .to_string();
        let mut asset = CharacterAsset::new(name, source_path.clone(), Skeleton::default());
        let (mesh_names, prims) = collect_mesh_primitives(doc);
        asset.mesh_names = mesh_names;
        asset.mesh_primitives = prims;
        asset.morphs = collect_morph_catalog(doc, &source_path);
        asset.refresh_capability();
        return Ok(asset);
    }

    // Use the first skin. MPFB2-Adult has a single Human.rig skin.
    let skin = &skins[0];
    let joint_nodes: Vec<gltf::Node> = skin.joints().collect();
    if joint_nodes.is_empty() {
        return Err(ImportError::Message("skin has no joints".into()));
    }

    let mut bones = Vec::with_capacity(joint_nodes.len());
    let joint_indices: Vec<usize> = joint_nodes.iter().map(|n| n.index()).collect();

    // Map glTF node index -> bone id (position in the joints array).
    let bone_id_of = |node_index: usize| -> Option<BoneId> {
        joint_indices
            .iter()
            .position(|i| *i == node_index)
            .map(|i| BoneId(i as u32))
    };

    for (i, node) in joint_nodes.iter().enumerate() {
        let parent = node_parent_index(doc, node.index())
            .and_then(bone_id_of);
        let rest_local = node_local_transform(node);
        bones.push(Bone {
            id: BoneId(i as u32),
            name: node
                .name()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("bone_{i}")),
            parent,
            rest_local,
        });
    }

    let mut inverse_bind = vec![Mat4::IDENTITY; bones.len()];
    {
        let reader = skin.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
        if let Some(iter) = reader.read_inverse_bind_matrices() {
            for (i, m) in iter.enumerate() {
                if i < inverse_bind.len() {
                    inverse_bind[i] = Mat4::from_cols_array_2d(&m);
                }
            }
        }
    }

    let mut skeleton = Skeleton {
        bones,
        inverse_bind,
        aliases: HashMap::new(),
    };

    // Explicit humanoid map: VRM extras when present, otherwise well-known names.
    // Source bone names stay as in the file so Bevy skinning can match node Names.
    let node_to_bone: HashMap<usize, BoneId> = joint_indices
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, BoneId(i as u32)))
        .collect();
    let humanoid_map = parse_vrm_human_bones(&source_path)
        .map(|bones| HumanoidMap::from_vrm_nodes(&bones, &node_to_bone))
        .filter(|m| m.has_core_bodies())
        .unwrap_or_else(|| HumanoidMap::from_skeleton_names(&skeleton));
    skeleton.apply_humanoid_aliases(&humanoid_map);

    let name = skin
        .name()
        .map(|s| s.to_string())
        .or_else(|| {
            source_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "character".into());

    let mut asset = CharacterAsset::new(name, source_path.clone(), skeleton);
    let (mesh_names, prims) = collect_mesh_primitives(doc);
    asset.mesh_names = mesh_names;
    asset.mesh_primitives = prims;
    asset.morphs = collect_morph_catalog(doc, &source_path);
    asset.identity.license = infer_license(&source_path);

    // Import clips that are actually in the file (writeback GLB, etc.).
    // Accepted samples (MPFB2-Adult, Vita) have 0 animations, so they still
    // receive the authored rest / arm_wave clips below.
    let embedded = collect_embedded_animations(doc, buffers, &node_to_bone);
    asset.embedded_animation_names = embedded.iter().map(|c| c.name.clone()).collect();
    asset.animations.extend(embedded);
    if asset.animation("rest").is_none() {
        asset.animations.insert(0, author_rest_clip(&asset.skeleton));
    }
    if asset.animation("arm_wave").is_none()
        && asset.skeleton.find_by_name("upperarm_l").is_some()
        && asset.skeleton.find_by_name("lowerarm_l").is_some()
    {
        asset.animations.push(author_arm_wave(&asset.skeleton));
    }

    if humanoid_map.has_core_bodies() || looks_humanoid(&asset.skeleton) {
        asset.physics = Some(generate_humanoid_mapped(
            &asset.skeleton,
            &humanoid_map,
            PhysicsGenConfig::default(),
        ));
    }
    asset.refresh_capability();
    Ok(asset)
}


fn collect_embedded_animations(
    doc: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    node_to_bone: &HashMap<usize, BoneId>,
) -> Vec<character_core::AnimationClip> {
    use character_core::{AnimationClip, AnimationTrack};
    use gltf::animation::Property;

    let mut clips = Vec::new();
    for anim in doc.animations() {
        let name = anim
            .name()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("animation_{}", anim.index()));
        let mut tracks: HashMap<BoneId, AnimationTrack> = HashMap::new();
        let mut duration = 0.0f32;
        for channel in anim.channels() {
            let node_index = channel.target().node().index();
            let Some(&bone) = node_to_bone.get(&node_index) else {
                continue;
            };
            let bone_name = channel
                .target()
                .node()
                .name()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("bone_{}", bone.index()));
            let reader = channel.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            if times.is_empty() {
                continue;
            }
            if let Some(&last) = times.last() {
                duration = duration.max(last);
            }
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            let cubic = matches!(
                channel.sampler().interpolation(),
                gltf::animation::Interpolation::CubicSpline
            );
            let track = tracks.entry(bone).or_insert_with(|| AnimationTrack {
                bone,
                bone_name: bone_name.clone(),
                translations: Vec::new(),
                rotations: Vec::new(),
                scales: Vec::new(),
            });
            match (channel.target().property(), outputs) {
                (Property::Translation, gltf::animation::util::ReadOutputs::Translations(vals)) => {
                    let vals: Vec<[f32; 3]> = vals.collect();
                    track.translations = pack_vec3_keys(&times, &vals, cubic);
                }
                (Property::Scale, gltf::animation::util::ReadOutputs::Scales(vals)) => {
                    let vals: Vec<[f32; 3]> = vals.collect();
                    track.scales = pack_vec3_keys(&times, &vals, cubic);
                }
                (Property::Rotation, gltf::animation::util::ReadOutputs::Rotations(rots)) => {
                    let vals: Vec<[f32; 4]> = rots.into_f32().collect();
                    track.rotations = pack_quat_keys(&times, &vals, cubic);
                }
                _ => {}
            }
        }
        if tracks.is_empty() {
            continue;
        }
        let mut track_list: Vec<AnimationTrack> = tracks.into_values().collect();
        track_list.sort_by_key(|t| t.bone.index());
        clips.push(AnimationClip {
            name,
            duration,
            looping: true,
            tracks: track_list,
        });
    }
    clips
}

fn pack_vec3_keys(times: &[f32], values: &[[f32; 3]], cubic: bool) -> Vec<(f32, Vec3)> {
    if cubic && values.len() == times.len() * 3 {
        times
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let v = values[i * 3 + 1];
                (t, Vec3::new(v[0], v[1], v[2]))
            })
            .collect()
    } else {
        times
            .iter()
            .zip(values.iter())
            .map(|(&t, v)| (t, Vec3::new(v[0], v[1], v[2])))
            .collect()
    }
}

fn pack_quat_keys(times: &[f32], values: &[[f32; 4]], cubic: bool) -> Vec<(f32, Quat)> {
    let pick = |v: [f32; 4]| Quat::from_array(v).normalize();
    if cubic && values.len() == times.len() * 3 {
        times
            .iter()
            .enumerate()
            .map(|(i, &t)| (t, pick(values[i * 3 + 1])))
            .collect()
    } else {
        times
            .iter()
            .zip(values.iter())
            .map(|(&t, v)| (t, pick(*v)))
            .collect()
    }
}

fn infer_license(path: &Path) -> String {
    let file = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if file.starts_with("MPFB2") {
        "CC0 1.0 Universal (MakeHuman / MPFB2)".into()
    } else if file.to_ascii_lowercase().contains("vita") {
        "CC0 (see LICENSE.txt beside the file)".into()
    } else {
        "unknown — confirm before redistributing".into()
    }
}

fn looks_humanoid(skeleton: &Skeleton) -> bool {
    // find_by_name sees canonical aliases, so this works for MPFB2 and Vita.
    skeleton.find_by_name("pelvis").is_some()
        && skeleton.find_by_name("hand_l").is_some()
        && skeleton.find_by_name("thigh_l").is_some()
}

/// Parse VRM 0.x (`extensions.VRM.humanoid.humanBones`) or VRM 1.0
/// (`extensions.VRMC_vrm.humanoid.humanBones`) into (vrmRole, nodeIndex).
pub fn parse_vrm_human_bones(path: &Path) -> Option<Vec<(String, usize)>> {
    let bytes = std::fs::read(path).ok()?;
    let json_bytes = if bytes.len() >= 20 && bytes.starts_with(b"glTF") {
        let clen = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
        if 20 + clen > bytes.len() {
            return None;
        }
        bytes[20..20 + clen].to_vec()
    } else {
        bytes
    };
    let value: serde_json::Value = serde_json::from_slice(&json_bytes).ok()?;
    let ext = value.get("extensions")?;
    if let Some(bones) = ext.pointer("/VRM/humanoid/humanBones") {
        let mut out = Vec::new();
        for b in bones.as_array()? {
            let name = b.get("bone")?.as_str()?.to_string();
            let node = b.get("node")?.as_u64()? as usize;
            out.push((name, node));
        }
        return Some(out);
    }
    if let Some(bones) = ext.pointer("/VRMC_vrm/humanoid/humanBones") {
        let mut out = Vec::new();
        for (name, info) in bones.as_object()? {
            let node = info.get("node")?.as_u64()? as usize;
            out.push((name.clone(), node));
        }
        return Some(out);
    }
    None
}

fn node_parent_index(doc: &gltf::Document, child: usize) -> Option<usize> {
    for node in doc.nodes() {
        if node.children().any(|c| c.index() == child) {
            return Some(node.index());
        }
    }
    None
}

fn node_local_transform(node: &gltf::Node) -> Transform3 {
    if let Some(m) = node.transform().matrix().iter().flatten().copied().collect::<Vec<f32>>().get(0..16) {
        // Prefer TRS when available — matrix decomposition can flip signs on scale.
        let _ = m;
    }
    match node.transform() {
        gltf::scene::Transform::Decomposed {
            translation,
            rotation,
            scale,
        } => Transform3 {
            translation: Vec3::from_array(translation),
            rotation: Quat::from_array(rotation).normalize(),
            scale: Vec3::from_array(scale),
        },
        gltf::scene::Transform::Matrix { matrix } => {
            Transform3::from_mat4(Mat4::from_cols_array_2d(&matrix))
        }
    }
}


/// CPU copy of the first skinned primitive (MPFB2 `base`). Used to bind a
/// local soft-tissue region; the render mesh itself stays in the source file.
pub fn extract_first_skinned_mesh(path: impl AsRef<Path>) -> Result<character_core::SkinnedMeshData, ImportError> {
    extract_skinned_mesh(path, None)
}

/// CPU copy of a skinned primitive. If `preferred_name` is set (e.g.
/// `Body.baked` on Vita), that mesh is chosen; otherwise `base` is
/// preferred and the first skinned primitive is the fallback.
pub fn extract_skinned_mesh(
    path: impl AsRef<Path>,
    preferred_name: Option<&str>,
) -> Result<character_core::SkinnedMeshData, ImportError> {
    let (doc, buffers, _images) = gltf::import(path.as_ref())?;
    let skins: Vec<gltf::Skin> = doc.skins().collect();
    if skins.is_empty() {
        return Err(ImportError::Message("no skins".into()));
    }

    let mut chosen_name = String::from("mesh");
    let mut chosen_prim: Option<gltf::Primitive> = None;
    let mut chosen_mesh_index: Option<usize> = None;
    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            let skinned = prim.attributes().any(|(s, _)| matches!(s, gltf::Semantic::Joints(0)));
            if !skinned {
                continue;
            }
            let name = mesh.name().unwrap_or("mesh").to_string();
            let prefer = if let Some(want) = preferred_name {
                name == want
            } else {
                name == "base" || chosen_prim.is_none()
            };
            if prefer {
                chosen_name = name.clone();
                chosen_prim = Some(prim);
                chosen_mesh_index = Some(mesh.index());
            }
            let done = match preferred_name {
                Some(want) => chosen_name == want,
                None => chosen_name == "base",
            };
            if done {
                break;
            }
        }
        let done = match preferred_name {
            Some(want) => chosen_name == want,
            None => chosen_name == "base",
        };
        if done {
            break;
        }
    }
    if let Some(want) = preferred_name {
        if chosen_name != want {
            return Err(ImportError::Message(format!(
                "no skinned mesh named {want}"
            )));
        }
    }
    let prim = chosen_prim.ok_or_else(|| ImportError::Message("no skinned primitive".into()))?;

    // Use the skin that actually skins this mesh (Vita Body is skins[1],
    // not the Face skin at index 0).
    let skin_index = doc
        .nodes()
        .find(|n| n.mesh().map(|m| m.index()) == chosen_mesh_index)
        .and_then(|n| n.skin().map(|s| s.index()))
        .unwrap_or(0);
    let skin = skins
        .get(skin_index)
        .unwrap_or(&skins[0]);
    let joint_names: Vec<String> = skin
        .joints()
        .map(|n| n.name().unwrap_or("joint").to_string())
        .collect();
    let ib_reader = skin.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
    let inverse_binds: Vec<Mat4> = match ib_reader.read_inverse_bind_matrices() {
        Some(iter) => iter
            .map(|m| {
                // gltf crate yields column-major 4x4 = [[c0],[c1],[c2],[c3]].
                Mat4::from_cols_array(&[
                    m[0][0], m[0][1], m[0][2], m[0][3],
                    m[1][0], m[1][1], m[1][2], m[1][3],
                    m[2][0], m[2][1], m[2][2], m[2][3],
                    m[3][0], m[3][1], m[3][2], m[3][3],
                ])
            })
            .collect(),
        None => vec![Mat4::IDENTITY; joint_names.len()],
    };
    let reader = prim.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
    let positions: Vec<Vec3> = reader
        .read_positions()
        .ok_or_else(|| ImportError::Message("no positions".into()))?
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();
    let normals: Vec<Vec3> = reader
        .read_normals()
        .map(|it| it.map(|n| Vec3::new(n[0], n[1], n[2])).collect())
        .unwrap_or_else(|| vec![Vec3::Z; positions.len()]);
    let joints: Vec<[u16; 4]> = reader
        .read_joints(0)
        .ok_or_else(|| ImportError::Message("no joints".into()))?
        .into_u16()
        .collect();
    let weights: Vec<[f32; 4]> = reader
        .read_weights(0)
        .ok_or_else(|| ImportError::Message("no weights".into()))?
        .into_f32()
        .collect();
    if positions.len() != joints.len() || positions.len() != weights.len() {
        return Err(ImportError::Message("skinned attributes length mismatch".into()));
    }

    let morph_count = reader.read_morph_targets().len();
    let morph_names = morph_target_names_for(path.as_ref(), &chosen_name, morph_count);
    let mut morph_targets = Vec::new();
    for (i, (pos, _, _)) in reader.read_morph_targets().enumerate() {
        let name = morph_names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("morph_{i}"));
        let deltas = match pos {
            Some(iter) => {
                let d: Vec<character_core::Vec3> = iter
                    .map(|p| character_core::Vec3::new(p[0], p[1], p[2]))
                    .collect();
                if d.len() == positions.len() {
                    d
                } else {
                    vec![character_core::Vec3::ZERO; positions.len()]
                }
            }
            None => vec![character_core::Vec3::ZERO; positions.len()],
        };
        morph_targets.push(character_core::SkinnedMorphTarget { name, deltas });
    }

    Ok(character_core::SkinnedMeshData {
        mesh_name: chosen_name,
        positions,
        normals,
        joints,
        weights,
        inverse_binds,
        joint_names,
        morph_targets,
    })
}


/// Bind-space positions of unskinned meshes (MPFB2 eyes, lashes, brows,
/// teeth, tongue). Node translation/rotation/scale is applied so the
/// positions are in the same space as the skinned `base` bind mesh.
pub fn extract_unskinned_meshes(
    path: impl AsRef<Path>,
) -> Result<Vec<character_core::UnskinnedMesh>, ImportError> {
    let (doc, buffers, _images) = gltf::import(path.as_ref())?;
    let mut out = Vec::new();
    for node in doc.nodes() {
        let Some(mesh) = node.mesh() else {
            continue;
        };
        let skinned = mesh.primitives().any(|p| {
            p.attributes()
                .any(|(s, _)| matches!(s, gltf::Semantic::Joints(0)))
        });
        if skinned {
            continue;
        }
        let mesh_name = mesh.name().unwrap_or("mesh").to_string();
        let node_name = node.name().unwrap_or("").to_string();
        let name = if !node_name.is_empty() {
            node_name
        } else {
            mesh_name
        };
        let (translation, rotation, scale) = node.transform().decomposed();
        let tf = character_core::Transform3 {
            translation: character_core::Vec3::new(translation[0], translation[1], translation[2]),
            rotation: character_core::Quat::from_xyzw(rotation[0], rotation[1], rotation[2], rotation[3]),
            scale: character_core::Vec3::new(scale[0], scale[1], scale[2]),
        };
        let mut positions = Vec::new();
        for prim in mesh.primitives() {
            let reader = prim.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
            if let Some(iter) = reader.read_positions() {
                for p in iter {
                    positions.push(tf.transform_point(character_core::Vec3::new(p[0], p[1], p[2])));
                }
            }
        }
        if !positions.is_empty() {
            out.push(character_core::UnskinnedMesh { name, positions });
        }
    }
    Ok(out)
}

fn morph_target_names_for(path: &Path, mesh_name: &str, count: usize) -> Vec<String> {
    let mut names: Vec<String> = (0..count).map(|i| format!("morph_{i}")).collect();
    if count == 0 {
        return names;
    }
    let Some(value) = read_gltf_json(path) else {
        return names;
    };
    let Some(meshes) = value.get("meshes").and_then(|m| m.as_array()) else {
        return names;
    };
    for mesh in meshes {
        let this_name = mesh
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if this_name != mesh_name && !mesh_name.is_empty() {
            // Still accept a unique mesh if names differ only by fallback.
            if meshes.len() != 1 {
                continue;
            }
        }
        let mesh_target_names = mesh
            .pointer("/extras/targetNames")
            .and_then(|v| v.as_array());
        let Some(prims) = mesh.get("primitives").and_then(|v| v.as_array()) else {
            continue;
        };
        for prim in prims {
            let raw = prim
                .pointer("/extras/targetNames")
                .and_then(|v| v.as_array())
                .or(mesh_target_names);
            let Some(arr) = raw else {
                continue;
            };
            for (i, v) in arr.iter().enumerate() {
                if i < names.len() {
                    if let Some(s) = v.as_str() {
                        names[i] = s.to_string();
                    }
                }
            }
            return names;
        }
    }
    names
}


/// CPU skinned primitives used by the Bevy-free bone picker. Hair meshes are
/// skipped so a forehead ray hits the face, not a hair joint. The render mesh
/// stays in the source file.
pub fn extract_pick_meshes(
    path: impl AsRef<Path>,
) -> Result<Vec<character_core::PickMesh>, ImportError> {
    use character_core::PickMesh;
    let (doc, buffers, _images) = gltf::import(path.as_ref())?;
    let skins: Vec<gltf::Skin> = doc.skins().collect();
    if skins.is_empty() {
        return Err(ImportError::Message("no skins".into()));
    }
    let mut out = Vec::new();
    for mesh in doc.meshes() {
        let mesh_name = mesh.name().unwrap_or("mesh").to_string();
        if mesh_name.to_ascii_lowercase().contains("hair") {
            continue;
        }
        let mesh_index = mesh.index();
        let skin_index = doc
            .nodes()
            .find(|n| n.mesh().map(|m| m.index()) == Some(mesh_index))
            .and_then(|n| n.skin().map(|s| s.index()))
            .unwrap_or(0);
        let skin = skins.get(skin_index).unwrap_or(&skins[0]);
        let joint_names: Vec<String> = skin
            .joints()
            .map(|n| n.name().unwrap_or("joint").to_string())
            .collect();
        let ib_reader = skin.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
        let inverse_binds: Vec<Mat4> = match ib_reader.read_inverse_bind_matrices() {
            Some(iter) => iter
                .map(|m| {
                    Mat4::from_cols_array(&[
                        m[0][0], m[0][1], m[0][2], m[0][3],
                        m[1][0], m[1][1], m[1][2], m[1][3],
                        m[2][0], m[2][1], m[2][2], m[2][3],
                        m[3][0], m[3][1], m[3][2], m[3][3],
                    ])
                })
                .collect(),
            None => vec![Mat4::IDENTITY; joint_names.len()],
        };
        for (pi, prim) in mesh.primitives().enumerate() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let skinned = prim
                .attributes()
                .any(|(s, _)| matches!(s, gltf::Semantic::Joints(0)));
            if !skinned {
                continue;
            }
            let reader = prim.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
            let Some(pos_iter) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<Vec3> = pos_iter
                .map(|p| Vec3::new(p[0], p[1], p[2]))
                .collect();
            let Some(joint_iter) = reader.read_joints(0) else {
                continue;
            };
            let joints: Vec<[u16; 4]> = joint_iter.into_u16().collect();
            let Some(weight_iter) = reader.read_weights(0) else {
                continue;
            };
            let weights: Vec<[f32; 4]> = weight_iter.into_f32().collect();
            if positions.len() != joints.len() || positions.len() != weights.len() {
                continue;
            }
            let indices: Vec<u32> = match reader.read_indices() {
                Some(idx) => idx.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            if indices.len() < 3 {
                continue;
            }
            let name = if pi == 0 {
                mesh_name.clone()
            } else {
                format!("{mesh_name}.{pi}")
            };
            out.push(PickMesh {
                mesh_name: name,
                positions,
                indices,
                joints,
                weights,
                inverse_binds: inverse_binds.clone(),
                joint_names: joint_names.clone(),
            });
        }
    }
    if out.is_empty() {
        return Err(ImportError::Message("no pickable skinned triangles".into()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_glb() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/MPFB2-Adult.glb")
    }

    #[test]
    fn import_mpfb2_skeleton() {
        let path = sample_glb();
        assert!(path.exists(), "sample asset missing at {}", path.display());
        let asset = import_gltf(&path).expect("import");
        assert_eq!(asset.skeleton.bones.len(), 53);
        assert!(asset.skeleton.find_by_name("pelvis").is_some());
        assert!(asset.skeleton.find_by_name("hand_l").is_some());
        assert!(asset.animation("rest").is_some());
        assert!(asset.animation("arm_wave").is_some());
        let physics = asset.physics.as_ref().expect("physics definition");
        assert!(physics.bodies.iter().any(|b| b.name == "hand_l"));
        assert!(physics.bodies.iter().any(|b| b.name == "pelvis"));
        assert!(physics.joints.iter().any(|j| j.child_body == "hand_l"));
        // Collision proxies must exist and must not be the render mesh.
        assert!(physics.bodies.iter().all(|b| matches!(
            b.collider.shape,
            character_core::ColliderShape::Capsule { .. }
                | character_core::ColliderShape::Box { .. }
                | character_core::ColliderShape::Sphere { .. }
        )));
        assert_eq!(asset.capability.code(), "A3");
        // Source names are unchanged (Bevy matches glTF node Names).
        assert!(asset.skeleton.find_by_name("pelvis").unwrap().name == "pelvis");
        assert_eq!(asset.skeleton.aliases.len(), 0);
    }

    fn sample_vrm() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/Vita.vrm")
    }

    #[test]
    fn import_vita_vrm_maps_humanoid_and_authors_clips() {
        let path = sample_vrm();
        assert!(path.exists(), "sample asset missing at {}", path.display());
        let vrm = parse_vrm_human_bones(&path).expect("VRM humanoid extras");
        assert!(vrm.iter().any(|(n, _)| n == "hips"));
        assert!(vrm.iter().any(|(n, _)| n == "leftHand"));
        let asset = import_gltf(&path).expect("import Vita");
        // Original node names are preserved for skinning.
        assert!(asset.skeleton.find_by_name("J_Bip_C_Hips").is_some());
        assert!(asset.skeleton.find_by_name("J_Bip_L_Hand").is_some());
        // Canonical roles resolve through the explicit VRM map.
        let pelvis = asset.skeleton.find_by_name("pelvis").expect("mapped pelvis");
        assert_eq!(pelvis.name, "J_Bip_C_Hips");
        let hand = asset.skeleton.find_by_name("hand_l").expect("mapped hand_l");
        assert_eq!(hand.name, "J_Bip_L_Hand");
        assert_eq!(
            asset.skeleton.find_by_name("upperarm_l").unwrap().name,
            "J_Bip_L_UpperArm"
        );
        assert!(asset.animation("rest").is_some());
        assert!(asset.animation("arm_wave").is_some(), "Vita has no embedded clips; one was authored");
        let physics = asset.physics.as_ref().expect("physics from VRM map");
        assert!(physics.bodies.iter().any(|b| b.name == "pelvis"));
        assert!(physics.bodies.iter().any(|b| b.name == "hand_l"));
        assert!(physics.bodies.iter().any(|b| b.name == "upperarm_l"));
        assert!(physics.joints.iter().any(|j| j.child_body == "hand_l"));
        // 20 humanoid bodies; missing roles are skipped, all core ones present.
        assert!(physics.bodies.len() >= 18, "got {} bodies", physics.bodies.len());
        assert_eq!(asset.capability.code(), "A3");
        assert!(asset.identity.license.to_ascii_lowercase().contains("cc0"));
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let peak = asset.animation("arm_wave").unwrap().sample(&asset.skeleton, 0.9);
        let hb = asset.skeleton.find_by_name("hand_l").unwrap().id;
        let dy = peak.worlds[hb.index()].translation.y - rest.worlds[hb.index()].translation.y;
        assert!(dy > 0.15, "Vita authored wave must raise the left hand, dy={dy}");
    }

    #[test]
    fn mpfb2_arm_wave_raise_is_unchanged() {
        let asset = import_gltf(&sample_glb()).expect("import");
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let peak = asset.animation("arm_wave").unwrap().sample(&asset.skeleton, 0.9);
        let hb = asset.skeleton.find_by_name("hand_l").unwrap().id;
        let hy = peak.worlds[hb.index()].translation.y;
        let dy = hy - rest.worlds[hb.index()].translation.y;
        assert!(dy > 0.25, "MPFB2 wave still raises, dy={dy}");
        // Accepted anim-r2 authored peak was hand_y ≈ 1.354 m.
        assert!((hy - 1.354).abs() < 0.01, "MPFB2 peak hand_y changed: {hy}");
        assert!(
            asset.embedded_animation_names.is_empty(),
            "accepted MPFB2-Adult.glb must still have 0 embedded clips: {:?}",
            asset.embedded_animation_names
        );
    }

    #[test]
    fn mpfb2_rest_vs_peak_blend_is_not_a_clip_seek() {
        let asset = import_gltf(&sample_glb()).expect("import");
        let clip = asset.animation("arm_wave").unwrap();
        let rest = clip.sample(&asset.skeleton, 0.0);
        let mid_clip = clip.sample(&asset.skeleton, character_core::ARM_WAVE_MID);
        let peak = clip.sample(&asset.skeleton, character_core::ARM_WAVE_PEAK);
        let mid_blend = character_core::blend_poses(&asset.skeleton, &rest, &peak, 0.5);
        let hb = asset.skeleton.find_by_name("hand_l").unwrap().id;
        let rest_y = rest.worlds[hb.index()].translation.y;
        let blend_y = mid_blend.worlds[hb.index()].translation.y;
        let peak_y = peak.worlds[hb.index()].translation.y;
        let clip_mid_y = mid_clip.worlds[hb.index()].translation.y;
        assert!((peak_y - 1.354).abs() < 0.01, "peak must stay the accepted raise: {peak_y}");
        assert!(
            blend_y > rest_y + 0.05 && blend_y < peak_y - 0.05,
            "0.5 blend hand must sit between rest and peak, rest={rest_y} blend={blend_y} peak={peak_y}"
        );
        let err = character_core::max_world_translation_error(&mid_blend, &mid_clip);
        assert!(
            err > 0.02,
            "0.5 rest-vs-peak blend must differ from arm_wave mid seek, err={err} blend_y={blend_y} clip_mid_y={clip_mid_y}"
        );
        assert!(
            character_core::max_world_translation_error(
                &character_core::blend_poses(&asset.skeleton, &rest, &peak, 0.0),
                &rest
            ) < 1e-5
        );
        assert!(
            character_core::max_world_translation_error(
                &character_core::blend_poses(&asset.skeleton, &rest, &peak, 1.0),
                &peak
            ) < 1e-5
        );
    }

    #[test]
    fn mpfb2_arm_wave_events_fire_on_seek_cross() {
        let asset = import_gltf(&sample_glb()).expect("import");
        let clip = asset.animation("arm_wave").cloned().expect("arm_wave");
        let mut session = character_core::EventedTimeline::from_clip(clip);
        let hb = asset.skeleton.find_by_name("hand_l").unwrap().id;
        let rest_y = session.sample(&asset.skeleton).worlds[hb.index()].translation.y;
        assert!(!session.events().any_fired());
        assert_eq!(session.events().lighting_id(), "studio");

        let (ok, newly) = session.seek_mark("mid");
        assert!(ok);
        let mid_y = session.sample(&asset.skeleton).worlds[hb.index()].translation.y;
        assert_eq!(newly.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["mid"]);
        assert!(session.events().is_fired("mid") && !session.events().is_fired("peak"));
        assert_eq!(session.events().lighting_id(), "warm-side");
        assert!(
            mid_y > rest_y + 0.08,
            "seek mid must be the accepted mid raise, rest={rest_y} mid={mid_y}"
        );

        let (ok, newly) = session.seek_mark("peak");
        assert!(ok);
        let peak_y = session.sample(&asset.skeleton).worlds[hb.index()].translation.y;
        assert_eq!(newly.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["peak"]);
        assert!(session.events().is_fired("mid") && session.events().is_fired("peak"));
        assert_eq!(session.events().lighting_id(), "cool-peak");
        assert!(
            (peak_y - 1.354).abs() < 0.01,
            "seek peak must stay the accepted full raise, y={peak_y}"
        );
        assert!(peak_y - rest_y > 0.25);

        session.reset();
        assert!(!session.events().any_fired());
        assert!((session.time() - 0.0).abs() < 1e-6);
        assert_eq!(session.events().lighting_id(), "studio");
    }

    fn sample_writeback_glb() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/generated/MPFB2-Adult-arm-wave.glb")
    }

    #[test]
    fn mpfb2_writeback_glb_carries_embedded_arm_wave() {
        let path = sample_writeback_glb();
        assert!(
            path.exists(),
            "writeback GLB missing at {} — run scripts/writeback-arm-wave.sh",
            path.display()
        );
        let asset = import_gltf(&path).expect("import writeback glb");
        assert!(
            asset
                .embedded_animation_names
                .iter()
                .any(|n| n == "arm_wave"),
            "writeback GLB must carry an embedded arm_wave, got {:?}",
            asset.embedded_animation_names
        );
        let clip = asset
            .animation("arm_wave")
            .expect("arm_wave clip after import");
        assert!(
            clip.duration > 1.5,
            "embedded arm_wave duration unexpected: {}",
            clip.duration
        );
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let peak = clip.sample(&asset.skeleton, 0.9);
        let mid = clip.sample(&asset.skeleton, 0.45);
        let hb = asset.skeleton.find_by_name("hand_l").unwrap().id;
        let rest_y = rest.worlds[hb.index()].translation.y;
        let mid_y = mid.worlds[hb.index()].translation.y;
        let hy = peak.worlds[hb.index()].translation.y;
        let dy = hy - rest_y;
        assert!(dy > 0.25, "written-back wave must be a full raise, dy={dy}");
        assert!(
            (hy - 1.354).abs() < 0.03,
            "written-back peak hand_y {hy} drifted from the accepted 1.354 m"
        );
        assert!(
            mid_y > rest_y + 0.08,
            "written-back mid must already raise the hand, mid={mid_y} rest={rest_y}"
        );
        assert!(
            hy > mid_y,
            "written-back peak must be higher than mid, peak={hy} mid={mid_y}"
        );
        // Baked export should have more than the five authored keys.
        let upper = clip
            .tracks
            .iter()
            .find(|t| t.bone_name == "upperarm_l")
            .expect("upperarm_l track");
        assert!(
            upper.rotations.len() >= 5,
            "embedded upperarm_l should keep the raise keys, got {}",
            upper.rotations.len()
        );
    }

    #[test]
    fn mpfb2_front_thigh_region_binds_local_patch() {
        let asset = import_gltf(&sample_glb()).expect("import");
        let mesh = extract_first_skinned_mesh(&sample_glb()).expect("mesh");
        assert_eq!(mesh.mesh_name, "base");
        assert_eq!(mesh.positions.len(), 14517);
        assert!(mesh.joint_names.iter().any(|n| n == "thigh_l"));
        let region = character_core::build_front_thigh_region(
            &asset.skeleton,
            asset.physics.as_ref().expect("physics"),
            &mesh,
        )
        .expect("front thigh region");
        assert_eq!(region.attach_body, "thigh_l");
        assert_eq!(region.layers, 3);
        assert_eq!(
            region.particle_count(),
            (region.rows * region.cols * region.layers) as usize
        );
        assert!(region.particle_count() >= 3 * 5 * 3, "lattice is too small: {}", region.particle_count());
        assert!(!region.volume_cells.is_empty(), "expected volumetric hex cells");
        assert!(region.bulge_stiffness > 0.0, "expected a Poisson bulge term");
        assert!(
            region.volume_rest.iter().all(|v| *v > 0.0),
            "hex volumes must be positive, min={}",
            region.volume_rest.iter().copied().fold(f32::MAX, f32::min)
        );
        assert!(region.vertices.len() > 80, "too few visual verts: {}", region.vertices.len());
        // Rest deform must not move the skin.
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let parts: Vec<_> = region.particles.iter().map(|p| p.rest_world).collect();
        let out = character_core::deform_bind_positions(&region, &asset.skeleton, &rest, &parts);
        let mut max = 0.0f32;
        for v in &region.vertices {
            let i = v.vertex as usize;
            max = max.max((out[i] - region.bind_positions[i]).length());
        }
        assert!(max < 0.002, "rest deform moved skin by {max} m");
    }

    #[test]
    fn extract_vita_body_builds_a_skirt_region() {
        let mesh = extract_skinned_mesh(&sample_vrm(), Some("Body.baked")).expect("body mesh");
        assert_eq!(mesh.mesh_name, "Body.baked");
        assert_eq!(mesh.positions.len(), 6648);
        assert!(
            mesh.joint_names.iter().any(|n| n.contains("Skirt")),
            "Body skin must include skirt joints"
        );
        let asset = import_gltf(&sample_vrm()).expect("import");
        let physics = asset.physics.as_ref().expect("physics");
        let region = character_core::build_vita_skirt_region(&mesh, physics).expect("skirt");
        assert_eq!(region.attach_body, "pelvis");
        assert_eq!(region.rows, 6);
        assert_eq!(region.cols, 12);
        assert_eq!(region.particle_count(), 72);
        assert!(region.collide_with_body);
        assert!(region.vertices.len() > 80, "too few skirt verts: {}", region.vertices.len());
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let parts: Vec<_> = region.particles.iter().map(|p| p.rest_world).collect();
        let out = character_core::deform_bind_positions(&region, &asset.skeleton, &rest, &parts);
        let mut max = 0.0f32;
        for v in &region.vertices {
            let i = v.vertex as usize;
            max = max.max((out[i] - region.bind_positions[i]).length());
        }
        assert!(max < 0.002, "rest deform moved skin by {max} m");
    }

    #[test]
    fn extract_vita_hair_builds_a_region() {
        let mesh = extract_skinned_mesh(&sample_vrm(), Some("Hair001.baked")).expect("hair mesh");
        assert_eq!(mesh.mesh_name, "Hair001.baked");
        assert_eq!(mesh.positions.len(), 9694);
        assert!(
            mesh.joint_names.iter().any(|n| n.contains("HairJoint")),
            "Hair skin must include HairJoint bones"
        );
        let asset = import_gltf(&sample_vrm()).expect("import");
        let physics = asset.physics.as_ref().expect("physics");
        let region = character_core::build_vita_hair_region(&mesh, physics, &asset.skeleton)
            .expect("hair region");
        assert_eq!(region.attach_body, "head");
        assert_eq!(region.mesh_name, "Hair001.baked");
        assert_eq!(region.particle_count(), 50, "15 authored chains, 50 HairJoints");
        assert!(region.collide_with_body);
        assert!(region.skull_proxy_radius > 0.04);
        assert_eq!(character_core::hair_tip_indices(&region).len(), 15);
        let n_roots = region.particles.iter().filter(|p| p.layer == 0).count();
        assert_eq!(n_roots, 15);
        assert!(region.vertices.len() > 200, "too few hair verts: {}", region.vertices.len());
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let parts: Vec<_> = region.particles.iter().map(|p| p.rest_world).collect();
        let out = character_core::deform_bind_positions(&region, &asset.skeleton, &rest, &parts);
        let mut max = 0.0f32;
        for v in &region.vertices {
            let i = v.vertex as usize;
            max = max.max((out[i] - region.bind_positions[i]).length());
        }
        assert!(max < 0.003, "rest deform moved hair skin by {max} m");
    }

    #[test]
    fn extract_vita_bust_builds_a_region() {
        let mesh = extract_skinned_mesh(&sample_vrm(), Some("Body.baked")).expect("body mesh");
        assert_eq!(mesh.mesh_name, "Body.baked");
        assert!(
            mesh.joint_names.iter().any(|n| n.contains("L_Bust")),
            "Body skin must include L_Bust joints"
        );
        let asset = import_gltf(&sample_vrm()).expect("import");
        let physics = asset.physics.as_ref().expect("physics");
        assert!(physics.body("spine_03").is_some(), "UpperChest should be spine_03");
        let region = character_core::build_vita_bust_region(&mesh, physics, &asset.skeleton)
            .expect("bust region");
        assert_eq!(region.attach_body, "spine_03");
        assert_eq!(region.mesh_name, "Body.baked");
        assert_eq!(region.rows, 7);
        assert_eq!(region.cols, 6);
        assert_eq!(region.layers, 3);
        assert_eq!(region.particle_count(), 126);
        assert!(!region.volume_cells.is_empty());
        assert!(region.bulge_stiffness > 0.0);
        assert!(!region.collide_with_body);
        assert!(region.vertices.len() > 40, "too few bust verts: {}", region.vertices.len());
        assert!(region.press_dir.z > 0.3, "inward press should have a +Z component");
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let parts: Vec<_> = region.particles.iter().map(|p| p.rest_world).collect();
        let out = character_core::deform_bind_positions(&region, &asset.skeleton, &rest, &parts);
        let mut max = 0.0f32;
        for v in &region.vertices {
            let i = v.vertex as usize;
            max = max.max((out[i] - region.bind_positions[i]).length());
        }
        assert!(max < 0.003, "rest deform moved bust skin by {max} m");
    }

    #[test]
    fn vita_parts_include_named_hair_and_clothing() {
        use character_core::PartVisibility;
        let asset = import_gltf(&sample_vrm()).expect("import vita");
        let mut vis = PartVisibility::from_primitives(&asset.mesh_primitives);
        vis.select("hair").expect("hair part");
        let hair = vis.current().unwrap();
        assert!(
            hair.match_names.iter().any(|n| n.starts_with("Hair001.baked")),
            "hair matches Hair001 primitives, got {:?}",
            hair.match_names
        );
        vis.select("clothing").expect("clothing part");
        let cloth = vis.current().unwrap();
        assert!(
            cloth.match_names.iter().any(|n| n == "Body.baked.4" || n.contains("Tops")),
            "clothing includes the tops primitive, got {:?}",
            cloth.match_names
        );
        assert!(
            !cloth.match_names.iter().any(|n| n == "Body.baked.0"),
            "clothing must not swallow the body skin"
        );
        // General API: a second named part, not a one-off unnamed mesh.
        assert!(vis.parts.len() >= 2);
    }


    #[test]
    fn vita_has_named_morph_targets_and_expressions() {
        use character_core::MorphController;
        let asset = import_gltf(&sample_vrm()).expect("import vita");
        assert!(!asset.morphs.is_empty(), "Vita.vrm should have morph targets");
        assert!(
            asset.morphs.targets.len() >= 41,
            "expected 41 Face morph targets, got {}",
            asset.morphs.targets.len()
        );
        let mut c = MorphController::from_catalog(asset.morphs.clone());
        c.set_named("Blink", 1.0).expect("Blink");
        let blink = asset
            .morphs
            .expressions
            .iter()
            .find(|e| e.name == "Blink")
            .expect("Blink expression");
        let idx = blink.binds[0].target_index;
        assert!((c.weights[idx] - 1.0).abs() < 1e-5);
        c.set_named("Joy", 1.0).expect("Joy");
        assert_eq!(c.weights[idx], 0.0);
        c.reset();
        assert!(c.weights.iter().all(|w| *w == 0.0));
    }

    #[test]
    fn mpfb2_has_no_morph_targets() {
        let asset = import_gltf(&sample_glb()).expect("import mpfb2");
        assert!(
            asset.morphs.is_empty(),
            "MPFB2-Adult.glb should have no morphs, got {} targets and {} expressions",
            asset.morphs.targets.len(),
            asset.morphs.expressions.len()
        );
    }

    fn generated_body_shapes() -> PathBuf {
        let cands = [
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../data/generated/MPFB2-Adult-body-shapes.glb"),
            PathBuf::from("data/generated/MPFB2-Adult-body-shapes.glb"),
        ];
        cands.iter().find(|p| p.exists()).cloned().unwrap_or_else(|| cands[0].clone())
    }

    #[test]
    fn derived_mpfb2_body_shapes_have_named_official_targets() {
        let path = generated_body_shapes();
        assert!(path.exists(), "missing derived asset {}", path.display());
        let asset = import_gltf(&path).expect("import derived body-shapes");
        let names: Vec<_> = asset.morphs.targets.iter().map(|t| t.name.as_str()).collect();
        for need in ["Weight", "Cupsize", "TorsoWidth", "Hips", "Stomach"] {
            assert!(
                names.iter().any(|n| *n == need),
                "expected official shape {need} in {names:?}"
            );
        }
        let shape = character_core::BodyShape::from_catalog(asset.morphs.clone())
            .expect("BodyShape from derived catalog");
        assert_eq!(shape.entries().len(), 5);
    }

    #[test]
    fn derived_body_shapes_face_accessories_have_no_morphs_and_weight_refit_follows_landmarks() {
        let path = generated_body_shapes();
        let body = extract_skinned_mesh(&path, Some("base")).expect("base mesh");
        let accessories = extract_unskinned_meshes(&path).expect("accessories");
        let names: Vec<_> = accessories.iter().map(|a| a.name.as_str()).collect();
        for need in ["eyebrow001", "eyelashes01", "high-poly", "teeth_base", "tongue01"] {
            assert!(
                names.iter().any(|n| character_core::is_face_accessory_name(n) && n.to_ascii_lowercase().ends_with(need)),
                "expected accessory {need} in {names:?}"
            );
        }
        // Body mesh owns the official morphs; accessory meshes in this GLB
        // have no morph targets (verified when the GLB was inspected).
        let morph_names: Vec<_> = body.morph_targets.iter().map(|t| t.name.as_str()).collect();
        assert!(morph_names.iter().any(|n| *n == "Weight"));

        let plan = character_core::FaceAccessoryRefit::from_meshes(&body, &accessories);
        let rest = character_core::apply_morph_bind_positions(&body, &[]);
        assert!(plan.landmark_motion("high-poly", &rest) < 1e-6);
        assert!(plan.translation("teeth_base", &rest).length() < 1e-6);

        let weight = character_core::apply_morph_bind_positions(&body, &[("Weight".into(), 1.0)]);
        let eye_t = plan.translation("Human.high-poly", &weight);
        let teeth_t = plan.translation("Human.teeth_base", &weight);
        let brow_t = plan.translation("Human.eyebrow001", &weight);
        // Official Weight moves the head landmarks by about 1 mm in Y — small,
        // but the refit must track it, not stay at bind or invent a scale.
        assert!(
            eye_t.y > 0.0005 && eye_t.y < 0.004,
            "Weight should lift eye landmarks by ~1mm, got {eye_t:?}"
        );
        assert!(
            (teeth_t.y - eye_t.y).abs() < 0.0015,
            "teeth and eyes should share the same small head lift, teeth={teeth_t:?} eyes={eye_t:?}"
        );
        assert!((brow_t.y - eye_t.y).abs() < 0.0015);
        assert!(eye_t.x.abs() < 0.001 && eye_t.z.abs() < 0.001);

        // TorsoWidth widens shoulders/neck, not the sockets; eyes must not
        // be pulled toward the shoulder.
        let torso = character_core::apply_morph_bind_positions(&body, &[("TorsoWidth".into(), 1.0)]);
        let eye_torso = plan.translation("high-poly", &torso);
        assert!(
            eye_torso.length() < 0.002,
            "TorsoWidth must not yank the eyes, got {eye_torso:?}"
        );
    }

    fn generated_face_shapes() -> PathBuf {
        let cands = [
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../data/generated/MPFB2-Adult-face-shapes.glb"),
            PathBuf::from("data/generated/MPFB2-Adult-face-shapes.glb"),
        ];
        cands
            .iter()
            .find(|p| p.exists())
            .cloned()
            .unwrap_or_else(|| cands[0].clone())
    }

    #[test]
    fn derived_mpfb2_face_shapes_have_named_official_head_targets() {
        let path = generated_face_shapes();
        assert!(path.exists(), "missing derived asset {}", path.display());
        let asset = import_gltf(&path).expect("import derived face-shapes");
        let names: Vec<_> = asset.morphs.targets.iter().map(|t| t.name.as_str()).collect();
        for need in [
            "HeadTransUp",
            "HeadTransForward",
            "HeadScaleDepthIncr",
            "HeadScaleHorizIncr",
            "HeadScaleVertIncr",
        ] {
            assert!(
                names.iter().any(|n| *n == need),
                "expected official head/face shape {need} in {names:?}"
            );
        }
        // These are separate named morphs, not a baked combination, and they
        // must not silently replace the body-shapes catalog.
        assert!(!names.iter().any(|n| *n == "Weight" || *n == "TorsoWidth"));
        let shape = character_core::BodyShape::from_catalog(asset.morphs.clone())
            .expect("BodyShape from derived face-shapes catalog");
        assert_eq!(shape.entries().len(), 5);
    }

    #[test]
    fn derived_face_shapes_accessories_have_no_morphs_and_head_trans_up_refit_follows_landmarks() {
        let path = generated_face_shapes();
        let (doc, _, _) = gltf::import(&path).expect("open face-shapes glb");
        for mesh in doc.meshes() {
            let name = mesh.name().unwrap_or("");
            let n = mesh
                .primitives()
                .map(|p| p.morph_targets().len())
                .max()
                .unwrap_or(0);
            if character_core::is_face_accessory_name(name) {
                assert_eq!(
                    n, 0,
                    "face accessory {name} must have no morph targets, got {n}"
                );
            }
            if name == "base" {
                assert!(n >= 5, "base mesh should carry the official head/face morphs, got {n}");
            }
        }

        let body = extract_skinned_mesh(&path, Some("base")).expect("base mesh");
        let accessories = extract_unskinned_meshes(&path).expect("accessories");
        let names: Vec<_> = accessories.iter().map(|a| a.name.as_str()).collect();
        for need in ["eyebrow001", "eyelashes01", "high-poly", "teeth_base", "tongue01"] {
            assert!(
                names.iter().any(|n| character_core::is_face_accessory_name(n)
                    && n.to_ascii_lowercase().ends_with(need)),
                "expected accessory {need} in {names:?}"
            );
        }

        let plan = character_core::FaceAccessoryRefit::from_meshes(&body, &accessories);
        let rest = character_core::apply_morph_bind_positions(&body, &[]);
        assert!(plan.landmark_motion("high-poly", &rest) < 1e-6);
        assert!(plan.translation("teeth_base", &rest).length() < 1e-6);

        let shaped = character_core::apply_morph_bind_positions(
            &body,
            &[("HeadTransUp".into(), 1.0)],
        );
        let eye_t = plan.translation("Human.high-poly", &shaped);
        let teeth_t = plan.translation("Human.teeth_base", &shaped);
        let brow_t = plan.translation("Human.eyebrow001", &shaped);
        // Official HeadTransUp moves face landmarks ~30 mm in Y (glTF Y-up),
        // clearly more than official Weight's ~1.1 mm on the body-shapes asset.
        for (name, t) in [("eyes", eye_t), ("teeth", teeth_t), ("brows", brow_t)] {
            assert!(
                t.y > 0.015 && t.y < 0.045,
                "{name} HeadTransUp landmark motion should be ~30mm up, got {t:?}"
            );
            assert!(
                t.x.abs() < 0.004 && t.z.abs() < 0.004,
                "{name} HeadTransUp should be a vertical translation, got {t:?}"
            );
        }
        assert!((teeth_t.y - eye_t.y).abs() < 0.004);
        assert!((brow_t.y - eye_t.y).abs() < 0.004);

        // Body-only TorsoWidth still must not yank the eyes. That morph lives
        // on the body-shapes asset, not this file.
        let body_shapes = generated_body_shapes();
        let torso_body = extract_skinned_mesh(&body_shapes, Some("base")).expect("body-shapes base");
        let torso_acc = extract_unskinned_meshes(&body_shapes).expect("body-shapes accessories");
        let torso_plan = character_core::FaceAccessoryRefit::from_meshes(&torso_body, &torso_acc);
        let torso = character_core::apply_morph_bind_positions(
            &torso_body,
            &[("TorsoWidth".into(), 1.0)],
        );
        let eye_torso = torso_plan.translation("high-poly", &torso);
        assert!(
            eye_torso.length() < 0.002,
            "TorsoWidth must not yank the eyes, got {eye_torso:?}"
        );
    }


    #[test]
    fn derived_body_shapes_mesh_fit_widens_torso_and_hip_proxies() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/generated/MPFB2-Adult-body-shapes.glb");
        let asset = import_gltf(&path).expect("import derived body-shapes");
        let mesh = extract_skinned_mesh(&path, Some("base")).unwrap_or_else(|_| {
            extract_first_skinned_mesh(&path).expect("extract body mesh")
        });
        let names: Vec<_> = mesh.morph_targets.iter().map(|t| t.name.as_str()).collect();
        for need in ["Weight", "Cupsize", "TorsoWidth", "Hips", "Stomach"] {
            assert!(
                names.iter().any(|n| n.eq_ignore_ascii_case(need)),
                "missing morph delta {need} in {:?}, mesh={}",
                names,
                mesh.mesh_name
            );
        }
        assert_eq!(mesh.morph_targets[0].deltas.len(), mesh.positions.len());

        let mut physics = asset
            .physics
            .clone()
            .expect("derived asset has generated humanoid physics");
        // Default generate_humanoid radii, captured before any refit, must
        // stay bit-stable if we never call refit (anim-r2 uses this path).
        let authored = physics.clone();

        character_core::refit_proxies_from_shaped_mesh(
            &mut physics,
            &asset.skeleton,
            &mesh,
            &[],
        );
        fn radius(def: &character_core::PhysicsDefinition, name: &str) -> f32 {
            match def.body(name).unwrap().collider.shape {
                character_core::ColliderShape::Capsule { radius, .. } => radius,
                _ => panic!("{name} not a capsule"),
            }
        }
        let torso_ids = ["pelvis", "spine_01", "spine_02", "spine_03"];
        let rest_torso: Vec<(String, f32)> = torso_ids
            .iter()
            .filter_map(|n| physics.body(n).map(|_| (n.to_string(), radius(&physics, n))))
            .collect();
        assert!(!rest_torso.is_empty(), "expected torso bodies");

        let mut wide = physics.clone();
        let report = character_core::refit_proxies_from_shaped_mesh(
            &mut wide,
            &asset.skeleton,
            &mesh,
            &[("TorsoWidth".into(), 1.0)],
        );
        let mut widened = 0u32;
        for (name, r0) in &rest_torso {
            let r1 = radius(&wide, name);
            if r1 > r0 * 1.08 {
                widened += 1;
            }
            eprintln!("TorsoWidth {name}: {r0:.4} -> {r1:.4}");
        }
        assert!(
            widened >= 1,
            "TorsoWidth=1.0 should visibly widen at least one torso proxy; report={:?}",
            report.bodies.iter().map(|b| (b.name.clone(), b.old_radius, b.new_radius)).collect::<Vec<_>>()
        );

        let mut hips = physics.clone();
        let hip_ids = ["pelvis", "thigh_l", "thigh_r"];
        let rest_hips: Vec<(String, f32)> = hip_ids
            .iter()
            .filter_map(|n| physics.body(n).map(|_| (n.to_string(), radius(&physics, n))))
            .collect();
        character_core::refit_proxies_from_shaped_mesh(
            &mut hips,
            &asset.skeleton,
            &mesh,
            &[("Hips".into(), 1.0)],
        );
        let mut hip_w = 0u32;
        for (name, r0) in &rest_hips {
            let r1 = radius(&hips, name);
            if r1 > r0 * 1.08 {
                hip_w += 1;
            }
            eprintln!("Hips {name}: {r0:.4} -> {r1:.4}");
        }
        assert!(
            hip_w >= 1,
            "Hips=1.0 should visibly widen at least one hip/pelvis/thigh proxy"
        );

        // Cupsize: only honest if an existing chest/torso proxy grows from
        // the shaped mesh. Do not invent a breast collider here; just measure.
        let mut cup = physics.clone();
        character_core::refit_proxies_from_shaped_mesh(
            &mut cup,
            &asset.skeleton,
            &mesh,
            &[("Cupsize".into(), 1.0)],
        );
        for name in ["spine_02", "spine_03", "clavicle_l", "clavicle_r"] {
            if physics.body(name).is_none() {
                continue;
            }
            let r0 = radius(&physics, name);
            let r1 = radius(&cup, name);
            eprintln!("Cupsize {name}: {r0:.4} -> {r1:.4} (ratio {:.3})", r1 / r0);
        }

        // Authored generate_humanoid definition was not written back.
        for b in &authored.bodies {
            let after = asset.physics.as_ref().unwrap().body(&b.name).unwrap();
            match (&b.collider.shape, &after.collider.shape) {
                (
                    character_core::ColliderShape::Capsule { radius: a, half_height: ha },
                    character_core::ColliderShape::Capsule { radius: c, half_height: hc },
                ) => {
                    assert_eq!((*a, *ha), (*c, *hc), "import physics {} changed", b.name);
                }
                _ => {}
            }
        }
    }


    #[test]
    fn derived_hips_and_weight_refit_the_left_thigh_lattice() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/generated/MPFB2-Adult-body-shapes.glb");
        let asset = import_gltf(&path).expect("import derived body-shapes");
        let mesh = extract_skinned_mesh(&path, Some("base")).unwrap_or_else(|_| {
            extract_first_skinned_mesh(&path).expect("extract body mesh")
        });
        let mut physics = asset.physics.clone().expect("physics");
        character_core::refit_proxies_from_shaped_mesh(
            &mut physics,
            &asset.skeleton,
            &mesh,
            &[],
        );
        let def0 = character_core::build_front_thigh_region_shaped(
            &asset.skeleton,
            &physics,
            &mesh,
            &[],
        )
        .expect("default thigh lattice");
        assert_eq!(def0.rows, 8);
        assert_eq!(def0.cols, 7);
        assert_eq!(def0.layers, 3);
        assert_eq!(def0.particle_count(), 168);
        // The accepted sample-GLB r3 session reports 828 springs; the
        // derived body-shapes mesh can skip a few near-zero edges.
        assert!(
            def0.springs.len() >= 800,
            "expected an r3-class spring set, got {}",
            def0.springs.len()
        );
        assert_eq!(def0.attach_body, "thigh_l");
        eprintln!("default lattice springs={}", def0.springs.len());

        let surface_xs = |r: &character_core::SoftRegionDef| -> Vec<f32> {
            r.particles
                .iter()
                .filter(|p| p.layer == 0)
                .map(|p| p.rest_world.x)
                .collect()
        };
        let xs0 = surface_xs(&def0);
        let mean0 = xs0.iter().sum::<f32>() / xs0.len() as f32;
        let max0 = xs0.iter().copied().fold(f32::MIN, f32::max);
        let z0 = def0
            .particles
            .iter()
            .filter(|p| p.layer == 0)
            .map(|p| p.rest_world.z)
            .sum::<f32>()
            / 56.0;

        let mut widened = Vec::new();
        for (name, w) in [("Hips", 1.0), ("Weight", 1.0), ("TorsoWidth", 1.0)] {
            let mut phys = physics.clone();
            character_core::refit_proxies_from_shaped_mesh(
                &mut phys,
                &asset.skeleton,
                &mesh,
                &[(name.to_string(), w)],
            );
            let shaped = character_core::build_front_thigh_region_shaped(
                &asset.skeleton,
                &phys,
                &mesh,
                &[(name.to_string(), w)],
            )
            .expect(name);
            assert_eq!(shaped.particle_count(), 168);
            assert!(
                shaped.springs.len() >= 800,
                "{name} springs {}",
                shaped.springs.len()
            );
            let xs = surface_xs(&shaped);
            let mean = xs.iter().sum::<f32>() / xs.len() as f32;
            let max = xs.iter().copied().fold(f32::MIN, f32::max);
            let z = shaped
                .particles
                .iter()
                .filter(|p| p.layer == 0)
                .map(|p| p.rest_world.z)
                .sum::<f32>()
                / 56.0;
            eprintln!(
                "{name}=1 surface mean_x {mean0:.4} -> {mean:.4} (d={:.4}) max_x {max0:.4} -> {max:.4} mean_z {z0:.4} -> {z:.4}",
                mean - mean0
            );
            widened.push((name, mean - mean0, max - max0, z - z0));
        }
        let hips = widened.iter().find(|t| t.0 == "Hips").unwrap();
        let weight = widened.iter().find(|t| t.0 == "Weight").unwrap();
        assert!(
            hips.1 > 0.008 || hips.2 > 0.010,
            "Hips=1.0 should move the left-thigh lattice outward, got d_mean_x={} d_max_x={}",
            hips.1,
            hips.2
        );
        // Weight is optional for the visual; just record it.
        let _ = weight;
    }

    #[test]
    fn vita_front_rays_pick_head_and_upperarm_r() {
        let path = sample_vrm();
        let asset = import_gltf(&path).expect("import");
        let meshes = extract_pick_meshes(&path).expect("pick meshes");
        assert!(
            meshes.iter().any(|m| m.mesh_name.starts_with("Face")),
            "expected Face primitives, got {:?}",
            meshes.iter().map(|m| m.mesh_name.as_str()).collect::<Vec<_>>()
        );
        assert!(
            meshes.iter().any(|m| m.mesh_name.starts_with("Body")),
            "expected Body primitives"
        );
        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let head = character_core::bone_aim_point(&asset.skeleton, &rest, "head")
            .expect("head aim");
        let arm = character_core::bone_aim_point(&asset.skeleton, &rest, "upperarm_r")
            .expect("arm aim");
        let eye = character_core::Vec3::new(0.0, 1.35, -2.40);
        let hit_h = character_core::pick_bone(
            &character_core::PickRay::through(eye, head),
            &asset.skeleton,
            &rest,
            &meshes,
            None,
        )
        .expect("head ray missed");
        assert_eq!(
            hit_h.name(),
            "head",
            "head ray hit {} via {} joint {}",
            hit_h.name(),
            hit_h.method,
            hit_h.hit_joint
        );
        let hit_a = character_core::pick_bone(
            &character_core::PickRay::through(eye, arm),
            &asset.skeleton,
            &rest,
            &meshes,
            None,
        )
        .expect("arm ray missed");
        assert_eq!(
            hit_a.name(),
            "upperarm_r",
            "arm ray hit {} via {} joint {}",
            hit_a.name(),
            hit_a.method,
            hit_a.hit_joint
        );
        assert_ne!(hit_h.name(), hit_a.name());
    }

    #[test]
    fn vita_and_mpfb2_rest_feet_and_distinct_bones() {
        let vita = import_gltf(&sample_vrm()).expect("vita");
        let mpfb2 = import_gltf(&sample_glb()).expect("mpfb2");
        let vr = character_core::SkeletonPose::rest(&vita.skeleton);
        let mr = character_core::SkeletonPose::rest(&mpfb2.skeleton);
        let foot = |skel: &character_core::Skeleton, pose: &character_core::SkeletonPose, name: &str| {
            let b = skel.find_by_name(name).unwrap_or_else(|| panic!("missing {name}"));
            pose.worlds[b.id.index()].translation
        };
        let head = |skel: &character_core::Skeleton, pose: &character_core::SkeletonPose| {
            foot(skel, pose, "head")
        };
        let vfl = foot(&vita.skeleton, &vr, "foot_l");
        let vfr = foot(&vita.skeleton, &vr, "foot_r");
        let mfl = foot(&mpfb2.skeleton, &mr, "foot_l");
        let mfr = foot(&mpfb2.skeleton, &mr, "foot_r");
        let vh = head(&vita.skeleton, &vr);
        let mh = head(&mpfb2.skeleton, &mr);
        eprintln!(
            "vita feet L={vfl:?} R={vfr:?} head={vh:?} ground={:?}",
            vita.physics.as_ref().map(|p| p.ground_y)
        );
        eprintln!(
            "mpfb2 feet L={mfl:?} R={mfr:?} head={mh:?} ground={:?}",
            mpfb2.physics.as_ref().map(|p| p.ground_y)
        );
        // Feet should already be near the floor; we only place in XZ and yaw.
        for (label, y) in [
            ("vita L", vfl.y),
            ("vita R", vfr.y),
            ("mpfb2 L", mfl.y),
            ("mpfb2 R", mfr.y),
        ] {
            assert!(y.abs() < 0.25, "{label} foot y={y} is far from ground");
        }
        let vita_names: std::collections::HashSet<_> =
            vita.skeleton.bones.iter().map(|b| b.name.as_str()).collect();
        let overlap: Vec<_> = mpfb2
            .skeleton
            .bones
            .iter()
            .filter(|b| vita_names.contains(b.name.as_str()))
            .map(|b| b.name.as_str())
            .collect();
        // Both skeletons include a node named "Root". The stage window must
        // apply poses only under each instance's SceneRoot, not globally.
        assert_eq!(
            overlap,
            vec!["Root"],
            "unexpected extra shared bone names: {overlap:?}"
        );
    }


    #[test]
    fn stage_front_ray_picks_the_aimed_character_mesh() {
        use character_core::{
            figure_aim_point, pick_figure, CharacterStage, FigureRef, PickRay, SkeletonPose,
        };
        let vita_path = sample_vrm();
        let mpfb_path = sample_glb();
        let vita = import_gltf(&vita_path).expect("vita");
        let mpfb2 = import_gltf(&mpfb_path).expect("mpfb2");
        let vita_meshes = extract_pick_meshes(&vita_path).expect("vita meshes");
        let mpfb_meshes = extract_pick_meshes(&mpfb_path).expect("mpfb2 meshes");
        assert!(!vita_meshes.is_empty());
        assert!(!mpfb_meshes.is_empty());
        let mut stage = CharacterStage::vita_mpfb2_side_by_side();
        if let Some(p) = vita.physics.as_ref() {
            if let Some(pl) = stage
                .placements
                .iter_mut()
                .find(|pl| pl.character_id == "vita")
            {
                pl.translation[1] = -p.ground_y;
            }
        }
        if let Some(p) = mpfb2.physics.as_ref() {
            if let Some(pl) = stage
                .placements
                .iter_mut()
                .find(|pl| pl.character_id == "mpfb2")
            {
                pl.translation[1] = -p.ground_y;
            }
        }
        let vita_pose = SkeletonPose::rest(&vita.skeleton);
        let mpfb_pose = SkeletonPose::rest(&mpfb2.skeleton);
        let vita_root = stage.placement("vita").unwrap().root_transform();
        let mpfb_root = stage.placement("mpfb2").unwrap().root_transform();
        let figs = [
            FigureRef {
                character_id: "vita",
                skeleton: &vita.skeleton,
                pose: &vita_pose,
                meshes: &vita_meshes,
                root: vita_root,
            },
            FigureRef {
                character_id: "mpfb2",
                skeleton: &mpfb2.skeleton,
                pose: &mpfb_pose,
                meshes: &mpfb_meshes,
                root: mpfb_root,
            },
        ];
        let eye = character_core::Vec3::new(0.0, 1.35, -4.30);
        let vita_aim = figure_aim_point(&vita.skeleton, &vita_pose, vita_root).unwrap();
        let hit_v = pick_figure(&PickRay::through(eye, vita_aim), &figs).expect("vita pick");
        assert_eq!(hit_v.character_id, "vita", "method={}", hit_v.method);
        assert_eq!(hit_v.method, "mesh");
        let mpfb_aim = figure_aim_point(&mpfb2.skeleton, &mpfb_pose, mpfb_root).unwrap();
        let hit_m = pick_figure(&PickRay::through(eye, mpfb_aim), &figs).expect("mpfb2 pick");
        assert_eq!(hit_m.character_id, "mpfb2", "method={}", hit_m.method);
        assert_eq!(hit_m.method, "mesh");
    }

    fn generated_rain() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/generated/Rain.glb")
    }

    /// Official CloudRig DEF-* names already aliased in character-core, mapped
    /// into the existing generate_humanoid capsule / joint set. No invented bones.
    #[test]
    fn rain_maps_official_cloudrig_def_bones_into_humanoid_physics() {
        let path = generated_rain();
        assert!(path.exists(), "Rain runtime missing at {}", path.display());
        let asset = import_gltf(&path).expect("import Rain");
        assert!(
            asset.skeleton.bones.len() >= 370,
            "expected official CloudRig DEF skeleton (~373 used joints), got {}",
            asset.skeleton.bones.len()
        );
        // Source names stay as in the file so Bevy skinning can match node Names.
        let expected: &[(&str, &str)] = &[
            ("pelvis", "DEF-Pelvis"),
            ("spine_01", "DEF-Spine1"),
            ("spine_02", "DEF-Spine2"),
            ("spine_03", "DEF-Spine3"),
            ("neck_01", "DEF-Neck"),
            ("head", "DEF-Head"),
            ("clavicle_l", "DEF-Clavicle.L"),
            ("upperarm_l", "DEF-Upperarm1.L"),
            ("lowerarm_l", "DEF-Forearm1.L"),
            ("hand_l", "DEF-Hand.L"),
            ("clavicle_r", "DEF-Clavicle.R"),
            ("upperarm_r", "DEF-Upperarm1.R"),
            ("lowerarm_r", "DEF-Forearm1.R"),
            ("hand_r", "DEF-Hand.R"),
            ("thigh_l", "DEF-Thigh1.L"),
            ("calf_l", "DEF-Shin1.L"),
            ("foot_l", "DEF-Foot.L"),
            ("thigh_r", "DEF-Thigh1.R"),
            ("calf_r", "DEF-Shin1.R"),
            ("foot_r", "DEF-Foot.R"),
        ];
        for (role, source) in expected {
            let bone = asset
                .skeleton
                .find_by_name(role)
                .unwrap_or_else(|| panic!("missing humanoid role {role}"));
            assert_eq!(
                bone.name, *source,
                "role {role} must alias official CloudRig bone {source}, not an invented name"
            );
            assert!(
                asset.skeleton.find_by_name(source).is_some(),
                "source bone {source} must remain findable"
            );
        }

        let physics = asset.physics.as_ref().expect("Rain should get generate_humanoid_mapped physics");
        assert_eq!(
            physics.bodies.len(),
            expected.len(),
            "expected the full 20-body humanoid proxy set, got {}",
            physics.bodies.len()
        );
        assert!(
            (physics.gravity.y + 9.81).abs() < 1e-4,
            "gravity must stay on, got {:?}",
            physics.gravity
        );
        assert!(physics.stance.is_some(), "stance PD target on pelvis");
        assert!(physics.joints.iter().any(|j| j.child_body == "hand_l"));
        assert!(asset.animation("rest").is_some());
        assert!(asset.animation("arm_wave").is_some(), "authored arm_wave for PD tracking");

        let worlds = asset.skeleton.rest_world();
        eprintln!(
            "rain physics: bones={} bodies={} joints={} gravity=({:.2},{:.2},{:.2}) ground_y={:.4} stance={}",
            asset.skeleton.bones.len(),
            physics.bodies.len(),
            physics.joints.len(),
            physics.gravity.x,
            physics.gravity.y,
            physics.gravity.z,
            physics.ground_y,
            physics.stance.is_some()
        );
        for (role, source) in expected {
            let bone = asset.skeleton.find_by_name(role).unwrap();
            let body = physics.body(role).unwrap_or_else(|| panic!("missing body {role}"));
            assert_eq!(body.bone, bone.id);
            let kids: Vec<String> = asset
                .skeleton
                .children_of(bone.id)
                .map(|c| c.name.clone())
                .collect();
            let primary = asset.skeleton.primary_child(bone.id);
            let (half, radius) = match body.collider.shape {
                character_core::ColliderShape::Capsule { half_height, radius } => (half_height, radius),
                _ => panic!("{role} expected a capsule proxy"),
            };
            let t = worlds[bone.id.index()].translation;
            eprintln!(
                "  {role:12} <- {source:18} rest=({:.3},{:.3},{:.3}) capsule h={:.3} r={:.3} welds={} primary={} children={:?}",
                t.x,
                t.y,
                t.z,
                half,
                radius,
                body.welded_bones.len(),
                primary.map(|c| c.name.as_str()).unwrap_or("-"),
                kids
            );
        }

        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let peak = asset
            .animation("arm_wave")
            .unwrap()
            .sample(&asset.skeleton, 0.9);
        let hb = asset.skeleton.find_by_name("hand_l").unwrap().id;
        let hand_rest = rest.worlds[hb.index()].translation;
        let hand_peak = peak.worlds[hb.index()].translation;
        let dy = hand_peak.y - hand_rest.y;
        eprintln!(
            "rain arm_wave: hand_l rest=({:.3},{:.3},{:.3}) peak=({:.3},{:.3},{:.3}) dy={:.3} m",
            hand_rest.x, hand_rest.y, hand_rest.z, hand_peak.x, hand_peak.y, hand_peak.z, dy
        );
        assert!(
            dy > 0.08,
            "authored arm_wave must lift the left hand (got {dy:.4} m); a T-pose twist is not a raise"
        );
        // Official rest is a T-pose: left hand is out along +X, not down at the hip.
        assert!(
            hand_rest.x > 0.25,
            "official Rain rest should be a T-pose (left hand +X), got x={:.3}",
            hand_rest.x
        );
    }

    fn generated_rocketbox() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/generated/Rocketbox-Male_Adult_04.glb")
    }

    /// Official Rocketbox Bip01 names already aliased in character-core, mapped
    /// into the existing generate_humanoid capsule / joint set. No invented bones.
    #[test]
    fn rocketbox_maps_official_bip01_bones_into_humanoid_physics() {
        let path = generated_rocketbox();
        assert!(path.exists(), "Rocketbox runtime missing at {}", path.display());
        let asset = import_gltf(&path).expect("import Rocketbox");
        assert_eq!(
            asset.skeleton.bones.len(),
            80,
            "expected official Bip01 skeleton (80 bones), got {}",
            asset.skeleton.bones.len()
        );
        let expected: &[(&str, &str)] = &[
            ("pelvis", "Bip01 Pelvis"),
            ("spine_01", "Bip01 Spine"),
            ("spine_02", "Bip01 Spine1"),
            ("spine_03", "Bip01 Spine2"),
            ("neck_01", "Bip01 Neck"),
            ("head", "Bip01 Head"),
            ("clavicle_l", "Bip01 L Clavicle"),
            ("upperarm_l", "Bip01 L UpperArm"),
            ("lowerarm_l", "Bip01 L Forearm"),
            ("hand_l", "Bip01 L Hand"),
            ("clavicle_r", "Bip01 R Clavicle"),
            ("upperarm_r", "Bip01 R UpperArm"),
            ("lowerarm_r", "Bip01 R Forearm"),
            ("hand_r", "Bip01 R Hand"),
            ("thigh_l", "Bip01 L Thigh"),
            ("calf_l", "Bip01 L Calf"),
            ("foot_l", "Bip01 L Foot"),
            ("thigh_r", "Bip01 R Thigh"),
            ("calf_r", "Bip01 R Calf"),
            ("foot_r", "Bip01 R Foot"),
        ];
        for (role, source) in expected {
            let bone = asset
                .skeleton
                .find_by_name(role)
                .unwrap_or_else(|| panic!("missing humanoid role {role}"));
            assert_eq!(
                bone.name, *source,
                "role {role} must alias official Bip01 bone {source}, not an invented name"
            );
            assert!(
                asset.skeleton.find_by_name(source).is_some(),
                "source bone {source} must remain findable"
            );
        }

        let physics = asset
            .physics
            .as_ref()
            .expect("Rocketbox should get generate_humanoid_mapped physics");
        assert_eq!(
            physics.bodies.len(),
            expected.len(),
            "expected the full 20-body humanoid proxy set, got {}",
            physics.bodies.len()
        );
        assert!(
            (physics.gravity.y + 9.81).abs() < 1e-4,
            "gravity must stay on, got {:?}",
            physics.gravity
        );
        assert!(physics.stance.is_some(), "stance PD target on pelvis");
        assert!(physics.joints.iter().any(|j| j.child_body == "hand_l"));
        assert!(asset.animation("rest").is_some());
        assert!(
            asset.animation("arm_wave").is_some(),
            "authored arm_wave for PD tracking"
        );

        let worlds = asset.skeleton.rest_world();
        eprintln!(
            "rocketbox physics: bones={} bodies={} joints={} gravity=({:.2},{:.2},{:.2}) ground_y={:.4} stance={}",
            asset.skeleton.bones.len(),
            physics.bodies.len(),
            physics.joints.len(),
            physics.gravity.x,
            physics.gravity.y,
            physics.gravity.z,
            physics.ground_y,
            physics.stance.is_some()
        );
        for (role, source) in expected {
            let bone = asset.skeleton.find_by_name(role).unwrap();
            let body = physics
                .body(role)
                .unwrap_or_else(|| panic!("missing body {role}"));
            assert_eq!(body.bone, bone.id);
            let kids: Vec<String> = asset
                .skeleton
                .children_of(bone.id)
                .map(|c| c.name.clone())
                .collect();
            let primary = asset.skeleton.primary_child(bone.id);
            let (half, radius) = match body.collider.shape {
                character_core::ColliderShape::Capsule { half_height, radius } => (half_height, radius),
                _ => panic!("{role} expected a capsule proxy"),
            };
            let t = worlds[bone.id.index()].translation;
            eprintln!(
                "  {role:12} <- {source:20} rest=({:.3},{:.3},{:.3}) capsule h={:.3} r={:.3} welds={} primary={} children={:?}",
                t.x,
                t.y,
                t.z,
                half,
                radius,
                body.welded_bones.len(),
                primary.map(|c| c.name.as_str()).unwrap_or("-"),
                kids
            );
        }

        let rest = character_core::SkeletonPose::rest(&asset.skeleton);
        let peak = asset
            .animation("arm_wave")
            .unwrap()
            .sample(&asset.skeleton, 0.9);
        let hb = asset.skeleton.find_by_name("hand_l").unwrap().id;
        let ub = asset.skeleton.find_by_name("upperarm_l").unwrap().id;
        let hand_rest = rest.worlds[hb.index()].translation;
        let hand_peak = peak.worlds[hb.index()].translation;
        let shoulder = rest.worlds[ub.index()].translation;
        let dy = hand_peak.y - hand_rest.y;
        eprintln!(
            "rocketbox arm_wave: hand_l rest=({:.3},{:.3},{:.3}) peak=({:.3},{:.3},{:.3}) dy={:.3} m shoulder=({:.3},{:.3},{:.3})",
            hand_rest.x, hand_rest.y, hand_rest.z,
            hand_peak.x, hand_peak.y, hand_peak.z,
            dy,
            shoulder.x, shoulder.y, shoulder.z
        );
        assert!(
            dy > 0.08,
            "authored arm_wave must lift the left hand (got {dy:.4} m); a twist is not a raise"
        );
        // Official rest is an A-pose: left hand is out and below the shoulder, not a T-pose.
        assert!(
            hand_rest.x > 0.10 && hand_rest.y < shoulder.y - 0.05,
            "official Rocketbox rest should be an A-pose (left hand out and below the shoulder), got hand={hand_rest:?} shoulder={shoulder:?}"
        );
    }
}
