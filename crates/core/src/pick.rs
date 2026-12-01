//! Pointer-ray bone and figure picking. Bevy-free.
//!
//! A world-space ray is tested against skinned-mesh triangles when mesh data
//! is provided, otherwise against bone capsules derived from the posed
//! skeleton. `pick_bone` maps a hit to an adjustable humanoid bone.
//! `pick_figure` chooses the nearest character instance on a stage (mesh
//! first, then a bone/placement volume), given each figure's root placement.

use crate::humanoid::{adjustable_bones, AdjustableBone, HUMANOID_CHAIN};
use crate::math::{Mat4, Vec3};
use crate::pose::SkeletonPose;
use crate::skeleton::Skeleton;

/// World-space ray (direction should be normalized).
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    pub fn new(origin: Vec3, direction: Vec3) -> Self {
        Self {
            origin,
            direction: direction.normalize_or(Vec3::NEG_Z),
        }
    }

    pub fn point_at(self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }

    /// Ray from `origin` through `through`.
    pub fn through(origin: Vec3, through: Vec3) -> Self {
        Self::new(origin, through - origin)
    }
}

/// CPU skinned mesh used only for picking (render mesh stays in the glTF).
#[derive(Clone, Debug, Default)]
pub struct PickMesh {
    pub mesh_name: String,
    pub positions: Vec<Vec3>,
    pub indices: Vec<u32>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub inverse_binds: Vec<Mat4>,
    pub joint_names: Vec<String>,
}

/// Result of a ray pick against the character.
#[derive(Clone, Debug)]
pub struct BoneHit {
    pub bone: AdjustableBone,
    pub t: f32,
    pub point: Vec3,
    /// `"mesh"` or `"volume"`.
    pub method: &'static str,
    /// Source joint or volume bone that was actually hit, before walking up
    /// to an adjustable humanoid role.
    pub hit_joint: String,
}

impl BoneHit {
    pub fn name(&self) -> &str {
        &self.bone.name
    }
}

/// Midpoint of a humanoid bone (or a point on the head), used to aim a
/// pick ray or place a selection cue.
pub fn bone_aim_point(skeleton: &Skeleton, pose: &SkeletonPose, name: &str) -> Option<Vec3> {
    let (a, b) = bone_segment(skeleton, pose, name)?;
    Some((a + b) * 0.5)
}

/// Segment used for a bone volume: joint to humanoid child (or a short
/// upward stub for the head).
pub fn bone_segment(skeleton: &Skeleton, pose: &SkeletonPose, name: &str) -> Option<(Vec3, Vec3)> {
    let bone = skeleton.find_by_name(name)?;
    let start = pose.worlds.get(bone.id.index())?.translation;
    if let Some((_, child_role)) = HUMANOID_CHAIN.iter().copied().find(|(p, _)| {
        skeleton
            .find_by_name(p)
            .map(|b| b.id == bone.id)
            .unwrap_or(false)
            || *p == name
    }) {
        if let Some(child) = skeleton.find_by_name(child_role) {
            if let Some(end) = pose.worlds.get(child.id.index()) {
                return Some((start, end.translation));
            }
        }
    }
    // Head and other terminals: a short stub so there is still a volume.
    let up = Vec3::Y * if name == "head" || bone.name.contains("Head") {
        0.14
    } else {
        0.08
    };
    Some((start, start + up))
}

/// One character instance to test with [`pick_figure`].
#[derive(Clone, Copy, Debug)]
pub struct FigureRef<'a> {
    pub character_id: &'a str,
    pub skeleton: &'a Skeleton,
    pub pose: &'a SkeletonPose,
    pub meshes: &'a [PickMesh],
    /// World placement of the instance root (translation + yaw).
    pub root: crate::math::Transform3,
}

/// Result of a ray pick against a staged character (which figure, not which bone).
#[derive(Clone, Debug)]
pub struct FigureHit {
    pub character_id: String,
    pub t: f32,
    pub point: Vec3,
    /// `"mesh"` or `"volume"`.
    pub method: &'static str,
}

