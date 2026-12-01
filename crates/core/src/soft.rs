//! Local soft-tissue region: an engine-agnostic lattice plus visual bindings.
//!
//! The first slice is one region (the front of an MPFB2 thigh) driven by a
//! body proxy. Rapier (or any other backend) instantiates the particles and
//! springs; this module only describes rest geometry and how the visual skin
//! follows the lattice. No Bevy or Rapier types live here.

use serde::{Deserialize, Serialize};

use crate::math::{Mat4, Quat, Transform3, Vec3};
use crate::physics::PhysicsDefinition;
use crate::pose::SkeletonPose;
use crate::skeleton::Skeleton;

/// A rest-pose vertex of a skinned visual mesh, used to bind a soft region.
#[derive(Clone, Debug)]
pub struct SkinnedVertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// Skin-joint indices (into [`SkinnedMeshData::joint_names`]).
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Named glTF morph-target position deltas for a skinned mesh. Empty when
/// the source primitive has no targets. Deltas are bind-space, same length
/// as [`SkinnedMeshData::positions`].
#[derive(Clone, Debug, Default)]
pub struct SkinnedMorphTarget {
    pub name: String,
    pub deltas: Vec<Vec3>,
}

/// CPU copy of one skinned mesh. Mesh bytes still live in the source file;
/// this is only what the soft-region builder needs.
#[derive(Clone, Debug)]
pub struct SkinnedMeshData {
    pub mesh_name: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub inverse_binds: Vec<Mat4>,
    pub joint_names: Vec<String>,
    /// Official (or other) morph position deltas. Empty for meshes that
    /// have no targets. Not used by soft-tissue / cloth / hair builders.
    pub morph_targets: Vec<SkinnedMorphTarget>,
}

