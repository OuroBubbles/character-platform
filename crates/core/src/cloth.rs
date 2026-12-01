//! Low-resolution clothing lattice (route L3, first slice: the Vita skirt).
//!
//! Engine-agnostic rest geometry and visual binds only. A Rapier (or other)
//! backend instantiates the particles and springs. No Bevy or Rapier types
//! live here, and this is not a second solver (no XPBD / FEM).

use crate::math::Vec3;
use crate::physics::PhysicsDefinition;
use crate::soft::{
    SkinnedMeshData, SoftParticleDef, SoftRegionDef, SoftSpringDef, SoftVertexBind,
};

/// A cylindrical cloth lattice for the Vita.vrm skirt, driven from `pelvis`.
///
/// Topology is `rings` (hang) × `meridians` (around Y). The waist ring is
/// spring-attached to the pelvis; lower rings hang under gravity. Visual
/// verts on the body mesh that are weighted to `*Skirt*` joints follow this
/// lattice; hair and bust are left alone.
/// Mid-ring meridian the kinematic probe is aimed at (front-right pointed flap).
pub const VITA_SKIRT_PRESS_COL: u32 = 10;

pub fn build_vita_skirt_region(
    mesh: &SkinnedMeshData,
    physics: &PhysicsDefinition,
) -> Option<SoftRegionDef> {
    const RINGS: u32 = 6;
    const MERIDIANS: u32 = 12;
    const MASS_WAIST: f32 = 0.016;
    const MASS_HANG: f32 = 0.010;
    const RAD_WAIST: f32 = 0.010;
    const RAD_HANG: f32 = 0.013;
    const K_STRETCH: f32 = 90.0;
    const D_STRETCH: f32 = 10.0;
    const K_SHEAR: f32 = 36.0;
    const D_SHEAR: f32 = 8.0;
    const K_BEND: f32 = 12.0;
    const D_BEND: f32 = 6.0;

    let pelvis = physics.body("pelvis")?;
    let skirt_joints: Vec<u16> = mesh
        .joint_names
        .iter()
        .enumerate()
        .filter(|(_, n)| n.contains("Skirt"))
        .map(|(i, _)| i as u16)
        .collect();
    if skirt_joints.is_empty() {
        return None;
    }
    let is_skirt = |j: u16| skirt_joints.iter().any(|&s| s == j);
    let skirt_w = |joints: &[u16; 4], weights: &[f32; 4]| -> f32 {
        let mut w = 0.0;
        for k in 0..4 {
            if is_skirt(joints[k]) {
                w += weights[k];
            }
        }
        w
    };

    let mut samples = Vec::new();
    for i in 0..mesh.positions.len() {
        let w = skirt_w(&mesh.joints[i], &mesh.weights[i]);
        if w >= 0.20 {
            samples.push(mesh.positions[i]);
        }
    }
    if samples.len() < 24 {
        return None;
    }

    let mut ys: Vec<f32> = samples.iter().map(|p| p.y).collect();
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let y_hem = percentile(&ys, 0.06);
    let y_waist = percentile(&ys, 0.92);
    if y_waist - y_hem < 0.05 {
        return None;
    }

    let mut particles = Vec::with_capacity((RINGS * MERIDIANS) as usize);
    let mut rest_surface = Vec::with_capacity((RINGS * MERIDIANS) as usize);
    let band = ((y_waist - y_hem) / RINGS as f32).max(0.02) * 0.85;

    for r in 0..RINGS {
        let t = r as f32 / (RINGS - 1) as f32;
        let y = y_waist * (1.0 - t) + y_hem * t;
        let mut rads: Vec<f32> = samples
            .iter()
            .filter(|p| (p.y - y).abs() <= band)
            .map(|p| (p.x * p.x + p.z * p.z).sqrt())
            .collect();
        if rads.is_empty() {
            rads = samples
                .iter()
                .map(|p| (p.x * p.x + p.z * p.z).sqrt())
                .collect();
        }
        rads.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let ring_radius = percentile(&rads, 0.72).max(0.04);

        for c in 0..MERIDIANS {
            let ang = std::f32::consts::TAU * c as f32 / MERIDIANS as f32;
            // ang = 0 is the front of Vita (facing −Z).
            let dir_x = ang.sin();
            let dir_z = -ang.cos();
            let mut best: Option<(f32, Vec3)> = None;
            for p in &samples {
                if (p.y - y).abs() > band * 1.2 {
                    continue;
                }
                let pa = p.x.atan2(-p.z);
                let mut da = pa - ang;
                while da > std::f32::consts::PI {
                    da -= std::f32::consts::TAU;
                }
                while da < -std::f32::consts::PI {
                    da += std::f32::consts::TAU;
                }
                let score = da.abs() * ring_radius + (p.y - y).abs() * 0.5;
                if best.map(|(s, _)| score < s).unwrap_or(true) {
                    best = Some((score, *p));
                }
            }
            let rest = if let Some((score, p)) = best {
                let rad = if score < 0.08 {
                    (p.x * p.x + p.z * p.z).sqrt().max(0.04)
                } else {
                    ring_radius
                };
                Vec3::new(dir_x * rad, y, dir_z * rad)
            } else {
                Vec3::new(dir_x * ring_radius, y, dir_z * ring_radius)
            };

            let attach_stiffness = if r == 0 {
                280.0
            } else if r == 1 {
                48.0
            } else {
                0.0
            };
            let attach_damping = if r == 0 {
                36.0
            } else if r == 1 {
                14.0
            } else {
                0.0
            };
            let body_anchor_local = pelvis.rest_world.inverse().transform_point(rest);
            particles.push(SoftParticleDef {
                rest_world: rest,
                mass: if r == 0 { MASS_WAIST } else { MASS_HANG },
                radius: if r == 0 { RAD_WAIST } else { RAD_HANG },
                attach_stiffness,
                attach_damping,
                body_anchor_local,
                // Layer 0 = waist (no body collision). Layer 1 = hanging cloth.
                layer: if r == 0 { 0 } else { 1 },
            });
            rest_surface.push(rest);
        }
    }

    let mut springs = Vec::new();
    let idx = |r: u32, c: u32| (r * MERIDIANS + c) as usize;
    let mut add = |a: usize, b: usize, k: f32, d: f32| {
        if a == b {
            return;
        }
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        if springs.iter().any(|s: &SoftSpringDef| s.a == a && s.b == b) {
            return;
        }
        let rest_length = (rest_surface[a] - rest_surface[b]).length().max(0.002);
        springs.push(SoftSpringDef {
            a,
            b,
            rest_length,
            stiffness: k,
            damping: d,
        });
    };
    for r in 0..RINGS {
        for c in 0..MERIDIANS {
            let i = idx(r, c);
            let c_next = (c + 1) % MERIDIANS;
            add(i, idx(r, c_next), K_STRETCH, D_STRETCH);
            if r + 1 < RINGS {
                add(i, idx(r + 1, c), K_STRETCH, D_STRETCH);
                add(i, idx(r + 1, c_next), K_SHEAR, D_SHEAR);
                let c_prev = (c + MERIDIANS - 1) % MERIDIANS;
                add(i, idx(r + 1, c_prev), K_SHEAR, D_SHEAR);
            }
            if r + 2 < RINGS {
                add(i, idx(r + 2, c), K_BEND, D_BEND);
            }
            let c2 = (c + 2) % MERIDIANS;
            add(i, idx(r, c2), K_BEND, D_BEND);
        }
    }

    let mut vertices = Vec::new();
    for i in 0..mesh.positions.len() {
        let w = skirt_w(&mesh.joints[i], &mesh.weights[i]);
        if w < 0.15 {
            continue;
        }
        let p = mesh.positions[i];
        let (lattice, _dist) = cylindrical_grid_weights(&rest_surface, RINGS, MERIDIANS, p);
        let mut rest_l = Vec3::ZERO;
        for &(li, lw) in &lattice {
            if let Some(q) = rest_surface.get(li as usize) {
                rest_l += *q * lw;
            }
        }
        let blend = smoothstep(0.15, 0.80, w);
        vertices.push(SoftVertexBind {
            vertex: i as u32,
            bind_position: p,
            joints: mesh.joints[i],
            weights: mesh.weights[i],
            lattice,
            residual: p - rest_l,
            blend,
        });
    }

    // Meridian 0 sits at the authored front slit, so a centre press reads as
    // a ball on bare thigh. Meridian 11 is the front-right wrap / pointed flap.
    let mid_front = idx(RINGS / 2, VITA_SKIRT_PRESS_COL);
    let front = rest_surface[mid_front];
    let probe_radius = 0.040;
    // Inward in the horizontal plane, so the stroke hits the solid side/front
    // flap face-on instead of sliding into the authored thigh slit along +Z.
    let press_dir = Vec3::new(-front.x, 0.0, -front.z).normalize_or(Vec3::X);
    // Park well outside the flap so a hip sway cannot bump a leftover probe,
    // and so retraction does not have to jump through the skirt with CCD.
    let probe_rest = front - press_dir * (RAD_HANG + probe_radius + 0.22);

    Some(SoftRegionDef {
        name: "vita_skirt".into(),
        attach_body: "pelvis".into(),
        mesh_name: mesh.mesh_name.clone(),
        rows: RINGS,
        cols: MERIDIANS,
        layers: 1,
        particles,
        springs,
        vertices,
        bind_positions: mesh.positions.clone(),
        inverse_binds: mesh.inverse_binds.clone(),
        joint_names: mesh.joint_names.clone(),
        probe_radius,
        probe_rest,
        press_dir,
        volume_cells: vec![],
        volume_rest: vec![],
        volume_stiffness: 0.0,
        bulge_stiffness: 0.0,
        collide_with_body: true,
        self_collision: true,
        skull_proxy_radius: 0.0,
        skull_proxy_local: crate::math::Vec3::ZERO,
    })
}

