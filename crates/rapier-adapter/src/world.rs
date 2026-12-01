use std::collections::HashMap;

use character_core::math::{Quat, Vec3};
use character_core::physics::{ColliderShape, PhysicsDefinition};
use character_core::pose::{BodyState, PoseBuffer};
use character_controller::ControlOutput;
use rapier3d::prelude::*;

use crate::convert::{iso_from_transform, point, transform_from_iso, vec_to_glam};
use crate::simulation::GrabCommand;

const GROUP_GROUND: Group = Group::GROUP_1;
const GROUP_BODY: Group = Group::GROUP_2;
const GROUP_SOFT: Group = Group::GROUP_3;
const GROUP_PROBE: Group = Group::GROUP_4;
const GROUP_CLOTH: Group = Group::GROUP_5;
const GROUP_PROP: Group = Group::GROUP_6;

fn unit_frame_from_axis(origin: character_core::math::Vec3, axis: character_core::math::Vec3) -> character_core::math::Transform3 {
    use character_core::math::{Quat, Transform3, Vec3};
    let x = axis.normalize_or(Vec3::X);
    let tmp = if x.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let z = x.cross(tmp).normalize_or(Vec3::Z);
    let y = z.cross(x).normalize_or(Vec3::Y);
    let rotation = Quat::from_mat3(&glam::Mat3::from_cols(x, y, z));
    Transform3::from_translation_rotation(origin, rotation)
}


pub struct SimWorld {
    pub pipeline: PhysicsPipeline,
    pub gravity: Vector<f32>,
    pub integration: IntegrationParameters,
    pub islands: IslandManager,
    pub broad_phase: DefaultBroadPhase,
    pub narrow_phase: NarrowPhase,
    pub bodies: RigidBodySet,
    pub colliders: ColliderSet,
    pub impulse_joints: ImpulseJointSet,
    pub multibody_joints: MultibodyJointSet,
    pub ccd_solver: CCDSolver,
    pub query_pipeline: QueryPipeline,
    pub body_handles: HashMap<String, RigidBodyHandle>,
    /// Main rigid collision proxy for each body (not later soft/skull add-ons).
    pub body_colliders: HashMap<String, ColliderHandle>,
    /// Rigid scene props. Kept out of `body_handles` so character snapshots stay unchanged.
    pub prop_handles: HashMap<String, RigidBodyHandle>,
    pub solver_iterations: usize,
    _ground: RigidBodyHandle,
    grab_kinematic: Option<RigidBodyHandle>,
    grab_joint: Option<ImpulseJointHandle>,
    grab_body: Option<String>,
    pub soft_particles: Vec<RigidBodyHandle>,
    pub soft_attach_joints: Vec<ImpulseJointHandle>,
    pub probe: Option<RigidBodyHandle>,
    /// Extra constraint passes that apply only when a soft region is attached.
    /// The world step stays at the definition's 120 Hz; this is not a world-Hz bump.
    pub soft_substeps: u32,
    /// Head body whose main capsule must stay out of GROUP_CLOTH when a skull
    /// proxy is present. enable_cloth_collisions must not undo that.
    skull_host: Option<RigidBodyHandle>,
    skull_proxy_colliders: Vec<ColliderHandle>,
    /// Inclusive start index of each attached region's particles in soft_particles.
    soft_region_offsets: Vec<usize>,
}