/// World-space aim point on a figure (chest/spine, then head) after placement.
pub fn figure_aim_point(
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    root: crate::math::Transform3,
) -> Option<Vec3> {
    for name in [
        "spine_01",
        "spine_02",
        "spine_03",
        "spine",
        "hips",
        "hip",
        "head",
    ] {
        if let Some(p) = bone_aim_point(skeleton, pose, name) {
            return Some(root.transform_point(p));
        }
    }
    Some(root.transform_point(Vec3::new(0.0, 1.0, 0.0)))
}

/// Nearest figure along `ray`. Each figure is tested in its own root space:
/// skinned-mesh triangles first, then bone capsules, then a standing
/// placement capsule. The closest hit wins. Nothing is despawned.
pub fn pick_figure(ray: &Ray, figures: &[FigureRef<'_>]) -> Option<FigureHit> {
    let mut best: Option<FigureHit> = None;
    for fig in figures {
        if let Some(hit) = pick_one_figure(ray, fig) {
            if best.as_ref().map(|b| hit.t < b.t).unwrap_or(true) {
                best = Some(hit);
            }
        }
    }
    best
}

fn ray_in_root(ray: &Ray, root: crate::math::Transform3) -> Ray {
    let inv = root.inverse();
    Ray::new(
        inv.transform_point(ray.origin),
        inv.transform_vector(ray.direction),
    )
}

fn pick_one_figure(world_ray: &Ray, fig: &FigureRef<'_>) -> Option<FigureHit> {
    let local = ray_in_root(world_ray, fig.root);
    if let Some((t, _)) = nearest_mesh_t(&local, fig.skeleton, fig.pose, fig.meshes) {
        return Some(FigureHit {
            character_id: fig.character_id.to_string(),
            t,
            point: world_ray.point_at(t),
            method: "mesh",
        });
    }
    if let Some(t) = nearest_bone_volume_t(&local, fig.skeleton, fig.pose) {
        return Some(FigureHit {
            character_id: fig.character_id.to_string(),
            t,
            point: world_ray.point_at(t),
            method: "volume",
        });
    }
    if let Some(t) = placement_volume_t(&local, fig.skeleton, fig.pose) {
        return Some(FigureHit {
            character_id: fig.character_id.to_string(),
            t,
            point: world_ray.point_at(t),
            method: "volume",
        });
    }
    None
}

pub fn pick_bone(
    ray: &Ray,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    meshes: &[PickMesh],
    adjustable: Option<&[AdjustableBone]>,
) -> Option<BoneHit> {
    let owned;
    let bones: &[AdjustableBone] = if let Some(a) = adjustable {
        a
    } else {
        owned = adjustable_bones(skeleton);
        &owned
    };
    if bones.is_empty() {
        return None;
    }
    if let Some(hit) = pick_mesh(ray, skeleton, pose, meshes, bones) {
        return Some(hit);
    }
    pick_volume(ray, skeleton, pose, bones)
}

fn pick_mesh(
    ray: &Ray,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    meshes: &[PickMesh],
    bones: &[AdjustableBone],
) -> Option<BoneHit> {
    let mut best: Option<(f32, Vec3, usize, usize)> = None; // t, point, mesh, tri
    for (mi, mesh) in meshes.iter().enumerate() {
        if mesh.indices.len() < 3 || mesh.positions.is_empty() {
            continue;
        }
        let skinned = skin_positions(mesh, skeleton, pose);
        let tris = mesh.indices.len() / 3;
        for ti in 0..tris {
            let i0 = mesh.indices[ti * 3] as usize;
            let i1 = mesh.indices[ti * 3 + 1] as usize;
            let i2 = mesh.indices[ti * 3 + 2] as usize;
            if i0 >= skinned.len() || i1 >= skinned.len() || i2 >= skinned.len() {
                continue;
            }
            if let Some(t) = ray_triangle(ray, skinned[i0], skinned[i1], skinned[i2]) {
                if t > 1e-4 && best.map(|(bt, _, _, _)| t < bt).unwrap_or(true) {
                    let point = ray.point_at(t);
                    best = Some((t, point, mi, ti));
                }
            }
        }
    }
    let (t, point, mi, ti) = best?;
    let mesh = &meshes[mi];
    let i0 = mesh.indices[ti * 3] as usize;
    let i1 = mesh.indices[ti * 3 + 1] as usize;
    let i2 = mesh.indices[ti * 3 + 2] as usize;
    // Dominant skin joint among the three vertices (sum of weights).
    let mut acc: Vec<(String, f32)> = Vec::new();
    for &vi in &[i0, i1, i2] {
        if vi >= mesh.joints.len() || vi >= mesh.weights.len() {
            continue;
        }
        for k in 0..4 {
            let w = mesh.weights[vi][k];
            if w <= 0.0 {
                continue;
            }
            let j = mesh.joints[vi][k] as usize;
            let Some(name) = mesh.joint_names.get(j) else {
                continue;
            };
            if let Some(e) = acc.iter_mut().find(|(n, _)| n == name) {
                e.1 += w;
            } else {
                acc.push((name.clone(), w));
            }
        }
    }
    acc.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let hit_joint = acc.first()?.0.clone();
    let bone = map_to_adjustable(skeleton, &hit_joint, bones)?;
    Some(BoneHit {
        bone: bone.clone(),
        t,
        point,
        method: "mesh",
        hit_joint,
    })
}

fn pick_volume(
    ray: &Ray,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    bones: &[AdjustableBone],
) -> Option<BoneHit> {
    let mut best: Option<BoneHit> = None;
    for b in bones {
        let Some((a, c)) = bone_segment(skeleton, pose, &b.name) else {
            continue;
        };
        let len = (c - a).length();
        let radius = if b.name == "head" {
            0.11
        } else {
            (len * 0.35).clamp(0.045, 0.09)
        };
        if let Some(t) = ray_capsule(ray, a, c, radius) {
            if t > 1e-4 && best.as_ref().map(|h| t < h.t).unwrap_or(true) {
                best = Some(BoneHit {
                    bone: b.clone(),
                    t,
                    point: ray.point_at(t),
                    method: "volume",
                    hit_joint: b.source_name.clone(),
                });
            }
        }
    }
    best
}


fn nearest_mesh_t(
    ray: &Ray,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    meshes: &[PickMesh],
) -> Option<(f32, Vec3)> {
    let mut best: Option<(f32, Vec3)> = None;
    for mesh in meshes {
        if mesh.indices.len() < 3 || mesh.positions.is_empty() {
            continue;
        }
        let skinned = skin_positions(mesh, skeleton, pose);
        let tris = mesh.indices.len() / 3;
        for ti in 0..tris {
            let i0 = mesh.indices[ti * 3] as usize;
            let i1 = mesh.indices[ti * 3 + 1] as usize;
            let i2 = mesh.indices[ti * 3 + 2] as usize;
            if i0 >= skinned.len() || i1 >= skinned.len() || i2 >= skinned.len() {
                continue;
            }
            if let Some(t) = ray_triangle(ray, skinned[i0], skinned[i1], skinned[i2]) {
                if t > 1e-4 && best.map(|(bt, _)| t < bt).unwrap_or(true) {
                    best = Some((t, ray.point_at(t)));
                }
            }
        }
    }
    best
}

fn nearest_bone_volume_t(ray: &Ray, skeleton: &Skeleton, pose: &SkeletonPose) -> Option<f32> {
    let mut best: Option<f32> = None;
    for bone in &skeleton.bones {
        let Some((a, c)) = bone_segment(skeleton, pose, &bone.name) else {
            continue;
        };
        let len = (c - a).length();
        let radius = if bone.name == "head" || bone.name.contains("Head") {
            0.11
        } else {
            (len * 0.35).clamp(0.045, 0.09)
        };
        if let Some(t) = ray_capsule(ray, a, c, radius) {
            if t > 1e-4 && best.map(|bt| t < bt).unwrap_or(true) {
                best = Some(t);
            }
        }
    }
    best
}

fn placement_volume_t(ray: &Ray, skeleton: &Skeleton, pose: &SkeletonPose) -> Option<f32> {
    let mut min_y = 0.0;
    let mut max_y = 1.65;
    if let Some((_, foot)) = bone_segment(skeleton, pose, "foot_l")
        .or_else(|| bone_segment(skeleton, pose, "foot_r"))
    {
        min_y = foot.y.min(0.0) - 0.02;
    }
    if let Some(h) = bone_aim_point(skeleton, pose, "head") {
        max_y = h.y + 0.14;
    }
    // A standing capsule around the instance origin, used only if mesh and
    // bone volumes miss.
    ray_capsule(
        ray,
        Vec3::new(0.0, min_y, 0.0),
        Vec3::new(0.0, max_y, 0.0),
        0.28,
    )
    .filter(|t| *t > 1e-4)
}

fn map_to_adjustable(
    skeleton: &Skeleton,
    joint_name: &str,
    bones: &[AdjustableBone],
) -> Option<AdjustableBone> {
    let mut current = skeleton.find_by_name(joint_name)?;
    for _ in 0..skeleton.bones.len() {
        if let Some(a) = bones.iter().find(|a| {
            a.id == current.id || a.source_name == current.name || a.name == current.name
        }) {
            return Some(a.clone());
        }
        let parent = current.parent?;
        current = skeleton.bone(parent)?;
    }
    None
}

fn skin_positions(mesh: &PickMesh, skeleton: &Skeleton, pose: &SkeletonPose) -> Vec<Vec3> {
    let mut joint_mats = vec![Mat4::IDENTITY; mesh.joint_names.len()];
    for (j, name) in mesh.joint_names.iter().enumerate() {
        let world = skeleton
            .find_by_name(name)
            .and_then(|b| pose.worlds.get(b.id.index()))
            .map(|t| t.to_mat4())
            .unwrap_or(Mat4::IDENTITY);
        let ibm = mesh
            .inverse_binds
            .get(j)
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        joint_mats[j] = world * ibm;
    }
    let n = mesh.positions.len();
    let mut out = vec![Vec3::ZERO; n];
    for i in 0..n {
        let p = mesh.positions[i];
        let mut acc = Vec3::ZERO;
        let mut wsum = 0.0;
        if i < mesh.joints.len() && i < mesh.weights.len() {
            for k in 0..4 {
                let w = mesh.weights[i][k];
                if w == 0.0 {
                    continue;
                }
                let j = mesh.joints[i][k] as usize;
                if j >= joint_mats.len() {
                    continue;
                }
                acc += w * joint_mats[j].transform_point3(p);
                wsum += w;
            }
        }
        out[i] = if wsum > 1e-5 { acc } else { p };
    }
    out
}

/// Two-sided Möller–Trumbore. Returns ray `t` if the triangle is hit.
fn ray_triangle(ray: &Ray, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<f32> {
    const EPS: f32 = 1e-7;
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let p = ray.direction.cross(e2);
    let det = e1.dot(p);
    if det.abs() < EPS {
        return None;
    }
    let inv = 1.0 / det;
    let tvec = ray.origin - v0;
    let u = tvec.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = tvec.cross(e1);
    let v = ray.direction.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t > EPS {
        Some(t)
    } else {
        None
    }
}

fn ray_sphere(ray: &Ray, center: Vec3, radius: f32) -> Option<f32> {
    let oc = ray.origin - center;
    let a = ray.direction.dot(ray.direction);
    let b = 2.0 * oc.dot(ray.direction);
    let c = oc.dot(oc) - radius * radius;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 || a.abs() < 1e-12 {
        return None;
    }
    let s = disc.sqrt();
    let t0 = (-b - s) / (2.0 * a);
    let t1 = (-b + s) / (2.0 * a);
    if t0 > 1e-4 {
        Some(t0)
    } else if t1 > 1e-4 {
        Some(t1)
    } else {
        None
    }
}

fn ray_capsule(ray: &Ray, a: Vec3, b: Vec3, radius: f32) -> Option<f32> {
    let mut best = ray_sphere(ray, a, radius);
    if let Some(t) = ray_sphere(ray, b, radius) {
        if best.map(|bt| t < bt).unwrap_or(true) {
            best = Some(t);
        }
    }
    let axis = b - a;
    let len_sq = axis.length_squared();
    if len_sq > 1e-8 {
        let dir = axis / len_sq.sqrt();
        // Closest approach of ray to the infinite line, then clamp to segment.
        let w0 = ray.origin - a;
        let d = ray.direction;
        let ad = d.dot(dir);
        let den = 1.0 - ad * ad;
        if den.abs() > 1e-6 {
            let t_ray = (ad * w0.dot(dir) - w0.dot(d)) / den;
            if t_ray > 1e-4 {
                let p = ray.point_at(t_ray);
                let u = ((p - a).dot(axis) / len_sq).clamp(0.0, 1.0);
                let q = a + axis * u;
                if (p - q).length() <= radius {
                    // Refine with a sphere at the clamp point if needed; t_ray is a good estimate.
                    if best.map(|bt| t_ray < bt).unwrap_or(true) {
                        best = Some(t_ray);
                    }
                }
            }
        }
        // Also sample a mid sphere so short capsules don't get missed.
        if let Some(t) = ray_sphere(ray, (a + b) * 0.5, radius) {
            if best.map(|bt| t < bt).unwrap_or(true) {
                best = Some(t);
            }
        }
    }
    best
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Transform3;
    use crate::skeleton::{Bone, BoneId};

    fn chain_skel() -> (Skeleton, SkeletonPose) {
        let mut skel = Skeleton::default();
        skel.bones = vec![
            Bone {
                id: BoneId(0),
                name: "spine_03".into(),
                parent: None,
                rest_local: Transform3::from_translation(Vec3::new(0.0, 1.2, 0.0)),
            },
            Bone {
                id: BoneId(1),
                name: "neck_01".into(),
                parent: Some(BoneId(0)),
                rest_local: Transform3::from_translation(Vec3::new(0.0, 0.12, 0.0)),
            },
            Bone {
                id: BoneId(2),
                name: "head".into(),
                parent: Some(BoneId(1)),
                rest_local: Transform3::from_translation(Vec3::new(0.0, 0.10, 0.0)),
            },
            Bone {
                id: BoneId(3),
                name: "upperarm_r".into(),
                parent: Some(BoneId(0)),
                rest_local: Transform3::from_translation(Vec3::new(-0.20, 0.05, 0.0)),
            },
            Bone {
                id: BoneId(4),
                name: "lowerarm_r".into(),
                parent: Some(BoneId(3)),
                rest_local: Transform3::from_translation(Vec3::new(-0.25, 0.0, 0.0)),
            },
        ];
        for (role, i) in [
            ("spine_03", 0),
            ("neck_01", 1),
            ("head", 2),
            ("upperarm_r", 3),
            ("lowerarm_r", 4),
        ] {
            skel.aliases.insert(role.into(), BoneId(i));
        }
        let pose = SkeletonPose::rest(&skel);
        (skel, pose)
    }

    #[test]
    fn volume_pick_hits_head_and_arm_from_different_rays() {
        let (skel, pose) = chain_skel();
        let head = bone_aim_point(&skel, &pose, "head").unwrap();
        let arm = bone_aim_point(&skel, &pose, "upperarm_r").unwrap();
        let eye = Vec3::new(0.0, 1.4, -2.0);
        let hit_h = pick_bone(&Ray::through(eye, head), &skel, &pose, &[], None).unwrap();
        assert_eq!(hit_h.name(), "head", "got {}", hit_h.name());
        assert_eq!(hit_h.method, "volume");
        let hit_a = pick_bone(&Ray::through(eye, arm), &skel, &pose, &[], None).unwrap();
        assert_eq!(hit_a.name(), "upperarm_r", "got {}", hit_a.name());
        assert_ne!(hit_h.name(), hit_a.name());
    }

    #[test]
    fn mesh_pick_uses_triangle_and_skin_weights() {
        let (skel, pose) = chain_skel();
        let head = bone_aim_point(&skel, &pose, "head").unwrap();
        // Positions are bind/model (same as rest). Inverse binds are inverse
        // rest worlds so rest skinning leaves them in place.
        let ibm: Vec<Mat4> = pose
            .worlds
            .iter()
            .map(|w| w.to_mat4().inverse())
            .collect();
        let mesh = PickMesh {
            mesh_name: "face".into(),
            positions: vec![
                head + Vec3::new(-0.05, -0.05, 0.0),
                head + Vec3::new(0.05, -0.05, 0.0),
                head + Vec3::new(0.0, 0.05, 0.0),
            ],
            indices: vec![0, 1, 2],
            joints: vec![[2, 0, 0, 0]; 3],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            inverse_binds: ibm,
            joint_names: vec![
                "spine_03".into(),
                "neck_01".into(),
                "head".into(),
                "upperarm_r".into(),
                "lowerarm_r".into(),
            ],
        };
        let eye = Vec3::new(0.0, head.y, -2.0);
        let hit = pick_bone(&Ray::through(eye, head), &skel, &pose, &[mesh], None).unwrap();
        assert_eq!(hit.name(), "head");
        assert_eq!(hit.method, "mesh");
        assert_eq!(hit.hit_joint, "head");
    }


    #[test]
    fn pick_figure_selects_the_aimed_instance_mesh_then_volume() {
        let (skel, pose) = chain_skel();
        let head = bone_aim_point(&skel, &pose, "head").unwrap();
        let ibm: Vec<Mat4> = pose
            .worlds
            .iter()
            .map(|w| w.to_mat4().inverse())
            .collect();
        let mesh = PickMesh {
            mesh_name: "face".into(),
            positions: vec![
                head + Vec3::new(-0.05, -0.05, 0.0),
                head + Vec3::new(0.05, -0.05, 0.0),
                head + Vec3::new(0.0, 0.05, 0.0),
            ],
            indices: vec![0, 1, 2],
            joints: vec![[2, 0, 0, 0]; 3],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            inverse_binds: ibm,
            joint_names: vec![
                "spine_03".into(),
                "neck_01".into(),
                "head".into(),
                "upperarm_r".into(),
                "lowerarm_r".into(),
            ],
        };
        let left = crate::math::Transform3::from_translation(Vec3::new(1.05, 0.0, 0.0));
        let right = crate::math::Transform3::from_translation_rotation(
            Vec3::new(-1.05, 0.0, 0.0),
            crate::math::Quat::from_rotation_y(std::f32::consts::PI),
        );
        let figs = [
            FigureRef {
                character_id: "vita",
                skeleton: &skel,
                pose: &pose,
                meshes: std::slice::from_ref(&mesh),
                root: left,
            },
            FigureRef {
                character_id: "mpfb2",
                skeleton: &skel,
                pose: &pose,
                meshes: std::slice::from_ref(&mesh),
                root: right,
            },
        ];
        let eye = Vec3::new(0.0, 1.4, -3.0);
        // Aim through the tiny face triangle (figure_aim_point prefers spine,
        // which this mesh does not cover).
        let vita_aim = left.transform_point(head);
        let hit_v = pick_figure(&Ray::through(eye, vita_aim), &figs).unwrap();
        assert_eq!(hit_v.character_id, "vita");
        assert_eq!(hit_v.method, "mesh");
        let mpfb_aim = right.transform_point(head);
        let hit_m = pick_figure(&Ray::through(eye, mpfb_aim), &figs).unwrap();
        assert_eq!(hit_m.character_id, "mpfb2");
        assert_eq!(hit_m.method, "mesh");

        // Volume fallback when no mesh is provided.
        let vol_figs = [
            FigureRef {
                character_id: "vita",
                skeleton: &skel,
                pose: &pose,
                meshes: &[],
                root: left,
            },
            FigureRef {
                character_id: "mpfb2",
                skeleton: &skel,
                pose: &pose,
                meshes: &[],
                root: right,
            },
        ];
        let hit_vol = pick_figure(&Ray::through(eye, mpfb_aim), &vol_figs).unwrap();
        assert_eq!(hit_vol.character_id, "mpfb2");
        assert_eq!(hit_vol.method, "volume");
    }
}
