//! Screen-space pointer grab.
//!
//! Press / drag / release are converted into [`GrabCommand`] values for the
//! existing spring-joint-to-kinematic-target path. This module never writes a
//! rigid-body pose; the simulation only moves the kinematic target with
//! `set_next_kinematic_translation`.

use character_core::math::Vec3;
use character_core::pose::PoseBuffer;
use glam::Vec2;

use crate::GrabCommand;

/// Bevy 0.16 `PerspectiveProjection` default vertical FOV (π/4 = 45°).
pub const DEFAULT_FOV_Y: f32 = std::f32::consts::FRAC_PI_4;
pub const DEFAULT_PICK_RADIUS: f32 = 0.12;
pub const DEFAULT_GRAB_STIFFNESS: f32 = 600.0;
pub const DEFAULT_GRAB_DAMPING: f32 = 40.0;

/// Prototype 001 preview camera, matching the still renderer.
pub const P001_CAMERA_EYE: Vec3 = Vec3::new(1.65, 1.25, 2.35);
pub const P001_LOOK_AT: Vec3 = Vec3::new(0.0, 0.95, 0.05);
pub const P001_VIEWPORT: Vec2 = Vec2::new(1280.0, 720.0);

/// Wrists considered for a pick, left first on a distance tie.
pub const WRIST_BODIES: &[&str] = &["hand_l", "hand_r"];

/// Pinhole camera used by both the Bevy window and the scripted pointer harness.
#[derive(Clone, Debug)]
pub struct ViewCamera {
    pub eye: Vec3,
    pub look_at: Vec3,
    pub up: Vec3,
    pub fov_y: f32,
}

impl ViewCamera {
    pub fn p001() -> Self {
        Self {
            eye: P001_CAMERA_EYE,
            look_at: P001_LOOK_AT,
            up: Vec3::Y,
            fov_y: DEFAULT_FOV_Y,
        }
    }

