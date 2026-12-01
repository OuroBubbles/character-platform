//! Vita bust / chest local soft tissue (route L3).
//!
//! Engine-agnostic rest geometry and visual binds only. A Rapier backend
//! instantiates the particles and springs. No Bevy or Rapier types live here,
//! and this is not a second solver (no XPBD / FEM).
//!
//! The region is one breast: Vita `J_Sec_L_Bust*` (world −X, screen-left in a
//! front view). It is a volumetric hex lattice in the same class as the
//! accepted MPFB2 left-thigh r3 patch, attached to `spine_03` (UpperChest).

use crate::math::Vec3;
use crate::physics::PhysicsDefinition;
use crate::skeleton::Skeleton;
use crate::soft::{
    hex_volume, surface_grid_weights, SkinnedMeshData, SoftParticleDef, SoftRegionDef,
    SoftSpringDef, SoftVertexBind,
};

fn is_left_bust_joint(name: &str) -> bool {
    name.contains("L_Bust") || name.contains("Bust_L") || name.contains("L_Breast")
}

fn weight_on_named(
    mesh: &SkinnedMeshData,
    joints: &[u16; 4],
    weights: &[f32; 4],
    pred: impl Fn(&str) -> bool,
) -> f32 {
    let mut w = 0.0;
    for k in 0..4 {
        if weights[k] <= 1e-5 {
            continue;
        }
        if let Some(n) = mesh.joint_names.get(joints[k] as usize) {
            if pred(n) {
                w += weights[k];
            }
        }
    }
    w
}