impl SkinnedMeshData {
    pub fn vertex(&self, i: usize) -> Option<SkinnedVertex> {
        Some(SkinnedVertex {
            position: *self.positions.get(i)?,
            normal: self.normals.get(i).copied().unwrap_or(Vec3::Z),
            joints: *self.joints.get(i)?,
            weights: *self.weights.get(i)?,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoftParticleDef {
    pub rest_world: Vec3,
    pub mass: f32,
    pub radius: f32,
    /// Hooke stiffness of the spring that ties this particle to `attach_body`
    /// at `body_anchor_local`. Border particles are stiffer than the interior
    /// so a press makes a local dent instead of sliding the whole patch.
    pub attach_stiffness: f32,
    pub attach_damping: f32,
    pub body_anchor_local: Vec3,
    /// 0 = surface (visual + probe contact), then inward toward the bone.
    #[serde(default)]
    pub layer: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoftSpringDef {
    pub a: usize,
    pub b: usize,
    pub rest_length: f32,
    pub stiffness: f32,
    pub damping: f32,
}

/// How one visual vertex follows the lattice.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoftVertexBind {
    pub vertex: u32,
    pub bind_position: Vec3,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
    /// Up to nine lattice particles (a 3×3 surface neighbourhood). Weights sum to 1.
    pub lattice: [(u16, f32); 9],
    /// Rest-space residual so high-frequency skin detail is kept:
    /// `bind_position - sum(lattice_w * particle_rest)`.
    pub residual: Vec3,
    /// 0 = pure skinning, 1 = fully lattice-driven.
    pub blend: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoftRegionDef {
    pub name: String,
    /// Canonical physics body the patch is welded to (e.g. `thigh_l`).
    pub attach_body: String,
    /// Visual mesh this region deforms (`base` on MPFB2).
    pub mesh_name: String,
    pub rows: u32,
    pub cols: u32,
    /// Through-thickness samples; 1 is a surface membrane, 3 is the r2 volume.
    #[serde(default = "default_layers")]
    pub layers: u32,
    pub particles: Vec<SoftParticleDef>,
    pub springs: Vec<SoftSpringDef>,
    pub vertices: Vec<SoftVertexBind>,
    /// Bind-pose positions of the whole visual mesh; deform writes a sparse
    /// subset and leaves the rest unchanged.
    pub bind_positions: Vec<Vec3>,
    pub inverse_binds: Vec<Mat4>,
    pub joint_names: Vec<String>,
    pub probe_radius: f32,
    /// Rest (undeformed) probe centre, in front of the patch along +Z.
    pub probe_rest: Vec3,
    /// World-space inward press direction (unit).
    pub press_dir: Vec3,
    /// Hex cells (8 corners) used for volume-restoring forces. Still Rapier
    /// particles; this is not a second solver.
    #[serde(default)]
    pub volume_cells: Vec<[usize; 8]>,
    #[serde(default)]
    pub volume_rest: Vec<f32>,
    #[serde(default)]
    pub volume_stiffness: f32,
    /// Outward force on the surface annulus, in N per metre of contact
    /// indentation. This is the Poisson-like term that raises a bulge
    /// around a press; the volume term alone also pushes the contact
    /// point back into the probe and cannot be raised enough to lift
    /// a visible ring. Applied as Rapier `add_force`, not a second solver.
    #[serde(default)]
    pub bulge_stiffness: f32,
    /// When true, hanging particles collide with body proxies and the ground
    /// (cloth). The thigh lattice leaves this off so it only hits the probe.
    #[serde(default)]
    pub collide_with_body: bool,
    /// Particle–particle collision for a cloth lattice. Off when unstable.
    #[serde(default)]
    pub self_collision: bool,
    /// When > 0, hanging particles collide with this ball (radius, local to
    /// `attach_body`) instead of the attach body's main capsule. Used so
    /// Vita hair is not born inside the ragdoll head capsule. 0 leaves the
    /// existing body colliders alone (thigh / skirt).
    #[serde(default)]
    pub skull_proxy_radius: f32,
    #[serde(default)]
    pub skull_proxy_local: Vec3,
}

fn default_layers() -> u32 {
    1
}

impl SoftRegionDef {
    pub fn particle_count(&self) -> usize {
        self.particles.len()
    }

    pub fn layers(&self) -> u32 {
        self.layers.max(1)
    }

    pub fn index(&self, r: u32, c: u32, l: u32) -> usize {
        ((r * self.cols + c) * self.layers() + l) as usize
    }

    pub fn surface_center_index(&self) -> usize {
        self.index(self.rows / 2, self.cols / 2, 0)
    }

    /// Surface-layer annulus around the centre, just outside a typical probe
    /// contact (two grid steps). This is where a volumetric bulge should rise.
    pub fn surface_ring_indices(&self) -> Vec<usize> {
        let r0 = self.rows / 2;
        let c0 = self.cols / 2;
        let mut out = Vec::new();
        for dr in -2_i32..=2 {
            for dc in -2_i32..=2 {
                let chebyshev = dr.abs().max(dc.abs());
                if chebyshev != 2 {
                    continue;
                }
                let r = r0 as i32 + dr;
                let c = c0 as i32 + dc;
                if r >= 0 && c >= 0 && (r as u32) < self.rows && (c as u32) < self.cols {
                    out.push(self.index(r as u32, c as u32, 0));
                }
            }
        }
        out
    }

    pub fn is_border(rows: u32, cols: u32, i: usize) -> bool {
        let r = i as u32 / cols;
        let c = i as u32 % cols;
        r == 0 || c == 0 || r + 1 == rows || c + 1 == cols
    }

    /// Kinematic probe world position: `depth` metres along `press_dir` from
    /// `probe_rest`, but evaluated in the current attach-body frame so a
    /// standing (or falling) thigh does not walk away from the press.
    pub fn probe_world_at(&self, body_rest: Transform3, body_now: Transform3, depth: f32) -> Vec3 {
        let local_rest = body_rest.inverse().transform_point(self.probe_rest);
        let local_dir = body_rest.rotation.inverse() * self.press_dir;
        body_now.transform_point(local_rest + local_dir * depth)
    }
}

/// Build a volumetric soft lattice on the front of the left thigh.
///
/// Why this region: it is a large, clearly visible surface on a single
/// primary bone (`thigh_l`), so a press reads as a local dent and cannot be
/// mistaken for the whole hip sliding. The lower abdomen sits on the pelvis
/// and is harder to separate from a rigid translation of the trunk.
///
/// r2 is a multi-layer hex lattice (surface / mid / deep) with
/// through-thickness springs and volume-restoring forces, so a press can
/// raise a surrounding bulge instead of only sinking a membrane pit.
pub fn build_front_thigh_region(
    skeleton: &Skeleton,
    physics: &PhysicsDefinition,
    mesh: &SkinnedMeshData,
) -> Option<SoftRegionDef> {
    let body = physics.body("thigh_l")?;
    let thigh_name = mesh
        .joint_names
        .iter()
        .find(|n| *n == "thigh_l" || skeleton.find_by_name(n).is_some() && n.ends_with("UpperLeg"))
        .cloned()
        .unwrap_or_else(|| "thigh_l".into());
    let thigh_joint = mesh
        .joint_names
        .iter()
        .position(|n| n == &thigh_name || n == "thigh_l")?;
    let thigh_joint = thigh_joint as u16;

    let mut candidates: Vec<(usize, Vec3, Vec3, f32)> = Vec::new();
    for i in 0..mesh.positions.len() {
        let p = mesh.positions[i];
        let n = mesh.normals.get(i).copied().unwrap_or(Vec3::Z);
        let w = weight_on(&mesh.joints[i], &mesh.weights[i], thigh_joint);
        // Front of the left thigh in MPFB2 bind pose: +X, mid shaft, +Z.
        if w >= 0.55 && p.x > 0.02 && (0.50..=0.80).contains(&p.y) && p.z > 0.04 {
            candidates.push((i, p, n, w));
        }
    }
    if candidates.len() < 16 {
        return None;
    }

    const ROWS: u32 = 8;
    const COLS: u32 = 7;
    const LAYERS: u32 = 3;
    // Inward offsets along -normal: surface sits just outside the skin,
    // mid and deep sample the flesh toward the femur (capsule radius ~8 cm).
    const DEPTH: [f32; 3] = [0.003, 0.016, 0.030];
    let y_min = candidates.iter().map(|c| c.1.y).fold(f32::MAX, f32::min);
    let y_max = candidates.iter().map(|c| c.1.y).fold(f32::MIN, f32::max);
    let x_min = candidates.iter().map(|c| c.1.x).fold(f32::MAX, f32::min);
    let x_max = candidates.iter().map(|c| c.1.x).fold(f32::MIN, f32::max);

    let mut surface: Vec<(Vec3, Vec3)> = Vec::new();
    for r in 0..ROWS {
        let ty = if ROWS == 1 { 0.5 } else { r as f32 / (ROWS - 1) as f32 };
        let y = y_min + (y_max - y_min) * (0.08 + 0.84 * ty);
        for c in 0..COLS {
            let tx = if COLS == 1 { 0.5 } else { c as f32 / (COLS - 1) as f32 };
            let x = x_min + (x_max - x_min) * (0.10 + 0.80 * tx);
            let mut best: Option<(f32, Vec3, Vec3)> = None;
            for &(_, p, n, _) in &candidates {
                let d = (p.x - x).hypot(p.y - y);
                let score = d - 0.35 * p.z;
                if best.map(|(s, _, _)| score < s).unwrap_or(true) {
                    best = Some((score, p, n));
                }
            }
            let (_, p, n) = best?;
            surface.push((p, n.normalize_or(Vec3::Z)));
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
                // Inward along -normal from the skin.
                let rest = p + n * 0.004 - n * DEPTH[l as usize];
                let (attach_stiffness, attach_damping) = match (l, border, second) {
                    // Deep layer is the bone-backed volume; keep it attached.
                    (2, true, _) => (320.0, 22.0),
                    (2, _, _) => (220.0, 18.0),
                    // Mid: some attach, still able to shear sideways.
                    (1, true, _) => (90.0, 14.0),
                    (1, _, _) => (28.0, 10.0),
                    // Surface: stiff border so the patch cannot slide off,
                    // soft interior so the probe can dent and the ring can bulge.
                    (0, true, _) => (180.0, 16.0),
                    (0, _, true) => (36.0, 10.0),
                    (0, _, _) => (8.0, 6.0),
                    _ => (20.0, 10.0),
                };
                let body_anchor_local = body.rest_world.inverse().transform_point(rest);
                particles.push(SoftParticleDef {
                    rest_world: rest,
                    mass: if l == 0 { 0.010 } else { 0.008 },
                    radius: if l == 0 { 0.011 } else { 0.009 },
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
                // In-layer structural + shear.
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
                // Through-thickness and thickness shear.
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
                // Deep corners first, surface second, so the hex volume is
                // positive when the surface sits outward of the bone.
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

    // Visual verts follow the *surface* layer only, with a fade at the edge.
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
        let w = weight_on(&mesh.joints[i], &mesh.weights[i], thigh_joint);
        if w < 0.25 || p.x < 0.0 || !(0.44..=0.86).contains(&p.y) || p.z < 0.0 {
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
            (1.0 - ((dist - 0.010) / 0.038).clamp(0.0, 1.0)) * ((w - 0.25) / 0.55).clamp(0.0, 1.0);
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
    if vertices.is_empty() {
        return None;
    }

    let centre = idx(ROWS / 2, COLS / 2, 0);
    let aim = particles[centre].rest_world;
    // Probe just off the surface: radii 0.011 + 0.028 plus a 3 mm gap.
    let probe_rest = aim + Vec3::new(0.0, 0.0, 0.042);
    let press_dir = Vec3::new(0.0, 0.0, -1.0);

    Some(SoftRegionDef {
        name: "mpfb2-front-thigh-l".into(),
        attach_body: "thigh_l".into(),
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
        probe_radius: 0.028,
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

/// 6-tet split of a hex, all positive volume on a regular cube (sum = a³).
const HEX_TETS: [[usize; 4]; 6] = [
    [0, 1, 3, 7],
    [0, 1, 7, 5],
    [0, 2, 6, 7],
    [0, 2, 7, 3],
    [0, 4, 5, 7],
    [0, 4, 7, 6],
];

fn tet_volume(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> f32 {
    (b - a).dot((c - a).cross(d - a)) / 6.0
}

pub(crate) fn hex_volume(p: &[Vec3]) -> f32 {
    HEX_TETS
        .iter()
        .map(|t| tet_volume(p[t[0]], p[t[1]], p[t[2]], p[t[3]]))
        .sum()
}

/// Volume-restoring forces on lattice particles. Applied as Rapier `add_force`
/// on the existing bodies — not a separate XPBD/FEM solver.
pub fn volume_forces(region: &SoftRegionDef, positions: &[Vec3]) -> Vec<Vec3> {
    let mut forces = vec![Vec3::ZERO; region.particles.len()];
    if region.volume_stiffness <= 0.0 || positions.len() < region.particles.len() {
        return forces;
    }
    let k = region.volume_stiffness;
    for (cell, &v0) in region.volume_cells.iter().zip(region.volume_rest.iter()) {
        let pts = [
            positions[cell[0]],
            positions[cell[1]],
            positions[cell[2]],
            positions[cell[3]],
            positions[cell[4]],
            positions[cell[5]],
            positions[cell[6]],
            positions[cell[7]],
        ];
        let v = hex_volume(&pts);
        let err = v0 - v;
        if err.abs() < 1e-12 {
            continue;
        }
        for tet in &HEX_TETS {
            let a = pts[tet[0]];
            let b = pts[tet[1]];
            let c = pts[tet[2]];
            let d = pts[tet[3]];
            // V = 1/6 (b-a)·((c-a)×(d-a))
            let gb = (c - a).cross(d - a) / 6.0;
            let gc = (d - a).cross(b - a) / 6.0;
            let gd = (b - a).cross(c - a) / 6.0;
            let ga = -(gb + gc + gd);
            let grads = [ga, gb, gc, gd];
            for k_i in 0..4 {
                let pi = cell[tet[k_i]];
                forces[pi] += grads[k_i] * (k * err);
            }
        }
    }
    const MAX_FORCE: f32 = 12.0;
    for f in &mut forces {
        let len = f.length();
        if len > MAX_FORCE {
            *f *= MAX_FORCE / len;
        }
    }
    forces
}

/// Poisson-like bulge: when the contact patch is indented toward the bone,
/// push the surrounding annulus outward (and slightly radially) in the
/// host-body frame. Forces are applied only outside the probe radius so
/// they cannot fight the dent itself.
pub fn poisson_bulge_forces(
    region: &SoftRegionDef,
    positions: &[Vec3],
    body_now: Transform3,
) -> Vec<Vec3> {
    let mut forces = vec![Vec3::ZERO; region.particles.len()];
    if region.bulge_stiffness <= 0.0 || positions.len() < region.particles.len() {
        return forces;
    }
    if region.rows < 3 || region.cols < 3 {
        return forces;
    }
    let inv = body_now.inverse();
    let r0 = region.rows / 2;
    let c0 = region.cols / 2;
    let inward_of = |i: usize| -> f32 {
        let rest_l = region.particles[i].body_anchor_local;
        let now_l = inv.transform_point(positions[i]);
        let outward = rest_l.normalize_or(Vec3::Z);
        (rest_l - now_l).dot(outward)
    };
    // Contact-patch indent vs the surrounding annulus. A uniform sag (gravity
    // or a rigid rotation of the thigh) must not inflate the patch.
    let mut patch_indent = 0.0f32;
    for dr in -1_i32..=1 {
        for dc in -1_i32..=1 {
            let r = r0 as i32 + dr;
            let c = c0 as i32 + dc;
            if r < 0 || c < 0 || (r as u32) >= region.rows || (c as u32) >= region.cols {
                continue;
            }
            let i = region.index(r as u32, c as u32, 0);
            patch_indent = patch_indent.max(inward_of(i));
        }
    }
    let mut ring_sum = 0.0f32;
    let mut ring_n = 0.0f32;
    for i in region.surface_ring_indices() {
        ring_sum += inward_of(i);
        ring_n += 1.0;
    }
    let ring_mean = if ring_n > 0.0 { ring_sum / ring_n } else { 0.0 };
    // Subtract only a still-inward ring so a uniform sag cancels, but a
    // raised bulge cannot feed back into a larger drive (runaway inflation).
    let indent = (patch_indent - ring_mean.max(0.0)).clamp(0.0, 0.05);
    if indent < 0.006 {
        return forces;
    }

    let i_c = region.surface_center_index();
    let rest_c = region.particles[i_c].body_anchor_local;
    let n_c = rest_c.normalize_or(Vec3::Z);
    let r_in = region.probe_radius + 0.004;
    let r_peak = region.probe_radius + 0.024;
    let r_out = region.probe_radius + 0.070;
    let k_n = region.bulge_stiffness;
    let k_r = region.bulge_stiffness * 0.35;

    for (p_i, p) in region.particles.iter().enumerate() {
        if p.layer > 1 {
            continue;
        }
        let rest_l = p.body_anchor_local;
        let delta = rest_l - rest_c;
        let radial = delta - n_c * delta.dot(n_c);
        let r = radial.length();
        if r < r_in || r > r_out {
            continue;
        }
        let window = if r <= r_peak {
            let t = ((r - r_in) / (r_peak - r_in).max(1e-4)).clamp(0.0, 1.0);
            0.5 - 0.5 * (std::f32::consts::PI * t).cos()
        } else {
            let t = ((r_out - r) / (r_out - r_peak).max(1e-4)).clamp(0.0, 1.0);
            0.5 - 0.5 * (std::f32::consts::PI * t).cos()
        };
        let layer_s = if p.layer == 0 { 1.0 } else { 0.55 };
        let outward = rest_l.normalize_or(n_c);
        let radial_hat = if r > 1e-5 { radial / r } else { Vec3::ZERO };
        let f_local = (outward * k_n + radial_hat * k_r) * indent * window * layer_s;
        forces[p_i] = body_now.rotation * f_local;
    }
    const MAX_FORCE: f32 = 12.0;
    for f in &mut forces {
        let len = f.length();
        if len > MAX_FORCE {
            *f *= MAX_FORCE / len;
        }
    }
    forces
}

fn weight_on(joints: &[u16; 4], weights: &[f32; 4], joint: u16) -> f32 {
    let mut w = 0.0;
    for k in 0..4 {
        if joints[k] == joint {
            w += weights[k];
        }
    }
    w
}

pub(crate) fn surface_grid_weights(
    surface: &[Vec3],
    rows: u32,
    cols: u32,
    p: Vec3,
) -> ([(u16, f32); 9], f32) {
    // 3×3 Gaussian on the surface grid around the nearest particle. This
    // follows the sim but softens the faceted rim of a coarse lattice.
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
        return ([(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0)], dist);
    }
    let r0 = (best as u32) / cols;
    let c0 = (best as u32) % cols;
    let mut spacing = 0.02f32;
    if c0 + 1 < cols {
        let j = (r0 * cols + c0 + 1) as usize;
        if j < surface.len() {
            spacing = (surface[best] - surface[j]).length();
        }
    } else if r0 + 1 < rows {
        let j = ((r0 + 1) * cols + c0) as usize;
        if j < surface.len() {
            spacing = (surface[best] - surface[j]).length();
        }
    }
    let sigma = (spacing * 0.85).max(1e-4);
    let two_s2 = 2.0 * sigma * sigma;
    let mut pairs = [(0u16, 0.0f32); 9];
    let mut sum = 0.0f32;
    let mut k = 0usize;
    for dr in -1_i32..=1 {
        for dc in -1_i32..=1 {
            let r = r0 as i32 + dr;
            let c = c0 as i32 + dc;
            if r >= 0 && c >= 0 && (r as u32) < rows && (c as u32) < cols {
                let i = (r as u32 * cols + c as u32) as usize;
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

/// Bind-pose vertex positions after the lattice has moved.
///
/// The GPU still skins these positions, so the deform is applied in bind
/// space: `v_bind' = S^{-1} * v_world_soft`, where `S` is the current skin
/// matrix. At rest, with the lattice at its rest locations, this is a no-op.
pub fn deform_bind_positions(
    region: &SoftRegionDef,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    particle_world: &[Vec3],
) -> Vec<Vec3> {
    let mut out = region.bind_positions.clone();
    if particle_world.len() != region.particles.len() {
        return out;
    }
    let joint_worlds = joint_world_matrices(region, skeleton, pose);
    let thigh_rest = attach_rest_rotation(region, skeleton);
    let thigh_now = attach_current_rotation(region, skeleton, pose);
    let residual_rot = thigh_now * thigh_rest.inverse();

    for bind in &region.vertices {
        let i = bind.vertex as usize;
        if i >= out.len() {
            continue;
        }
        let mut soft = bind.residual;
        soft = residual_rot * soft;
        for &(li, lw) in &bind.lattice {
            if lw == 0.0 {
                continue;
            }
            if let Some(p) = particle_world.get(li as usize) {
                soft += *p * lw;
            }
        }
        let skinned_bind = skin_matrix(bind, &joint_worlds, &region.inverse_binds)
            .transform_point3(bind.bind_position);
        let world = skinned_bind.lerp(soft, bind.blend.clamp(0.0, 1.0));
        let sm = skin_matrix(bind, &joint_worlds, &region.inverse_binds);
        if sm.determinant().abs() > 1e-8 {
            out[i] = sm.inverse().transform_point3(world);
        }
    }
    out
}

fn joint_world_matrices(
    region: &SoftRegionDef,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
) -> Vec<Mat4> {
    region
        .joint_names
        .iter()
        .map(|name| {
            skeleton
                .find_by_name(name)
                .and_then(|b| pose.worlds.get(b.id.index()).copied())
                .map(|t| t.to_mat4())
                .unwrap_or(Mat4::IDENTITY)
        })
        .collect()
}

fn skin_matrix(bind: &SoftVertexBind, joint_worlds: &[Mat4], inverse_binds: &[Mat4]) -> Mat4 {
    let mut s = Mat4::ZERO;
    let mut wsum = 0.0;
    for k in 0..4 {
        let w = bind.weights[k];
        if w.abs() < 1e-8 {
            continue;
        }
        let j = bind.joints[k] as usize;
        let Some(&jw) = joint_worlds.get(j) else {
            continue;
        };
        let ib = inverse_binds.get(j).copied().unwrap_or(Mat4::IDENTITY);
        s += (jw * ib) * w;
        wsum += w;
    }
    if wsum < 1e-6 {
        Mat4::IDENTITY
    } else {
        s
    }
}

fn attach_rest_rotation(region: &SoftRegionDef, skeleton: &Skeleton) -> Quat {
    skeleton
        .find_by_name(&region.attach_body)
        .and_then(|b| skeleton.rest_world().get(b.id.index()).copied())
        .map(|t| t.rotation)
        .unwrap_or(Quat::IDENTITY)
}

fn attach_current_rotation(region: &SoftRegionDef, skeleton: &Skeleton, pose: &SkeletonPose) -> Quat {
    skeleton
        .find_by_name(&region.attach_body)
        .and_then(|b| pose.worlds.get(b.id.index()).copied())
        .map(|t| t.rotation)
        .unwrap_or(Quat::IDENTITY)
}

/// World-space visual positions (skinned + soft) for a set of bound vertices.
/// Used by tests and reports; the renderer writes bind-space positions instead.
pub fn deform_world_positions(
    region: &SoftRegionDef,
    skeleton: &Skeleton,
    pose: &SkeletonPose,
    particle_world: &[Vec3],
) -> Vec<(u32, Vec3)> {
    let bind = deform_bind_positions(region, skeleton, pose, particle_world);
    let joint_worlds = joint_world_matrices(region, skeleton, pose);
    region
        .vertices
        .iter()
        .map(|v| {
            let p = bind[v.vertex as usize];
            let w = skin_matrix(v, &joint_worlds, &region.inverse_binds).transform_point3(p);
            (v.vertex, w)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Transform3;

    #[test]
    fn rest_deform_is_identity_on_a_synthetic_patch() {
        // One bone at the origin, a 2x2 lattice, one vertex at the centroid.
        let rest = [
            Vec3::new(-0.05, 0.0, 0.0),
            Vec3::new(0.05, 0.0, 0.0),
            Vec3::new(-0.05, 0.1, 0.0),
            Vec3::new(0.05, 0.1, 0.0),
        ];
        let centroid = rest.iter().copied().sum::<Vec3>() / 4.0;
        let particles: Vec<SoftParticleDef> = rest
            .iter()
            .map(|&p| SoftParticleDef {
                rest_world: p,
                mass: 0.02,
                radius: 0.01,
                attach_stiffness: 100.0,
                attach_damping: 10.0,
                body_anchor_local: p,
                layer: 0,
            })
            .collect();
        let region = SoftRegionDef {
            name: "test".into(),
            attach_body: "thigh_l".into(),
            mesh_name: "base".into(),
            rows: 2,
            cols: 2,
            particles,
            springs: vec![],
            vertices: vec![SoftVertexBind {
                vertex: 0,
                bind_position: centroid,
                joints: [0, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
                lattice: [
                    (0, 0.25),
                    (1, 0.25),
                    (2, 0.25),
                    (3, 0.25),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                ],
                residual: Vec3::ZERO,
                blend: 1.0,
            }],
            bind_positions: vec![centroid],
            inverse_binds: vec![Mat4::IDENTITY],
            joint_names: vec!["thigh_l".into()],
            probe_radius: 0.03,
            probe_rest: centroid + Vec3::Z * 0.1,
            press_dir: -Vec3::Z,
            layers: 1,
            volume_cells: vec![],
            volume_rest: vec![],
            volume_stiffness: 1.6e6,
            bulge_stiffness: 0.0,
        collide_with_body: false,
        self_collision: false,
        skull_proxy_radius: 0.0,
        skull_proxy_local: Vec3::ZERO,
        };
        // Pose = rest, particles = rest → bind position unchanged.
        // Build a tiny skeleton with one bone named thigh_l.
        let skeleton = Skeleton::default();
        // If default skeleton has no bones, deform uses IDENTITY worlds and still works.
        let pose = if skeleton.bones.is_empty() {
            SkeletonPose {
                locals: vec![Transform3::IDENTITY],
                worlds: vec![Transform3::IDENTITY],
            }
        } else {
            SkeletonPose::rest(&skeleton)
        };
        let _ = skeleton;
        let out = deform_bind_positions(&region, &Skeleton::default(), &pose, &rest);
        let err = (out[0] - centroid).length();
        assert!(err < 1e-4, "rest deform must be a no-op, err={err}");
    }

    #[test]
    fn hex_volume_of_a_unit_cube_is_one() {
        let p = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
        ];
        let v = hex_volume(&p);
        assert!((v - 1.0).abs() < 1e-5, "unit cube volume {v}");
    }

    #[test]
    fn volume_force_bulges_neighbours_when_one_corner_is_pushed_in() {
        // One hex: 2x2x2. Push the (0,0,surface) corner inward; the other
        // surface corners should be pushed outward ( +Z ) by the volume term.
        let mut pts = vec![
            Vec3::new(0.0, 0.0, 0.03),
            Vec3::new(0.04, 0.0, 0.03),
            Vec3::new(0.0, 0.04, 0.03),
            Vec3::new(0.04, 0.04, 0.03),
            Vec3::new(0.0, 0.0, 0.00),
            Vec3::new(0.04, 0.0, 0.00),
            Vec3::new(0.0, 0.04, 0.00),
            Vec3::new(0.04, 0.04, 0.00),
        ];
        let rest = hex_volume(&pts);
        let mut particles = Vec::new();
        for &p in &pts {
            particles.push(SoftParticleDef {
                rest_world: p,
                mass: 0.01,
                radius: 0.005,
                attach_stiffness: 10.0,
                attach_damping: 5.0,
                body_anchor_local: p,
                layer: if p.z > 0.015 { 0 } else { 1 },
            });
        }
        let region = SoftRegionDef {
            name: "hex".into(),
            attach_body: "thigh_l".into(),
            mesh_name: "base".into(),
            rows: 2,
            cols: 2,
            layers: 2,
            particles,
            springs: vec![],
            vertices: vec![],
            bind_positions: vec![],
            inverse_binds: vec![],
            joint_names: vec![],
            probe_radius: 0.02,
            probe_rest: Vec3::Z,
            press_dir: -Vec3::Z,
            volume_cells: vec![[0, 1, 2, 3, 4, 5, 6, 7]],
            volume_rest: vec![rest],
            volume_stiffness: 1.6e6,
            bulge_stiffness: 0.0,
        collide_with_body: false,
        self_collision: false,
        skull_proxy_radius: 0.0,
        skull_proxy_local: Vec3::ZERO,
        };
        pts[0].z -= 0.012; // push one surface corner in
        let f = volume_forces(&region, &pts);
        // Neighbour surface corners 1 and 2 should get a +Z (outward) force.
        assert!(f[1].z > 0.0, "neighbour 1 should bulge out, fz={}", f[1].z);
        assert!(f[2].z > 0.0, "neighbour 2 should bulge out, fz={}", f[2].z);
        // The pushed corner should be pushed back out too.
        assert!(f[0].z > 0.0, "compressed corner should be restored, fz={}", f[0].z);
    }
    #[test]
    fn poisson_bulge_raises_the_ring_not_the_contact_patch() {
        // 5x5 surface, centre pushed in. The force on the annulus should
        // point +Z (outward); the contact patch itself is not pushed.
        let rows = 5u32;
        let cols = 5u32;
        let mut particles = Vec::new();
        let mut positions = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let x = (c as f32 - 2.0) * 0.02;
                let y = (r as f32 - 2.0) * 0.02;
                let rest = Vec3::new(x, y, 0.03);
                particles.push(SoftParticleDef {
                    rest_world: rest,
                    mass: 0.01,
                    radius: 0.005,
                    attach_stiffness: 8.0,
                    attach_damping: 5.0,
                    body_anchor_local: rest,
                    layer: 0,
                });
                let mut now = rest;
                // Indent the centre and its 4-neighbours (the contact patch).
                if (r as i32 - 2).abs() <= 1 && (c as i32 - 2).abs() <= 1 {
                    now.z -= 0.025;
                }
                positions.push(now);
            }
        }
        let region = SoftRegionDef {
            name: "grid".into(),
            attach_body: "thigh_l".into(),
            mesh_name: "base".into(),
            rows,
            cols,
            layers: 1,
            particles,
            springs: vec![],
            vertices: vec![],
            bind_positions: vec![],
            inverse_binds: vec![],
            joint_names: vec![],
            probe_radius: 0.028,
            probe_rest: Vec3::Z,
            press_dir: -Vec3::Z,
            volume_cells: vec![],
            volume_rest: vec![],
            volume_stiffness: 0.0,
            bulge_stiffness: 280.0,
        collide_with_body: false,
        self_collision: false,
        skull_proxy_radius: 0.0,
        skull_proxy_local: Vec3::ZERO,
        };
        let f = poisson_bulge_forces(&region, &positions, Transform3::IDENTITY);
        let center = region.surface_center_index();
        assert!(
            f[center].length() < 1e-5,
            "contact centre must not be pushed by the bulge term, f={}",
            f[center]
        );
        let mut max_out = 0.0f32;
        for &i in &region.surface_ring_indices() {
            max_out = max_out.max(f[i].z);
        }
        assert!(
            max_out > 1.0,
            "annulus should get a clear outward (+Z) force, max fz={max_out}"
        );
    }
}
