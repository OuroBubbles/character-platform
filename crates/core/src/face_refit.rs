//! Bevy-free first-cut refit of unskinned MPFB2 face accessories
//! (eyes, lashes, brows, teeth, tongue) when official body-shape
//! morphs are applied to the skinned head/face.
//!
//! Those accessory meshes have no morph targets in the derived
//! `MPFB2-Adult-body-shapes.glb`. Pose follow (`current * rest^{-1}` of
//! `head`) already keeps them on a posed head; it does not move them
//! when the bind-pose mesh morphs. This module computes a rest-space
//! translation per accessory from nearby head/face landmarks on the
//! officially shaped mesh, then the existing pose follow is applied
//! on top: `T_pose * T_refit * rest_world`.

use crate::math::{Transform3, Vec3};
use crate::soft::SkinnedMeshData;

/// Mesh-name suffixes of the unskinned MPFB2 face accessories.
pub const FACE_ACCESSORY_MESH_NAMES: &[&str] = &[
    "eyebrow001",
    "eyelashes01",
    "high-poly",
    "teeth_base",
    "tongue01",
];

/// One unskinned accessory mesh in bind / rest space.
#[derive(Clone, Debug)]
pub struct UnskinnedMesh {
    pub name: String,
    pub positions: Vec<Vec3>,
}

impl UnskinnedMesh {
    pub fn center(&self) -> Vec3 {
        if self.positions.is_empty() {
            return Vec3::ZERO;
        }
        let inv = 1.0 / self.positions.len() as f32;
        self.positions.iter().fold(Vec3::ZERO, |a, p| a + *p) * inv
    }
}

pub fn is_face_accessory_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    FACE_ACCESSORY_MESH_NAMES.iter().any(|n| {
        l == *n || l.ends_with(&format!(".{n}")) || l.ends_with(&format!("_{n}"))
    })
}

const LANDMARK_K: usize = 32;

#[derive(Clone, Debug)]
struct AccessoryPlan {
    name: String,
    rest_center: Vec3,
    rest_landmark: Vec3,
    landmark: Vec<usize>,
}

/// Landmark plan that can be evaluated against any officially shaped bind mesh.
#[derive(Clone, Debug)]
pub struct FaceAccessoryRefit {
    plans: Vec<AccessoryPlan>,
}

impl FaceAccessoryRefit {
    /// Build a plan from the rest body mesh and accessory bind positions.
    /// Landmarks are the nearest head-influenced body vertices (fallback: all
    /// vertices) to each accessory centroid. No morph deltas are invented.
    pub fn from_meshes(body: &SkinnedMeshData, accessories: &[UnskinnedMesh]) -> Self {
        let pool = head_vertex_pool(body);
        let mut plans = Vec::new();
        for acc in accessories {
            if acc.positions.is_empty() {
                continue;
            }
            let rest_center = acc.center();
            let landmark = nearest_k(&body.positions, &pool, rest_center, LANDMARK_K);
            if landmark.is_empty() {
                continue;
            }
            let rest_landmark = centroid(&body.positions, &landmark);
            plans.push(AccessoryPlan {
                name: acc.name.clone(),
                rest_center,
                rest_landmark,
                landmark,
            });
        }
        Self { plans }
    }

    pub fn is_empty(&self) -> bool {
        self.plans.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.plans.iter().map(|p| p.name.as_str())
    }

    pub fn rest_center(&self, name: &str) -> Option<Vec3> {
        self.plan(name).map(|p| p.rest_center)
    }

    pub fn rest_landmark(&self, name: &str) -> Option<Vec3> {
        self.plan(name).map(|p| p.rest_landmark)
    }

    pub fn shaped_landmark(&self, name: &str, shaped: &[Vec3]) -> Option<Vec3> {
        let p = self.plan(name)?;
        Some(centroid(shaped, &p.landmark))
    }

    /// Rest-space translation that moves the accessory with its landmark.
    pub fn translation(&self, name: &str, shaped: &[Vec3]) -> Vec3 {
        match (self.shaped_landmark(name, shaped), self.rest_landmark(name)) {
            (Some(s), Some(r)) => s - r,
            _ => Vec3::ZERO,
        }
    }