/// Volumetric Rapier lattice on the front of Vita's left-named breast.
pub fn build_vita_bust_region(
    mesh: &SkinnedMeshData,
    physics: &PhysicsDefinition,
    _skeleton: &Skeleton,
) -> Option<SoftRegionDef> {
    let body = physics.body("spine_03")?;
    let mut candidates: Vec<(usize, Vec3, Vec3, f32)> = Vec::new();
    for i in 0..mesh.positions.len() {
        let p = mesh.positions[i];
        let n = mesh.normals.get(i).copied().unwrap_or(-Vec3::Z);
        let w = weight_on_named(mesh, &mesh.joints[i], &mesh.weights[i], is_left_bust_joint);
        // One breast only (world −X). Front of Vita is −Z.
        if w >= 0.20 && p.x < -0.01 && p.z < -0.04 && (1.19..=1.33).contains(&p.y) {
            candidates.push((i, p, n, w));
        }
    }
    if candidates.len() < 16 {
        return None;
    }

    const ROWS: u32 = 7;
    const COLS: u32 = 6;
    const LAYERS: u32 = 3;
    // Inward offsets along −normal: surface sits just outside the skin,
    // mid and deep sample the flesh toward the chest wall.
    const DEPTH: [f32; 3] = [0.002, 0.012, 0.024];

    let y_min = candidates.iter().map(|c| c.1.y).fold(f32::MAX, f32::min);
    let y_max = candidates.iter().map(|c| c.1.y).fold(f32::MIN, f32::max);
    let x_min = candidates.iter().map(|c| c.1.x).fold(f32::MAX, f32::min);
    let x_max = candidates.iter().map(|c| c.1.x).fold(f32::MIN, f32::max);

    let mut surface: Vec<(Vec3, Vec3)> = Vec::new();
    for r in 0..ROWS {
        let ty = if ROWS == 1 {
            0.5
        } else {
            r as f32 / (ROWS - 1) as f32
        };
        let y = y_min + (y_max - y_min) * (0.10 + 0.80 * ty);
        for c in 0..COLS {
            let tx = if COLS == 1 {
                0.5
            } else {
                c as f32 / (COLS - 1) as f32
            };
            let x = x_min + (x_max - x_min) * (0.10 + 0.80 * tx);
            let mut best: Option<(f32, Vec3, Vec3)> = None;
            for &(_, p, n, _) in &candidates {
                let d = (p.x - x).hypot(p.y - y);
                // Prefer the front (more negative Z) of the breast.
                let score = d + 0.35 * p.z;
                if best.map(|(s, _, _)| score < s).unwrap_or(true) {
                    best = Some((score, p, n));
                }
            }
            let (_, p, n) = best?;
            let n = n.normalize_or(-Vec3::Z);
            // Outward should point forward (−Z). Flip if a normal is inward.
            let n = if n.z > 0.0 { -n } else { n };
            surface.push((p, n));
        }
    }

    let mut particles = Vec::new();
    let idx = |r: u32, c: u32, l: u32| ((r * COLS + c) * LAYERS + l) as usize;
    for r in 0..ROWS {
        for c in 0..COLS {
            let (p, n) = surface[(r * COLS + c) as usize];
            let border = r == 0 || c == 0 || r + 1 == ROWS || c + 1 == COLS;
            let second = r == 1 || c == 1 || r + 2 == ROWS || c + 2 == COLS;
            for l in 0..LAYERS {
                let rest = p + n * 0.003 - n * DEPTH[l as usize];
                let (attach_stiffness, attach_damping) = match (l, border, second) {
                    (2, true, _) => (320.0, 22.0),
                    (2, _, _) => (220.0, 18.0),
                    (1, true, _) => (90.0, 14.0),
                    (1, _, _) => (28.0, 10.0),
                    (0, true, _) => (180.0, 16.0),
                    (0, _, true) => (36.0, 10.0),
                    (0, _, _) => (8.0, 6.0),
                    _ => (20.0, 10.0),
                };
                let body_anchor_local = body.rest_world.inverse().transform_point(rest);
                particles.push(SoftParticleDef {
                    rest_world: rest,
                    mass: if l == 0 { 0.010 } else { 0.008 },
                    radius: if l == 0 { 0.010 } else { 0.008 },
                    attach_stiffness,
                    attach_damping,
                    body_anchor_local,
                    layer: l,
                });
            }
        }
    }

    let mut springs = Vec::new();
    let mut add = |a: usize, b: usize, stiffness: f32, damping: f32| {
        if a >= b {
            return;
        }
        let rest = (particles[a].rest_world - particles[b].rest_world).length();
        if rest < 1e-5 {
            return;
        }
        springs.push(SoftSpringDef {
            a,
            b,
            rest_length: rest,
            stiffness,
            damping,
        });
    };
    for r in 0..ROWS {
        for c in 0..COLS {
            for l in 0..LAYERS {
                let a = idx(r, c, l);
                let (struct_k, shear_k) = match l {
                    0 => (42.0, 22.0),
                    1 => (65.0, 30.0),
                    _ => (80.0, 36.0),
                };
                if c + 1 < COLS {
                    add(a, idx(r, c + 1, l), struct_k, 7.0);
                }
                if r + 1 < ROWS {
                    add(a, idx(r + 1, c, l), struct_k, 7.0);
                }
                if r + 1 < ROWS && c + 1 < COLS {
                    add(a, idx(r + 1, c + 1, l), shear_k, 5.0);
                }
                if r + 1 < ROWS && c > 0 {
                    add(a, idx(r + 1, c - 1, l), shear_k, 5.0);
                }
                if l + 1 < LAYERS {
                    add(a, idx(r, c, l + 1), 95.0, 8.0);
                    if c + 1 < COLS {
                        add(a, idx(r, c + 1, l + 1), 40.0, 5.0);
                    }
                    if r + 1 < ROWS {
                        add(a, idx(r + 1, c, l + 1), 40.0, 5.0);
                    }
                }
            }
        }
    }

    let mut volume_cells = Vec::new();
    let mut volume_rest = Vec::new();
    for r in 0..ROWS - 1 {
        for c in 0..COLS - 1 {
            for l in 0..LAYERS - 1 {
                let cell = [
                    idx(r, c, l + 1),
                    idx(r, c + 1, l + 1),
                    idx(r + 1, c, l + 1),
                    idx(r + 1, c + 1, l + 1),
                    idx(r, c, l),
                    idx(r, c + 1, l),
                    idx(r + 1, c, l),
                    idx(r + 1, c + 1, l),
                ];
                let pts: Vec<Vec3> = cell.iter().map(|&i| particles[i].rest_world).collect();
                let v = hex_volume(&pts);
                if v.abs() > 1e-9 {
                    volume_cells.push(cell);
                    volume_rest.push(v);
                }
            }
        }
    }

    let mut surface_pts: Vec<Vec3> = Vec::new();
    let mut surface_ids: Vec<usize> = Vec::new();
    for r in 0..ROWS {
        for c in 0..COLS {
            let i = idx(r, c, 0);
            surface_pts.push(particles[i].rest_world);
            surface_ids.push(i);
        }
    }
    let mut vertices = Vec::new();
    for i in 0..mesh.positions.len() {
        let p = mesh.positions[i];
        let w = weight_on_named(mesh, &mesh.joints[i], &mesh.weights[i], is_left_bust_joint);
        if w < 0.15 || p.x > 0.01 || p.z > -0.02 || !(1.16..=1.35).contains(&p.y) {
            continue;
        }
        let (local_w, dist) = surface_grid_weights(&surface_pts, ROWS, COLS, p);
        let mut lattice = [(0u16, 0.0f32); 9];
        for k in 0..9 {
            let si = local_w[k].0 as usize;
            if local_w[k].1 > 0.0 && si < surface_ids.len() {
                lattice[k] = (surface_ids[si] as u16, local_w[k].1);
            }
        }
        let blend =
            (1.0 - ((dist - 0.008) / 0.030).clamp(0.0, 1.0)) * ((w - 0.15) / 0.55).clamp(0.0, 1.0);
        if blend < 0.04 {
            continue;
        }
        let mut residual = p;
        for &(li, lw) in &lattice {
            residual -= particles[li as usize].rest_world * lw;
        }
        vertices.push(SoftVertexBind {
            vertex: i as u32,
            bind_position: p,
            joints: mesh.joints[i],
            weights: mesh.weights[i],
            lattice,
            residual,
            blend,
        });
    }
    if vertices.len() < 24 {
        return None;
    }

    let centre = idx(ROWS / 2, COLS / 2, 0);
    let aim = particles[centre].rest_world;
    let n = surface[(ROWS / 2 * COLS + COLS / 2) as usize].1;
    let press_dir = -n.normalize_or(Vec3::Z);
    let probe_radius = 0.024;
    // Park just in front of the surface along the outward normal.
    let probe_rest = aim - press_dir * (0.010 + probe_radius + 0.006);

    Some(SoftRegionDef {
        name: "vita-bust-l".into(),
        attach_body: "spine_03".into(),
        mesh_name: mesh.mesh_name.clone(),
        rows: ROWS,
        cols: COLS,
        layers: LAYERS,
        particles,
        springs,
        vertices,
        bind_positions: mesh.positions.clone(),
        inverse_binds: mesh.inverse_binds.clone(),
        joint_names: mesh.joint_names.clone(),
        probe_radius,
        probe_rest,
        press_dir,
        volume_cells,
        volume_rest,
        volume_stiffness: 8.0e8,
        bulge_stiffness: 70.0,
        collide_with_body: false,
        self_collision: false,
        skull_proxy_radius: 0.0,
        skull_proxy_local: Vec3::ZERO,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Mat4, Quat, Transform3};
    use crate::physics::{
        ColliderShape, CollisionProxy, PhysicsDefinition, RigidBodyDef, DEFAULT_PHYSICS_HZ,
    };
    use crate::skeleton::{Bone, BoneId, Skeleton};
    use crate::soft::deform_bind_positions;
    use crate::SkeletonPose;

    fn bust_physics() -> PhysicsDefinition {
        PhysicsDefinition {
            format_version: 1,
            timestep_hz: DEFAULT_PHYSICS_HZ,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ground_y: -0.12,
            bodies: vec![RigidBodyDef {
                name: "spine_03".into(),
                bone: BoneId(0),
                welded_bones: vec![],
                mass: 8.0,
                collider: CollisionProxy {
                    name: "spine_03".into(),
                    shape: ColliderShape::Capsule {
                        half_height: 0.06,
                        radius: 0.08,
                    },
                    local: Transform3::IDENTITY,
                },
                rest_world: Transform3::from_translation_rotation(
                    Vec3::new(0.0, 1.28, -0.02),
                    Quat::IDENTITY,
                ),
                linear_damping: 0.2,
                angular_damping: 0.2,
            }],
            joints: vec![],
            stance: None,
            support_omega_scale: 1.0,
            torso_omega_scale: 1.0,
        }
    }

    fn synthetic_bust_mesh() -> SkinnedMeshData {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        // A small front-facing patch at the left breast.
        for iy in 0..8 {
            let y = 1.20 + iy as f32 * 0.014;
            for ix in 0..8 {
                let x = -0.10 + ix as f32 * 0.010;
                let z = -0.12 + 0.03 * ((ix as f32 - 3.5).powi(2) + (iy as f32 - 3.5).powi(2))
                    / 25.0;
                positions.push(Vec3::new(x, y, z));
                normals.push(Vec3::new(0.0, 0.0, -1.0));
                joints.push([1, 0, 0, 0]);
                weights.push([1.0, 0.0, 0.0, 0.0]);
            }
        }
        let _n = positions.len();
        SkinnedMeshData {
            mesh_name: "Body.baked".into(),
            positions,
            normals,
            joints,
            weights,
            inverse_binds: vec![Mat4::IDENTITY, Mat4::IDENTITY],
            joint_names: vec!["J_Bip_C_UpperChest".into(), "J_Sec_L_Bust1".into()],
            morph_targets: Vec::new(),
        }
    }

    #[test]
    fn synthetic_bust_builds_a_volume_lattice() {
        let mesh = synthetic_bust_mesh();
        let physics = bust_physics();
        let skeleton = Skeleton {
            bones: vec![Bone {
                id: BoneId(0),
                name: "spine_03".into(),
                parent: None,
                rest_local: Transform3::from_translation(Vec3::new(0.0, 1.28, -0.02)),
            }],
            inverse_bind: vec![],
            aliases: Default::default(),
        };
        let region = build_vita_bust_region(&mesh, &physics, &skeleton).expect("region");
        assert_eq!(region.attach_body, "spine_03");
        assert_eq!(region.rows, 7);
        assert_eq!(region.cols, 6);
        assert_eq!(region.layers, 3);
        assert_eq!(region.particle_count(), 7 * 6 * 3);
        assert!(!region.volume_cells.is_empty());
        assert!(region.bulge_stiffness > 0.0);
        assert!(!region.collide_with_body);
        assert!(region.vertices.len() >= 24);
        assert!(region.press_dir.z > 0.5, "press should go inward (+Z) on Vita");
        let rest: Vec<Vec3> = region.particles.iter().map(|p| p.rest_world).collect();
        let pose = SkeletonPose {
            locals: vec![Transform3::IDENTITY],
            worlds: vec![Transform3::IDENTITY],
        };
        let out = deform_bind_positions(&region, &Skeleton::default(), &pose, &rest);
        let mut max = 0.0f32;
        for v in &region.vertices {
            let i = v.vertex as usize;
            max = max.max((out[i] - region.bind_positions[i]).length());
        }
        assert!(max < 0.003, "rest deform moved bust skin by {max} m");
        let _ = skeleton;
    }
}