    pub fn forward(&self) -> Vec3 {
        (self.look_at - self.eye).normalize_or(Vec3::NEG_Z)
    }

    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = self.forward();
        let right = forward.cross(self.up).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        (forward, right, up)
    }

    /// Ray from the eye through a screen-space pixel (origin top-left, y down).
    pub fn ray(&self, screen: Vec2, viewport: Vec2) -> (Vec3, Vec3) {
        let (forward, right, up) = self.basis();
        let aspect = (viewport.x / viewport.y.max(1.0)).max(1e-4);
        let tan_half = (self.fov_y * 0.5).tan();
        let ndc_x = (2.0 * screen.x / viewport.x.max(1.0)) - 1.0;
        let ndc_y = 1.0 - (2.0 * screen.y / viewport.y.max(1.0));
        let dir = (forward + right * (ndc_x * tan_half * aspect) + up * (ndc_y * tan_half))
            .normalize_or(forward);
        (self.eye, dir)
    }

    /// Project a world point to screen pixels. `None` if behind the camera.
    pub fn project(&self, world: Vec3, viewport: Vec2) -> Option<Vec2> {
        let (forward, right, up) = self.basis();
        let rel = world - self.eye;
        let z = rel.dot(forward);
        if z <= 1e-4 {
            return None;
        }
        let aspect = (viewport.x / viewport.y.max(1.0)).max(1e-4);
        let tan_half = (self.fov_y * 0.5).tan();
        let x = rel.dot(right) / (z * tan_half * aspect);
        let y = rel.dot(up) / (z * tan_half);
        let sx = (x + 1.0) * 0.5 * viewport.x;
        let sy = (1.0 - y) * 0.5 * viewport.y;
        Some(Vec2::new(sx, sy))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerPhase {
    Press,
    Move,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub struct PointerEvent {
    pub phase: PointerPhase,
    pub screen: Vec2,
    pub viewport: Vec2,
}

#[derive(Clone, Debug)]
struct ActiveGrab {
    body: String,
    local_anchor: Vec3,
    plane_point: Vec3,
    plane_normal: Vec3,
    target: Vec3,
}

/// Pointer state machine used by the Bevy mouse system and by the stills harness.
#[derive(Clone, Debug)]
pub struct PointerGrab {
    pub pick_radius: f32,
    pub stiffness: f32,
    pub damping: f32,
    active: Option<ActiveGrab>,
}

impl Default for PointerGrab {
    fn default() -> Self {
        Self {
            pick_radius: DEFAULT_PICK_RADIUS,
            stiffness: DEFAULT_GRAB_STIFFNESS,
            damping: DEFAULT_GRAB_DAMPING,
            active: None,
        }
    }
}

impl PointerGrab {
    pub fn is_grabbing(&self) -> bool {
        self.active.is_some()
    }

    pub fn grabbed_body(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.body.as_str())
    }

    pub fn target(&self) -> Option<Vec3> {
        self.active.as_ref().map(|a| a.target)
    }

    /// Current command for the simulation (`None` = no joint).
    pub fn command(&self) -> Option<GrabCommand> {
        self.active.as_ref().map(|a| GrabCommand {
            body: a.body.clone(),
            local_anchor: a.local_anchor,
            target_world: a.target,
            stiffness: self.stiffness,
            damping: self.damping,
        })
    }

    /// Feed a press, drag, or release. Uses the same ray/plane math for a real
    /// mouse and for injected harness events.
    pub fn handle(
        &mut self,
        event: PointerEvent,
        camera: &ViewCamera,
        pose: &PoseBuffer,
    ) -> Option<GrabCommand> {
        match event.phase {
            PointerPhase::Press => self.press(event, camera, pose),
            PointerPhase::Move => self.drag(event, camera),
            PointerPhase::Release => {
                self.active = None;
                None
            }
        }
    }

    fn press(
        &mut self,
        event: PointerEvent,
        camera: &ViewCamera,
        pose: &PoseBuffer,
    ) -> Option<GrabCommand> {
        if self.active.is_some() {
            return self.command();
        }
        let (origin, dir) = camera.ray(event.screen, event.viewport);
        let mut best: Option<(f32, String, Vec3)> = None;
        for name in WRIST_BODIES {
            let Some(body) = pose.find(name) else {
                continue;
            };
            let Some(t) = ray_sphere(origin, dir, body.translation, self.pick_radius) else {
                continue;
            };
            let closer = best
                .as_ref()
                .map(|(bt, _, _)| t + 1e-4 < *bt)
                .unwrap_or(true);
            // Prefer the closer hit; on a near-tie keep the earlier body (hand_l).
            if closer {
                best = Some((t, (*name).to_string(), body.translation));
            }
        }
        let Some((_, body, hand)) = best else {
            return None;
        };
        let plane_normal = camera.forward();
        self.active = Some(ActiveGrab {
            body,
            // Same attachment as the scripted p001 grab: the wrist body origin.
            local_anchor: Vec3::ZERO,
            plane_point: hand,
            plane_normal,
            target: hand,
        });
        self.command()
    }

    fn drag(&mut self, event: PointerEvent, camera: &ViewCamera) -> Option<GrabCommand> {
        let Some(active) = self.active.as_mut() else {
            return None;
        };
        let (origin, dir) = camera.ray(event.screen, event.viewport);
        if let Some(hit) = ray_plane(origin, dir, active.plane_point, active.plane_normal) {
            active.target = hit;
        }
        self.command()
    }
}

fn ray_sphere(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let oc = origin - center;
    let a = dir.dot(dir);
    let b = 2.0 * oc.dot(dir);
    let c = oc.dot(oc) - radius * radius;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 || a.abs() < 1e-12 {
        return None;
    }
    let sqrt = disc.sqrt();
    let t0 = (-b - sqrt) / (2.0 * a);
    let t1 = (-b + sqrt) / (2.0 * a);
    if t0 >= 0.0 {
        Some(t0)
    } else if t1 >= 0.0 {
        Some(t1)
    } else {
        None
    }
}

fn ray_plane(origin: Vec3, dir: Vec3, point: Vec3, normal: Vec3) -> Option<Vec3> {
    let denom = dir.dot(normal);
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = (point - origin).dot(normal) / denom;
    if t <= 0.0 {
        return None;
    }
    Some(origin + dir * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use character_core::pose::BodyState;

    fn hand_pose(pos: Vec3) -> PoseBuffer {
        PoseBuffer {
            bodies: vec![BodyState {
                name: "hand_l".into(),
                translation: pos,
                rotation: character_core::math::Quat::IDENTITY,
                linvel: Vec3::ZERO,
                angvel: Vec3::ZERO,
            }],
        }
    }

    #[test]
    fn project_unproject_roundtrip_center() {
        let cam = ViewCamera::p001();
        let vp = P001_VIEWPORT;
        // A point along the look direction should project near the image center.
        let mid = cam.eye + cam.forward() * 2.0;
        let s = cam.project(mid, vp).unwrap();
        assert!(
            (s - vp * 0.5).length() < 2.0,
            "expected near center, got {s}"
        );
        let (o, d) = cam.ray(s, vp);
        let hit = o + d * 2.0;
        assert!((hit - mid).length() < 0.02, "roundtrip {hit} vs {mid}");
    }

    #[test]
    fn miss_does_not_start_a_grab() {
        let cam = ViewCamera::p001();
        let vp = P001_VIEWPORT;
        let pose = hand_pose(Vec3::new(0.4, 1.0, 0.2));
        let mut ptr = PointerGrab::default();
        let cmd = ptr.handle(
            PointerEvent {
                phase: PointerPhase::Press,
                screen: Vec2::new(10.0, 10.0),
                viewport: vp,
            },
            &cam,
            &pose,
        );
        assert!(cmd.is_none());
        assert!(!ptr.is_grabbing());
    }
}