    pub fn transform(&self, name: &str, shaped: &[Vec3]) -> Transform3 {
        Transform3::from_translation(self.translation(name, shaped))
    }

    pub fn transforms(&self, shaped: &[Vec3]) -> Vec<(String, Transform3)> {
        self.plans
            .iter()
            .map(|p| (p.name.clone(), self.transform(&p.name, shaped)))
            .collect()
    }

    /// Distance between the shaped landmark and the unmoved accessory
    /// rest center's original landmark — the lag if refit is off.
    pub fn landmark_motion(&self, name: &str, shaped: &[Vec3]) -> f32 {
        self.translation(name, shaped).length()
    }

    fn plan(&self, name: &str) -> Option<&AccessoryPlan> {
        self.plans.iter().find(|p| accessory_name_matches(&p.name, name))
    }
}

fn accessory_name_matches(plan: &str, query: &str) -> bool {
    if plan.eq_ignore_ascii_case(query) {
        return true;
    }
    is_face_accessory_name(plan) && is_face_accessory_name(query) && {
        let a = plan.to_ascii_lowercase();
        let b = query.to_ascii_lowercase();
        FACE_ACCESSORY_MESH_NAMES
            .iter()
            .any(|n| (a == *n || a.ends_with(&format!(".{n}"))) && (b == *n || b.ends_with(&format!(".{n}"))))
    }
}

fn head_vertex_pool(body: &SkinnedMeshData) -> Vec<usize> {
    let head_j = body
        .joint_names
        .iter()
        .position(|n| n.eq_ignore_ascii_case("head"));
    let mut pool: Vec<usize> = Vec::new();
    if let Some(hj) = head_j {
        for (i, (js, ws)) in body.joints.iter().zip(body.weights.iter()).enumerate() {
            if (0..4).any(|k| js[k] as usize == hj && ws[k] > 0.5) {
                pool.push(i);
            }
        }
    }
    if pool.is_empty() {
        // No head joint (or no weights): fall back to every bind vertex.
        pool = (0..body.positions.len()).collect();
    }
    pool
}

fn nearest_k(positions: &[Vec3], pool: &[usize], center: Vec3, k: usize) -> Vec<usize> {
    let mut scored: Vec<(f32, usize)> = pool
        .iter()
        .copied()
        .filter(|&i| i < positions.len())
        .map(|i| ((positions[i] - center).length_squared(), i))
        .collect();
    scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(k).map(|(_, i)| i).collect()
}