impl SimWorld {
    pub fn from_definition(def: &PhysicsDefinition) -> Self {
        let mut integration = IntegrationParameters::default();
        integration.dt = 1.0 / def.timestep_hz.max(1) as f32;
        // Prefer a slightly stronger solver for a many-joint ragdoll.
        let solver_iterations = set_solver_iterations(&mut integration, 8);

        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        let mut impulse_joints = ImpulseJointSet::new();
        let mut body_handles = HashMap::new();
        let mut body_colliders = HashMap::new();

        let ground_half = 0.05;
        let ground = bodies.insert(
            RigidBodyBuilder::fixed()
                .translation(vector![0.0, def.ground_y - ground_half, 0.0])
                .build(),
        );
        colliders.insert_with_parent(
            ColliderBuilder::cuboid(8.0, ground_half, 8.0)
                .friction(0.95)
                .restitution(0.0)
                .collision_groups(InteractionGroups::new(GROUP_GROUND, GROUP_BODY | GROUP_PROP)),
            ground,
            &mut bodies,
        );

        for body_def in &def.bodies {
            let rb = RigidBodyBuilder::dynamic()
                .position(iso_from_transform(&body_def.rest_world))
                .linear_damping(body_def.linear_damping)
                .angular_damping(body_def.angular_damping)
                .can_sleep(false)
                .build();
            let handle = bodies.insert(rb);

            let mut collider = match body_def.collider.shape {
                ColliderShape::Capsule {
                    half_height,
                    radius,
                } => ColliderBuilder::capsule_y(half_height, radius),
                ColliderShape::Box { half_extents } => {
                    ColliderBuilder::cuboid(half_extents.x, half_extents.y, half_extents.z)
                }
                ColliderShape::Sphere { radius } => ColliderBuilder::ball(radius),
            };
            collider = collider
                .position(iso_from_transform(&body_def.collider.local))
                .mass(body_def.mass.max(0.05))
                .friction(0.7)
                .restitution(0.0)
                // Bodies collide with the ground and with Stage 4 props, not
                // with each other. Character self-collision stays deferred.
                .collision_groups(InteractionGroups::new(GROUP_BODY, GROUP_GROUND | GROUP_PROP));
            let ch = colliders.insert_with_parent(collider, handle, &mut bodies);
            body_colliders.insert(body_def.name.clone(), ch);
            if let Some(extra) = additional_torso_inertia(&body_def.name, body_def.mass) {
                // Bone-length capsules under-represent the trunk's rotational
                // inertia, which made I_self-scaled PD too weak to hold the
                // neck and spine. Extra principal inertia only — mass and CoM
                // stay unchanged so gravity compensation still cancels mg.
                if let Some(rb) = bodies.get_mut(handle) {
                    rb.set_additional_mass_properties(
                        MassProperties::new(point![0.0, 0.0, 0.0], 0.0, vector![extra, extra, extra]),
                        false,
                    );
                    rb.recompute_mass_properties_from_colliders(&colliders);
                }
            }
            body_handles.insert(body_def.name.clone(), handle);
        }

        for joint_def in &def.joints {
            let Some(&parent) = body_handles.get(&joint_def.parent_body) else {
                continue;
            };
            let Some(&child) = body_handles.get(&joint_def.child_body) else {
                continue;
            };
            let a1 = point(joint_def.parent_anchor.translation);
            let a2 = point(joint_def.child_anchor.translation);
            match &joint_def.kind {
                character_core::JointKind::Fixed => {
                    impulse_joints.insert(
                        parent,
                        child,
                        FixedJointBuilder::new().local_anchor1(a1).local_anchor2(a2),
                        true,
                    );
                }
                character_core::JointKind::Spherical => {
                    impulse_joints.insert(
                        parent,
                        child,
                        SphericalJointBuilder::new()
                            .local_anchor1(a1)
                            .local_anchor2(a2),
                        true,
                    );
                }
                character_core::JointKind::Revolute {
                    axis_parent,
                    axis_child: _,
                } => {
                    // Build one world-space joint frame and express it in both body
                    // spaces so the rest pose is exactly the zero-angle configuration.
                    let parent_def = def
                        .body(&joint_def.parent_body)
                        .expect("parent body def");
                    let child_def = def.body(&joint_def.child_body).expect("child body def");
                    let world_axis = parent_def
                        .rest_world
                        .rotation
                        .mul_vec3(*axis_parent)
                        .normalize_or(character_core::math::Vec3::X);
                    let world_origin = child_def.rest_world.translation;
                    let world_frame = unit_frame_from_axis(world_origin, world_axis);
                    let f1 = parent_def.rest_world.inverse().mul_transform(world_frame);
                    let f2 = child_def.rest_world.inverse().mul_transform(world_frame);
                    let mut builder = GenericJointBuilder::new(JointAxesMask::LOCKED_REVOLUTE_AXES)
                        .local_frame1(iso_from_transform(&f1))
                        .local_frame2(iso_from_transform(&f2));
                    if let Some(lim) = &joint_def.limits {
                        builder = builder.limits(JointAxis::AngX, [lim.min, lim.max]);
                    }
                    impulse_joints.insert(parent, child, builder, true);
                }
            }
        }

        Self {
            pipeline: PhysicsPipeline::new(),
            gravity: vector![def.gravity.x, def.gravity.y, def.gravity.z],
            integration,
            islands: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            bodies,
            colliders,
            impulse_joints,
            multibody_joints: MultibodyJointSet::new(),
            ccd_solver: CCDSolver::new(),
            query_pipeline: QueryPipeline::new(),
            body_handles,
            body_colliders,
            prop_handles: HashMap::new(),
            solver_iterations,
            _ground: ground,
            grab_kinematic: None,
            grab_joint: None,
            grab_body: None,
            soft_particles: Vec::new(),
            soft_attach_joints: Vec::new(),
            probe: None,
            soft_substeps: 0,
            skull_host: None,
            skull_proxy_colliders: Vec::new(),
            soft_region_offsets: Vec::new(),
        }
    }