fn percentile(sorted: &[f32], t: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f32 * t.clamp(0.0, 1.0)).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 3×3 Gaussian on a cylindrical (row × wrapping-column) surface grid.
pub(crate) fn cylindrical_grid_weights(
    surface: &[Vec3],
    rows: u32,
    cols: u32,
    p: Vec3,
) -> ([(u16, f32); 9], f32) {
    let mut best = 0usize;
    let mut best_d = f32::MAX;
    for (i, q) in surface.iter().enumerate() {
        let d2 = (*q - p).length_squared();
        if d2 < best_d {
            best_d = d2;
            best = i;
        }
    }
    let dist = best_d.sqrt();
    if cols == 0 || rows == 0 || surface.is_empty() {
        return (
            [
                (0, 1.0),
                (0, 0.0),
                (0, 0.0),
                (0, 0.0),
                (0, 0.0),
                (0, 0.0),
                (0, 0.0),
                (0, 0.0),
                (0, 0.0),
            ],
            dist,
        );
    }
    let r0 = (best as u32) / cols;
    let c0 = (best as u32) % cols;
    let mut spacing = 0.02f32;
    let j = (r0 * cols + (c0 + 1) % cols) as usize;
    if j < surface.len() {
        spacing = (surface[best] - surface[j]).length();
    }
    let sigma = (spacing * 0.85).max(1e-4);
    let two_s2 = 2.0 * sigma * sigma;
    let mut pairs = [(0u16, 0.0f32); 9];
    let mut sum = 0.0f32;
    let mut k = 0usize;
    for dr in -1_i32..=1 {
        for dc in -1_i32..=1 {
            let r = r0 as i32 + dr;
            let c = (c0 as i32 + dc).rem_euclid(cols as i32) as u32;
            if r >= 0 && (r as u32) < rows {
                let i = (r as u32 * cols + c) as usize;
                if i < surface.len() {
                    let d2 = (surface[i] - p).length_squared();
                    let wt = (-d2 / two_s2).exp();
                    pairs[k] = (i as u16, wt);
                    sum += wt;
                }
            }
            k += 1;
        }
    }
    if sum > 0.0 {
        for pair in &mut pairs {
            pair.1 /= sum;
        }
    } else {
        pairs[0] = (best as u16, 1.0);
    }
    (pairs, dist)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Mat4, Quat, Transform3};
    use crate::physics::{
        ColliderShape, CollisionProxy, PhysicsDefinition, RigidBodyDef, DEFAULT_PHYSICS_HZ,
    };
    use crate::soft::deform_bind_positions;
    use crate::{Skeleton, SkeletonPose};

    fn synthetic_skirt_mesh() -> SkinnedMeshData {
        let mut positions = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        // joint 0 = pelvis (unused on skirt verts), 1 = a skirt joint.
        for r in 0..8u32 {
            let t = r as f32 / 7.0;
            let y = 1.10 * (1.0 - t) + 0.66 * t;
            let rad = 0.12 + 0.10 * t;
            for c in 0..12u32 {
                let ang = std::f32::consts::TAU * c as f32 / 12.0;
                positions.push(Vec3::new(rad * ang.sin(), y, -rad * ang.cos()));
                joints.push([1, 0, 0, 0]);
                weights.push([1.0, 0.0, 0.0, 0.0]);
            }
        }
        let n = positions.len();
        SkinnedMeshData {
            mesh_name: "Body.baked".into(),
            positions,
            normals: vec![Vec3::Z; n],
            joints,
            weights,
            inverse_binds: vec![Mat4::IDENTITY, Mat4::IDENTITY],
            joint_names: vec!["pelvis".into(), "J_Sec_L_SideSkirt00".into()],
            morph_targets: Vec::new(),
        }
    }

    fn pelvis_physics() -> PhysicsDefinition {
        PhysicsDefinition {
            format_version: 1,
            timestep_hz: DEFAULT_PHYSICS_HZ,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ground_y: -0.12,
            bodies: vec![RigidBodyDef {
                name: "pelvis".into(),
                bone: crate::skeleton::BoneId(0),
                welded_bones: vec![],
                mass: 12.0,
                collider: CollisionProxy {
                    name: "pelvis".into(),
                    shape: ColliderShape::Capsule {
                        half_height: 0.08,
                        radius: 0.08,
                    },
                    local: Transform3::IDENTITY,
                },
                rest_world: Transform3::from_translation_rotation(
                    Vec3::new(0.0, 0.98, 0.0),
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

    #[test]
    fn synthetic_skirt_builds_a_wrapped_lattice() {
        let mesh = synthetic_skirt_mesh();
        let physics = pelvis_physics();
        let region = build_vita_skirt_region(&mesh, &physics).expect("region");
        assert_eq!(region.rows, 6);
        assert_eq!(region.cols, 12);
        assert_eq!(region.layers, 1);
        assert_eq!(region.particle_count(), 72);
        assert!(region.collide_with_body);
        assert!(region.springs.len() > 72, "need stretch/shear/bend springs");
        // Meridian wrap: some spring must connect column 0 and last column.
        let wraps = region.springs.iter().any(|s| {
            let ca = s.a as u32 % 12;
            let cb = s.b as u32 % 12;
            (ca == 0 && cb == 11) || (ca == 11 && cb == 0)
        });
        assert!(wraps, "circumferential springs must wrap the seam");
        let waist_attached = region
            .particles
            .iter()
            .take(12)
            .all(|p| p.attach_stiffness > 100.0 && p.layer == 0);
        assert!(waist_attached);
        let hem_free = region
            .particles
            .iter()
            .skip(24)
            .all(|p| p.attach_stiffness == 0.0 && p.layer == 1);
        assert!(hem_free, "lower rings must hang, not weld to the pelvis");
        assert!(region.vertices.len() >= 80);
        // Rest deform is a no-op when particles sit at rest.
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
        assert!(max < 0.002, "rest deform moved skin by {max} m");
    }

    #[test]
    fn cylindrical_weights_wrap_the_meridian_seam() {
        let mut surface = Vec::new();
        for r in 0..4u32 {
            for c in 0..8u32 {
                let ang = std::f32::consts::TAU * c as f32 / 8.0;
                surface.push(Vec3::new(0.2 * ang.sin(), 1.0 - r as f32 * 0.1, -0.2 * ang.cos()));
            }
        }
        // A point on the seam (between col 0 and col 7).
        let p = Vec3::new(0.02, 0.95, -0.2);
        let (w, _) = cylindrical_grid_weights(&surface, 4, 8, p);
        let cols: Vec<u16> = w
            .iter()
            .filter(|(_, wt)| *wt > 0.05)
            .map(|(i, _)| i % 8)
            .collect();
        assert!(
            cols.contains(&0) && cols.contains(&7),
            "seam point should blend columns 0 and 7, got {cols:?}"
        );
    }
}