fn centroid(positions: &[Vec3], ids: &[usize]) -> Vec3 {
    if ids.is_empty() {
        return Vec3::ZERO;
    }
    let mut acc = Vec3::ZERO;
    let mut n = 0u32;
    for &i in ids {
        if i < positions.len() {
            acc += positions[i];
            n += 1;
        }
    }
    if n == 0 {
        Vec3::ZERO
    } else {
        acc / n as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Mat4;
    use crate::soft::SkinnedMorphTarget;

    fn synthetic_head() -> (SkinnedMeshData, UnskinnedMesh, UnskinnedMesh) {
        // A 3x3 grid on z=0 around (0, 1.5, 0.12), skinned to head,
        // plus a Weight morph that lifts everything by 2 cm in Y and
        // a Torso morph that only moves a dummy shoulder vert.
        let mut positions = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                positions.push(Vec3::new(
                    (x as f32 - 1.0) * 0.03,
                    1.48 + y as f32 * 0.02,
                    0.12,
                ));
            }
        }
        // shoulder vert, not head-weighted
        positions.push(Vec3::new(0.20, 1.35, 0.0));
        let n = positions.len();
        let mut joints = vec![[0u16, 0, 0, 0]; n];
        let weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
        *joints.last_mut().unwrap() = [1, 0, 0, 0];
        let mut weight_deltas = vec![Vec3::new(0.0, 0.02, 0.0); n];
        *weight_deltas.last_mut().unwrap() = Vec3::ZERO;
        let mut torso_deltas = vec![Vec3::ZERO; n];
        *torso_deltas.last_mut().unwrap() = Vec3::new(0.04, 0.0, 0.0);

        let body = SkinnedMeshData {
            mesh_name: "base".into(),
            positions,
            normals: vec![Vec3::Z; n],
            joints,
            weights,
            inverse_binds: vec![Mat4::IDENTITY, Mat4::IDENTITY],
            joint_names: vec!["head".into(), "spine_03".into()],
            morph_targets: vec![
                SkinnedMorphTarget {
                    name: "Weight".into(),
                    deltas: weight_deltas,
                },
                SkinnedMorphTarget {
                    name: "TorsoWidth".into(),
                    deltas: torso_deltas,
                },
            ],
        };
        // "eye" sits at the grid center
        let eye = UnskinnedMesh {
            name: "high-poly".into(),
            positions: vec![
                Vec3::new(-0.01, 1.50, 0.12),
                Vec3::new(0.01, 1.50, 0.12),
                Vec3::new(0.0, 1.50, 0.13),
            ],
        };
        let brow = UnskinnedMesh {
            name: "eyebrow001".into(),
            positions: vec![
                Vec3::new(-0.02, 1.52, 0.12),
                Vec3::new(0.02, 1.52, 0.12),
            ],
        };
        (body, eye, brow)
    }

    #[test]
    fn weight_zero_refit_is_identity() {
        let (body, eye, brow) = synthetic_head();
        let plan = FaceAccessoryRefit::from_meshes(&body, &[eye, brow]);
        let shaped = crate::shape_proxies::apply_morph_bind_positions(&body, &[]);
        assert!(plan.translation("high-poly", &shaped).length() < 1e-6);
        assert!(plan.translation("eyebrow001", &shaped).length() < 1e-6);
        assert_eq!(plan.transform("high-poly", &shaped), Transform3::default());
    }

    #[test]
    fn weight_morph_moves_accessories_with_the_landmarks_not_the_shoulder() {
        let (body, eye, brow) = synthetic_head();
        let plan = FaceAccessoryRefit::from_meshes(&body, &[eye, brow]);
        let shaped = crate::shape_proxies::apply_morph_bind_positions(
            &body,
            &[("Weight".into(), 1.0)],
        );
        let eye_t = plan.translation("high-poly", &shaped);
        let brow_t = plan.translation("eyebrow001", &shaped);
        // Landmarks are head verts, which all rise 2 cm.
        assert!(
            (eye_t.y - 0.02).abs() < 1e-4 && eye_t.x.abs() < 1e-4,
            "eye refit should be +2cm Y, got {eye_t:?}"
        );
        assert!((brow_t.y - 0.02).abs() < 1e-4);
        // Without refit the lag equals the landmark motion.
        assert!((plan.landmark_motion("high-poly", &shaped) - 0.02).abs() < 1e-4);
        // A torso-only morph must not yank the eyes toward the shoulder.
        let torso = crate::shape_proxies::apply_morph_bind_positions(
            &body,
            &[("TorsoWidth".into(), 1.0)],
        );
        assert!(
            plan.translation("high-poly", &torso).length() < 1e-5,
            "eyes must not follow a non-head torso morph, got {:?}",
            plan.translation("high-poly", &torso)
        );
    }

    #[test]
    fn pose_follow_composes_after_rest_space_refit() {
        // T_pose * T_refit * rest, not T_refit * T_pose with a world morph,
        // and not a double application of the same delta.
        let rest = Transform3::from_translation(Vec3::new(0.0, 1.50, 0.12));
        let refit = Transform3::from_translation(Vec3::new(0.0, 0.02, 0.0));
        let pose = Transform3::from_translation(Vec3::new(0.10, 0.0, 0.0));
        let world = pose.mul_transform(refit.mul_transform(rest));
        assert!((world.translation.x - 0.10).abs() < 1e-6);
        assert!((world.translation.y - 1.52).abs() < 1e-6);
        // Applying pose follow twice would double the 10 cm X.
        let doubled = pose.mul_transform(world);
        assert!((doubled.translation.x - 0.20).abs() < 1e-6);
        assert_ne!(doubled.translation.x, world.translation.x);
    }

    #[test]
    fn accessory_name_matcher_accepts_human_prefixed_names() {
        assert!(is_face_accessory_name("high-poly"));
        assert!(is_face_accessory_name("Human.high-poly"));
        assert!(is_face_accessory_name("Human.teeth_base"));
        assert!(!is_face_accessory_name("base"));
        assert!(!is_face_accessory_name("Human"));
    }
}