    /// Instantiate a Bevy-free [`character_core::RigidProp`] as a Rapier rigid
    /// body. The prop is not entered into `body_handles`, so character pose
    /// snapshots and PD wrenches stay bit-identical to sessions without props.
    pub fn spawn_prop(&mut self, prop: &character_core::RigidProp) {
        if let Some(h) = self.prop_handles.remove(&prop.name) {
            self.bodies.remove(
                h,
                &mut self.islands,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                true,
            );
        }
        let mut builder = match prop.motion {
            character_core::PropMotion::Kinematic => RigidBodyBuilder::kinematic_position_based(),
            character_core::PropMotion::Dynamic => RigidBodyBuilder::dynamic(),
        };
        builder = builder
            .position(iso_from_transform(&prop.pose))
            .linear_damping(prop.linear_damping)
            .angular_damping(prop.angular_damping)
            .can_sleep(false)
            .ccd_enabled(true);
        let handle = self.bodies.insert(builder.build());
        let mut collider = match prop.shape {
            character_core::PropShape::Box { half_extents } => {
                ColliderBuilder::cuboid(half_extents.x, half_extents.y, half_extents.z)
            }
            character_core::PropShape::Cylinder {
                half_height,
                radius,
            } => ColliderBuilder::cylinder(half_height, radius),
            character_core::PropShape::Sphere { radius } => ColliderBuilder::ball(radius),
        };
        collider = collider
            .mass(prop.mass.max(0.05))
            .friction(prop.friction.clamp(0.0, 2.0))
            .restitution(0.02)
            .collision_groups(InteractionGroups::new(
                GROUP_PROP,
                GROUP_BODY | GROUP_GROUND,
            ));
        self.colliders.insert_with_parent(collider, handle, &mut self.bodies);
        self.prop_handles.insert(prop.name.clone(), handle);
    }

