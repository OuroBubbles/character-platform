use character_core::math::{Quat, Transform3, Vec3};
use rapier3d::na::{Isometry3, Quaternion, Translation3, UnitQuaternion, Vector3};
use rapier3d::prelude::*;

#[allow(dead_code)]
pub fn vec3_to_na(v: Vec3) -> Vector3<f32> {
    Vector3::new(v.x, v.y, v.z)
}

#[allow(dead_code)]
pub fn na_to_vec3(v: Vector3<f32>) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub fn vec_to_glam(v: Vector<f32>) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub fn iso_from_transform(t: &Transform3) -> Isometry3<f32> {
    Isometry3::from_parts(
        Translation3::new(t.translation.x, t.translation.y, t.translation.z),
        unit_quat(t.rotation),
    )
}

pub fn unit_quat(q: Quat) -> UnitQuaternion<f32> {
    let q = q.normalize();
    UnitQuaternion::from_quaternion(Quaternion::new(q.w, q.x, q.y, q.z))
}

pub fn transform_from_iso(iso: &Isometry3<f32>) -> (Vec3, Quat) {
    let t = iso.translation.vector;
    let q = iso.rotation;
    (
        Vec3::new(t.x, t.y, t.z),
        Quat::from_xyzw(q.i, q.j, q.k, q.w),
    )
}

pub fn point(v: Vec3) -> Point<f32> {
    Point::new(v.x, v.y, v.z)
}
