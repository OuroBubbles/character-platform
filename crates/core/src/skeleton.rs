use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::math::{Mat4, Transform3, Vec3};

/// Stable index into [`Skeleton::bones`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BoneId(pub u32);

impl BoneId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bone {
    pub id: BoneId,
    pub name: String,
    pub parent: Option<BoneId>,
    /// Rest (bind) pose in the parent bone's space, or world if root.
    pub rest_local: Transform3,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Skeleton {
    pub bones: Vec<Bone>,
    /// Inverse bind matrices aligned with `bones`, if provided by the source.
    pub inverse_bind: Vec<Mat4>,
    /// Canonical humanoid role → bone id (e.g. `hand_l` → `J_Bip_L_Hand`).
    /// Source bone names are never renamed; this is only an extra lookup.
    #[serde(default)]
    pub aliases: HashMap<String, BoneId>,
}

impl Skeleton {
    pub fn bone(&self, id: BoneId) -> Option<&Bone> {
        self.bones.get(id.index())
    }

    pub fn find_by_name(&self, name: &str) -> Option<&Bone> {
        if let Some(b) = self.bones.iter().find(|b| b.name == name) {
            return Some(b);
        }
        self.aliases.get(name).and_then(|id| self.bone(*id))
    }

    pub fn children_of(&self, id: BoneId) -> impl Iterator<Item = &Bone> {
        self.bones.iter().filter(move |b| b.parent == Some(id))
    }

    pub fn rest_locals(&self) -> Vec<Transform3> {
        self.bones.iter().map(|b| b.rest_local).collect()
    }

    /// Compose local transforms into world (model-space) transforms.
    pub fn local_to_world(&self, locals: &[Transform3]) -> Vec<Transform3> {
        let n = self.bones.len();
        let mut world = vec![Transform3::IDENTITY; n];
        // Bones are not guaranteed to be in parent-first order, so iterate until settled.
        // For a typical 50-bone humanoid this is cheap and robust.
        for _ in 0..n {
            let mut changed = false;
            for (i, bone) in self.bones.iter().enumerate() {
                let local = locals.get(i).copied().unwrap_or(bone.rest_local);
                let next = match bone.parent {
                    None => local,
                    Some(p) => world[p.index()].mul_transform(local),
                };
                if world[i] != next {
                    world[i] = next;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        world
    }

    pub fn rest_world(&self) -> Vec<Transform3> {
        self.local_to_world(&self.rest_locals())
    }

    /// Convert world transforms back to parent-relative local transforms.
    pub fn world_to_local(&self, world: &[Transform3]) -> Vec<Transform3> {
        self.bones
            .iter()
            .enumerate()
            .map(|(i, bone)| {
                let w = world.get(i).copied().unwrap_or(bone.rest_local);
                match bone.parent {
                    None => w,
                    Some(p) => {
                        let pw = world.get(p.index()).copied().unwrap_or(Transform3::IDENTITY);
                        pw.inverse().mul_transform(w)
                    }
                }
            })
            .collect()
    }

    /// Primary "along the bone" child used for capsule length: first child that
    /// is not a twist/helper, otherwise the first child.
    pub fn primary_child(&self, id: BoneId) -> Option<&Bone> {
        let children: Vec<&Bone> = self.children_of(id).collect();
        if children.is_empty() {
            return None;
        }
        // Prefer a similarly named continuation (spine_02 after spine_01, calf after thigh).
        let name = &self.bones[id.index()].name;
        if let Some(found) = children.iter().find(|c| is_continuation(name, &c.name)) {
            return Some(found);
        }
        Some(children[0])
    }

    pub fn rest_length(&self, id: BoneId) -> f32 {
        let worlds = self.rest_world();
        let origin = worlds[id.index()].translation;
        if let Some(child) = self.primary_child(id) {
            return origin.distance(worlds[child.id.index()].translation);
        }
        0.0
    }

    pub fn rest_direction(&self, id: BoneId) -> Vec3 {
        let worlds = self.rest_world();
        let origin = worlds[id.index()].translation;
        if let Some(child) = self.primary_child(id) {
            let d = worlds[child.id.index()].translation - origin;
            if d.length_squared() > 1e-8 {
                return d.normalize();
            }
        }
        // Fall back to the bone's local +Y in world space (common DCC convention).
        worlds[id.index()].rotation * Vec3::Y
    }
}

fn is_continuation(parent: &str, child: &str) -> bool {
    if parent.ends_with("_l") && child.ends_with("_l") {
        return true;
    }
    if parent.ends_with("_r") && child.ends_with("_r") {
        return true;
    }
    let stem = parent.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
    child.starts_with(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> Skeleton {
        Skeleton {
            bones: vec![
                Bone {
                    id: BoneId(0),
                    name: "root".into(),
                    parent: None,
                    rest_local: Transform3::from_translation(Vec3::new(0.0, 1.0, 0.0)),
                },
                Bone {
                    id: BoneId(1),
                    name: "child".into(),
                    parent: Some(BoneId(0)),
                    rest_local: Transform3::from_translation(Vec3::new(0.0, 0.5, 0.0)),
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn world_roundtrip() {
        let skel = chain();
        let world = skel.rest_world();
        assert!((world[1].translation - Vec3::new(0.0, 1.5, 0.0)).length() < 1e-5);
        let local = skel.world_to_local(&world);
        assert!((local[1].translation - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-5);
    }
}