    pub fn prop_snapshot(&self) -> Vec<character_core::PropState> {
        let mut out = Vec::new();
        for (name, handle) in &self.prop_handles {
            let Some(rb) = self.bodies.get(*handle) else {
                continue;
            };
            let (translation, rotation) = transform_from_iso(rb.position());
            out.push(character_core::PropState {
                name: name.clone(),
                translation,
                rotation,
                linvel: vec_to_glam(*rb.linvel()),
                angvel: vec_to_glam(*rb.angvel()),
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn prop_pose(&self, name: &str) -> Option<(Vec3, Quat)> {
        let h = self.prop_handles.get(name)?;
        let rb = self.bodies.get(*h)?;
        Some(transform_from_iso(rb.position()))
    }

    pub fn snapshot(&self) -> PoseBuffer {
        let mut bodies = Vec::new();
        for (name, handle) in &self.body_handles {
            let Some(rb) = self.bodies.get(*handle) else {
                continue;
            };
            let (translation, rotation) = transform_from_iso(rb.position());
            bodies.push(BodyState {
                name: name.clone(),
                translation,
                rotation,
                linvel: vec_to_glam(*rb.linvel()),
                angvel: vec_to_glam(*rb.angvel()),
            });
        }
        bodies.sort_by(|a, b| a.name.cmp(&b.name));
        PoseBuffer { bodies }
    }

    pub fn apply_wrenches(&mut self, output: &ControlOutput) {
        // Rapier 0.26 treats user forces/torques as persistent; reset every step.
        for handle in self.body_handles.values() {
            if let Some(rb) = self.bodies.get_mut(*handle) {
                rb.reset_forces(false);
                rb.reset_torques(false);
            }
        }
        for jt in &output.joint_torques {
            if let Some(&h) = self.body_handles.get(&jt.child_body) {
                if let Some(rb) = self.bodies.get_mut(h) {
                    rb.add_torque(vector![jt.torque_world.x, jt.torque_world.y, jt.torque_world.z], true);
                }
            }
            if let Some(&h) = self.body_handles.get(&jt.parent_body) {
                if let Some(rb) = self.bodies.get_mut(h) {
                    rb.add_torque(
                        vector![-jt.torque_world.x, -jt.torque_world.y, -jt.torque_world.z],
                        true,
                    );
                }
            }
        }
        for w in &output.body_wrenches {
            if let Some(&h) = self.body_handles.get(&w.body) {
                if let Some(rb) = self.bodies.get_mut(h) {
                    rb.add_force(vector![w.force_world.x, w.force_world.y, w.force_world.z], true);
                    rb.add_torque(
                        vector![w.torque_world.x, w.torque_world.y, w.torque_world.z],
                        true,
                    );
                }
            }
        }
    }

    /// Update the grab constraint. The grabbed body is never teleported.
    pub fn set_grab(&mut self, grab: Option<&GrabCommand>) {
        match grab {
            None => self.clear_grab(),
            Some(cmd) => {
                if self.grab_body.as_deref() != Some(cmd.body.as_str()) {
                    self.clear_grab();
                    let Some(&wrist) = self.body_handles.get(&cmd.body) else {
                        return;
                    };
                    let kin = self.bodies.insert(
                        RigidBodyBuilder::kinematic_position_based()
                            .translation(vector![
                                cmd.target_world.x,
                                cmd.target_world.y,
                                cmd.target_world.z
                            ])
                            .build(),
                    );
                    let joint = SpringJointBuilder::new(0.0, cmd.stiffness, cmd.damping)
                        .local_anchor1(point(Vec3::ZERO))
                        .local_anchor2(point(cmd.local_anchor));
                    let jh = self.impulse_joints.insert(kin, wrist, joint, true);
                    self.grab_kinematic = Some(kin);
                    self.grab_joint = Some(jh);
                    self.grab_body = Some(cmd.body.clone());
                }
                if let Some(h) = self.grab_kinematic {
                    if let Some(rb) = self.bodies.get_mut(h) {
                        // Move only the kinematic target. The wrist follows through the spring.
                        rb.set_next_kinematic_translation(vector![
                            cmd.target_world.x,
                            cmd.target_world.y,
                            cmd.target_world.z
                        ]);
                    }
                }
            }
        }
    }

    fn clear_grab(&mut self) {
        if let Some(jh) = self.grab_joint.take() {
            self.impulse_joints.remove(jh, true);
        }
        if let Some(h) = self.grab_kinematic.take() {
            self.bodies.remove(
                h,
                &mut self.islands,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                true,
            );
        }
        self.grab_body = None;
    }

    pub fn step(&mut self) {
        self.pipeline.step(
            &self.gravity,
            &self.integration,
            &mut self.islands,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.ccd_solver,
            Some(&mut self.query_pipeline),
            &(),
            &(),
        );
    }


    /// Resize / reposition each body's main collider from an updated
    /// [`PhysicsDefinition`]. Mass is kept so a wider torso does not get
    /// heavier mid-stance. Gravity and stance are unchanged.
    pub fn apply_collision_proxies(&mut self, def: &PhysicsDefinition) {
        for body_def in &def.bodies {
            let Some(&ch) = self.body_colliders.get(&body_def.name) else {
                continue;
            };
            let Some(&bh) = self.body_handles.get(&body_def.name) else {
                continue;
            };
            let kept_mass = self.bodies.get(bh).map(|rb| rb.mass()).unwrap_or(body_def.mass);
            if let Some(col) = self.colliders.get_mut(ch) {
                match body_def.collider.shape {
                    ColliderShape::Capsule {
                        half_height,
                        radius,
                    } => col.set_shape(SharedShape::capsule_y(half_height, radius)),
                    ColliderShape::Box { half_extents } => {
                        col.set_shape(SharedShape::cuboid(
                            half_extents.x,
                            half_extents.y,
                            half_extents.z,
                        ));
                    }
                    ColliderShape::Sphere { radius } => {
                        col.set_shape(SharedShape::ball(radius))
                    }
                }
                col.set_position_wrt_parent(iso_from_transform(&body_def.collider.local));
                col.set_mass(body_def.mass.max(0.05));
            }
            if let Some(extra) = additional_torso_inertia(&body_def.name, body_def.mass) {
                if let Some(rb) = self.bodies.get_mut(bh) {
                    rb.set_additional_mass_properties(
                        MassProperties::new(point![0.0, 0.0, 0.0], 0.0, vector![extra, extra, extra]),
                        false,
                    );
                }
            }
            if let Some(rb) = self.bodies.get_mut(bh) {
                rb.recompute_mass_properties_from_colliders(&self.colliders);
                let current = rb.mass().max(1e-4);
                if (current - kept_mass).abs() > 1e-4 && current > 0.0 {
                    // Scale density so mass stays put after the shape change.
                    let scale = kept_mass / current;
                    if let Some(col) = self.colliders.get_mut(ch) {
                        let density = col.density() * scale;
                        col.set_density(density);
                    }
                    rb.recompute_mass_properties_from_colliders(&self.colliders);
                }
                let _ = kept_mass;
            }
        }
    }

    pub fn dt(&self) -> f32 {
        self.integration.dt
    }

    pub fn body_mean_inertias(&self) -> HashMap<String, f32> {
        let mut map = HashMap::new();
        for (name, handle) in &self.body_handles {
            if let Some(rb) = self.bodies.get(*handle) {
                let i = rb.mass_properties().local_mprops.principal_inertia();
                let mean = (i.x + i.y + i.z) / 3.0;
                map.insert(name.clone(), mean.max(1e-5));
            }
        }
        map
    }

    /// Articulated inertia at each body: self inertia plus child subtrees
    /// (`I + m * r^2`). Shoulder PD must account for the arm it swings.
    #[allow(dead_code)]
    pub fn body_effective_inertias(&self, def: &PhysicsDefinition) -> HashMap<String, f32> {
        let self_i = self.body_mean_inertias();
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        for j in &def.joints {
            children
                .entry(j.parent_body.clone())
                .or_default()
                .push(j.child_body.clone());
        }
        let masses: HashMap<String, f32> = def
            .bodies
            .iter()
            .map(|b| (b.name.clone(), b.mass))
            .collect();
        let rests: HashMap<String, character_core::math::Vec3> = def
            .bodies
            .iter()
            .map(|b| (b.name.clone(), b.rest_world.translation))
            .collect();

        fn rec(
            name: &str,
            children: &HashMap<String, Vec<String>>,
            self_i: &HashMap<String, f32>,
            masses: &HashMap<String, f32>,
            rests: &HashMap<String, character_core::math::Vec3>,
        ) -> (f32, f32) {
            let mut inertia = self_i.get(name).copied().unwrap_or(1e-4);
            let mut mass = masses.get(name).copied().unwrap_or(1.0);
            if let Some(chs) = children.get(name) {
                for child in chs {
                    let (ci, cm) = rec(child, children, self_i, masses, rests);
                    let d = rests
                        .get(name)
                        .zip(rests.get(child))
                        .map(|(a, b)| (*a - *b).length())
                        .unwrap_or(0.1);
                    inertia += ci + cm * d * d;
                    mass += cm;
                }
            }
            (inertia, mass)
        }

        let mut out = HashMap::new();
        for b in &def.bodies {
            let (tree, _) = rec(&b.name, &children, &self_i, &masses, &rests);
            let local = self_i.get(&b.name).copied().unwrap_or(1e-4);
            // Blend so a shoulder can swing its arm, but not whip it across the body.
            let blended = local + 0.4 * (tree - local).max(0.0);
            out.insert(b.name.clone(), blended.max(1e-4));
        }
        out
    }

    pub fn body_pose(&self, name: &str) -> Option<(Vec3, Quat)> {
        let h = self.body_handles.get(name)?;
        let rb = self.bodies.get(*h)?;
        Some(transform_from_iso(rb.position()))
    }


    fn enable_cloth_collisions(&mut self) {
        // Ground and body proxies also see GROUP_CLOTH. Body-vs-body stays off.
        if let Some(rb) = self.bodies.get(self._ground) {
            let cols: Vec<_> = rb.colliders().iter().copied().collect();
            for c in cols {
                if let Some(col) = self.colliders.get_mut(c) {
                    col.set_collision_groups(InteractionGroups::new(
                        GROUP_GROUND,
                        GROUP_BODY | GROUP_CLOTH | GROUP_PROP,
                    ));
                }
            }
        }
        let handles: Vec<_> = self.body_handles.values().copied().collect();
        for h in handles {
            let skip_host = self.skull_host == Some(h);
            let Some(rb) = self.bodies.get(h) else {
                continue;
            };
            let cols: Vec<_> = rb.colliders().iter().copied().collect();
            for c in cols {
                if skip_host || self.skull_proxy_colliders.contains(&c) {
                    continue;
                }
                if let Some(col) = self.colliders.get_mut(c) {
                    col.set_collision_groups(InteractionGroups::new(
                        GROUP_BODY,
                        GROUP_GROUND | GROUP_CLOTH | GROUP_PROP,
                    ));
                }
            }
        }
    }

    /// Drop the current kinematic probe, if any, and insert a new one.
    /// Used when several regions attach so leftover probe bodies do not linger.
    pub fn replace_probe(&mut self, rest: character_core::math::Vec3, radius: f32) {
        if let Some(h) = self.probe.take() {
            self.bodies.remove(
                h,
                &mut self.islands,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                true,
            );
        }
        let probe = self.bodies.insert(
            RigidBodyBuilder::kinematic_position_based()
                .translation(vector![rest.x, rest.y, rest.z])
                .ccd_enabled(true)
                .build(),
        );
        self.colliders.insert_with_parent(
            ColliderBuilder::ball(radius)
                .friction(0.85)
                .restitution(0.0)
                .collision_groups(InteractionGroups::new(
                    GROUP_PROBE,
                    GROUP_SOFT | GROUP_CLOTH,
                )),
            probe,
            &mut self.bodies,
        );
        self.probe = Some(probe);
    }


    /// Remove every attached soft/cloth lattice and the kinematic probe.
    /// Rigid skeleton bodies, joints, and collision proxies are left in place.
    pub fn clear_soft_regions(&mut self) {
        if let Some(h) = self.probe.take() {
            self.bodies.remove(
                h,
                &mut self.islands,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                true,
            );
        }
        for h in self.soft_particles.drain(..) {
            self.bodies.remove(
                h,
                &mut self.islands,
                &mut self.colliders,
                &mut self.impulse_joints,
                &mut self.multibody_joints,
                true,
            );
        }
        self.soft_attach_joints.clear();
        self.soft_region_offsets.clear();
        for c in self.skull_proxy_colliders.drain(..) {
            self.colliders.remove(
                c,
                &mut self.islands,
                &mut self.bodies,
                true,
            );
        }
        self.skull_host = None;
        self.soft_substeps = 0;
    }

    /// Attach a local soft-tissue lattice to an existing body proxy.
    /// Particles are dynamic Rapier balls with spring joints; they are not
    /// entered into `body_handles`, so the rigid skeleton snapshot is unchanged.
    /// Particles spawn at authored `rest_world` so the accepted p002-soft-r3
    /// / soft_thigh first-attach path stays bit-identical.
    pub fn attach_soft_region(&mut self, region: &character_core::SoftRegionDef) {
        self.attach_soft_region_inner(region, false);
    }

    /// Like [`attach_soft_region`], but particles spawn in the current
    /// attach-body frame so a mid-session lattice replace sits on the
    /// standing thigh instead of snapping to bind rest.
    pub fn attach_soft_region_at_current_pose(&mut self, region: &character_core::SoftRegionDef) {
        self.attach_soft_region_inner(region, true);
    }

    fn attach_soft_region_inner(
        &mut self,
        region: &character_core::SoftRegionDef,
        at_current_pose: bool,
    ) {
        use character_core::math::Vec3 as GVec3;
        let Some(&host) = self.body_handles.get(&region.attach_body) else {
            return;
        };
        let base = self.soft_particles.len();
        self.soft_region_offsets.push(base);
        let host_now = if at_current_pose {
            self.bodies.get(host).map(|rb| {
                let (tr, rot) = crate::convert::transform_from_iso(rb.position());
                character_core::math::Transform3::from_translation_rotation(tr, rot)
            })
        } else {
            None
        };
        for p in &region.particles {
            let spawn = host_now
                .map(|tf| tf.transform_point(p.body_anchor_local))
                .unwrap_or(p.rest_world);
            let mut rb = RigidBodyBuilder::dynamic()
                .translation(vector![spawn.x, spawn.y, spawn.z])
                .linear_damping(if region.collide_with_body { 4.5 } else { 6.0 })
                .angular_damping(8.0)
                .lock_rotations()
                .can_sleep(false)
                .gravity_scale(1.0);
            if region.collide_with_body && p.layer != 0 {
                rb = rb.ccd_enabled(true);
            }
            let rb = rb.build();
            let handle = self.bodies.insert(rb);
            // Soft tissue: only the surface layer collides with the probe.
            // Cloth: hanging rings collide with body proxies, the ground,
            // the probe, and optionally other cloth particles; the waist
            // ring stays non-colliding so attach springs are not fighting
            // a hip capsule.
            let groups = if region.collide_with_body {
                if p.layer == 0 {
                    InteractionGroups::none()
                } else {
                    let mut filter = GROUP_BODY | GROUP_GROUND | GROUP_PROBE;
                    if region.self_collision {
                        filter |= GROUP_CLOTH;
                    }
                    InteractionGroups::new(GROUP_CLOTH | GROUP_SOFT, filter)
                }
            } else if p.layer == 0 {
                InteractionGroups::new(GROUP_SOFT, GROUP_PROBE)
            } else {
                InteractionGroups::none()
            };
            self.colliders.insert_with_parent(
                ColliderBuilder::ball(p.radius)
                    .mass(p.mass.max(0.005))
                    .friction(0.4)
                    .restitution(0.0)
                    .collision_groups(groups),
                handle,
                &mut self.bodies,
            );
            // Spring to the host body at the rest local anchor. Stiffer on the
            // border, weaker in the centre, so a press dents locally.
            // Rapier SpringJoint: rest length must be > 0 or the coupled
            // linear motor degenerates into a weld (no local dent).
            // Hanging cloth particles skip this joint (stiffness 0).
            if p.attach_stiffness > 0.0 {
                let joint = SpringJointBuilder::new(0.002, p.attach_stiffness, p.attach_damping)
                    .local_anchor1(point(p.body_anchor_local))
                    .local_anchor2(point(GVec3::ZERO))
                    .contacts_enabled(false);
                let jh = self.impulse_joints.insert(host, handle, joint, true);
                self.soft_attach_joints.push(jh);
            }
            self.soft_particles.push(handle);
        }
        for s in &region.springs {
            let Some(&a) = self.soft_particles.get(base + s.a) else { continue };
            let Some(&b) = self.soft_particles.get(base + s.b) else { continue };
            let joint = SpringJointBuilder::new(s.rest_length, s.stiffness, s.damping)
                .local_anchor1(point(GVec3::ZERO))
                .local_anchor2(point(GVec3::ZERO))
                .contacts_enabled(false);
            self.impulse_joints.insert(a, b, joint, true);
        }
        self.replace_probe(region.probe_rest, region.probe_radius);
        // Keep the 120 Hz world step; a few more solver iterations help the
        // spring lattice without raising world frequency. Logged separately
        // as soft_substeps=1 (no extra time integration). Cloth uses the
        // same counter (cloth_substeps in the desktop report).
        self.soft_substeps = 1;
        set_solver_iterations(&mut self.integration, 16);
        self.solver_iterations = 16;
        if region.collide_with_body {
            self.enable_cloth_collisions();
        }
        // Hair: keep the ragdoll head capsule for body/ground contact, but
        // hang particles off a slightly smaller skull ball so they are not
        // born inside that capsule. Thigh/skirt leave skull_proxy_radius at 0.
        if region.collide_with_body && region.skull_proxy_radius > 0.0 {
            if let Some(&host) = self.body_handles.get(&region.attach_body) {
                let cols: Vec<_> = self
                    .bodies
                    .get(host)
                    .map(|rb| rb.colliders().iter().copied().collect())
                    .unwrap_or_default();
                for c in cols {
                    if let Some(col) = self.colliders.get_mut(c) {
                        col.set_collision_groups(InteractionGroups::new(
                            GROUP_BODY,
                            GROUP_GROUND,
                        ));
                    }
                }
                let local = region.skull_proxy_local;
                let proxy = self.colliders.insert_with_parent(
                    ColliderBuilder::ball(region.skull_proxy_radius)
                        .translation(vector![local.x, local.y, local.z])
                        .friction(0.35)
                        .restitution(0.0)
                        .collision_groups(InteractionGroups::new(GROUP_BODY, GROUP_CLOTH)),
                    host,
                    &mut self.bodies,
                );
                self.skull_host = Some(host);
                self.skull_proxy_colliders.push(proxy);
            }
        }
        // Plant the feet more firmly under a probe load. Not a lock: the
        // body still falls when stance/motors are switched off. Cloth
        // sessions leave the default foot friction alone.
        if region.collide_with_body {
            return;
        }
        for name in ["foot_l", "foot_r"] {
            let Some(&h) = self.body_handles.get(name) else {
                continue;
            };
            let Some(rb) = self.bodies.get(h) else {
                continue;
            };
            let cols: Vec<_> = rb.colliders().iter().copied().collect();
            for c in cols {
                if let Some(col) = self.colliders.get_mut(c) {
                    col.set_friction(1.25);
                }
            }
        }
    }

    /// Volume-restoring forces on the lattice, applied as Rapier `add_force`.
    /// This is not a second solver: the bodies, contacts, and springs stay Rapier.
    pub fn apply_soft_volume_forces(&mut self, region: &character_core::SoftRegionDef) {
        self.apply_soft_volume_forces_many(std::slice::from_ref(region));
    }

    /// Volume/bulge forces for one or more attached lattices. Each region's
    /// forces are computed from its own particle slice. Not a second solver.
    pub fn apply_soft_volume_forces_many(&mut self, regions: &[character_core::SoftRegionDef]) {
        for &h in &self.soft_particles {
            if let Some(rb) = self.bodies.get_mut(h) {
                rb.reset_forces(false);
            }
        }
        let pos = self.soft_positions();
        const MAX_FORCE: f32 = 12.0;
        let mut off = 0usize;
        for region in regions {
            let n = region.particles.len();
            if off + n > pos.len() || off + n > self.soft_particles.len() {
                break;
            }
            let slice = &pos[off..off + n];
            let mut forces = character_core::volume_forces(region, slice);
            if let Some(&host) = self.body_handles.get(&region.attach_body) {
                if let Some(rb) = self.bodies.get(host) {
                    let (tr, rot) = crate::convert::transform_from_iso(rb.position());
                    let body_now =
                        character_core::math::Transform3::from_translation_rotation(tr, rot);
                    let bulge = character_core::poisson_bulge_forces(region, slice, body_now);
                    for (a, b) in forces.iter_mut().zip(bulge.iter()) {
                        *a += *b;
                    }
                }
            }
            for (i, f) in forces.iter().enumerate() {
                let mut f = *f;
                let len = f.length();
                if len > MAX_FORCE {
                    f *= MAX_FORCE / len;
                }
                if let Some(rb) = self.bodies.get_mut(self.soft_particles[off + i]) {
                    rb.add_force(vector![f.x, f.y, f.z], true);
                }
            }
            off += n;
        }
    }

    /// Move only the kinematic probe. Soft particles are never teleported.
    pub fn set_probe_translation(&mut self, target: Option<character_core::math::Vec3>) {
        let Some(h) = self.probe else { return };
        let Some(rb) = self.bodies.get_mut(h) else { return };
        if let Some(t) = target {
            rb.set_next_kinematic_translation(vector![t.x, t.y, t.z]);
        }
    }

        pub fn soft_positions(&self) -> Vec<character_core::math::Vec3> {
        self.soft_particles
            .iter()
            .filter_map(|h| {
                let rb = self.bodies.get(*h)?;
                let (t, _) = transform_from_iso(rb.position());
                Some(t)
            })
            .collect()
    }

    pub fn probe_translation(&self) -> Option<character_core::math::Vec3> {
        let h = self.probe?;
        let rb = self.bodies.get(h)?;
        Some(transform_from_iso(rb.position()).0)
    }

}

fn set_solver_iterations(integration: &mut IntegrationParameters, iterations: usize) -> usize {
    let n = std::num::NonZeroUsize::new(iterations.max(1)).expect("solver iterations");
    integration.num_solver_iterations = n;
    n.get()
}

/// Characteristic half-widths so short capsules still have enough rotational
/// inertia for I_self-scaled PD. Torso values are the accepted hold fix.
/// Limb values let the same motors raise an authored arm wave; mass and CoM
/// stay unchanged so gravity compensation still cancels mg.
fn additional_torso_inertia(name: &str, mass: f32) -> Option<f32> {
    let half = match name {
        "pelvis" => 0.12,
        "spine_01" | "spine_02" | "spine_03" => 0.14,
        "neck_01" => 0.13,
        "head" => 0.10,
        "clavicle_l" | "clavicle_r" => 0.16,
        "upperarm_l" | "upperarm_r" => 0.20,
        "lowerarm_l" | "lowerarm_r" => 0.20,
        "hand_l" | "hand_r" => 0.08,
        _ => return None,
    };
    Some(mass * half * half)
}
