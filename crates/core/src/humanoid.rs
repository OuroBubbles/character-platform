//! Explicit humanoid bone-role mapping.
//!
//! Physics bodies, the joint-space controller, and look-ahead use canonical
//! role names (`pelvis`, `upperarm_l`, `hand_l`, …). Source skeletons keep
//! their original bone names so skinning can still match glTF node `Name`s.
//! Roles are resolved from, in order:
//!   1. a VRM 0.x / 1.0 `humanoid.humanBones` table (node index → role)
//!   2. well-known bone name aliases (MPFB2, UniVRM/VRoid `J_Bip_*`, CloudRig/Rain `DEF-*`, Rocketbox `Bip01 *`, …)
//!
//! Do not assume a Vita (or other) rig already uses MPFB2 names.

use std::collections::HashMap;

use crate::skeleton::{BoneId, Skeleton};

/// Canonical physics / controller role names, in the same order as the
/// generated humanoid rigid bodies.
pub const HUMANOID_ROLES: &[&str] = &[
    "pelvis",
    "spine_01",
    "spine_02",
    "spine_03",
    "neck_01",
    "head",
    "clavicle_l",
    "upperarm_l",
    "lowerarm_l",
    "hand_l",
    "clavicle_r",
    "upperarm_r",
    "lowerarm_r",
    "hand_r",
    "thigh_l",
    "calf_l",
    "foot_l",
    "thigh_r",
    "calf_r",
    "foot_r",
];

/// Parent → child role used to size capsules (avoids picking a skirt/helper).
pub const HUMANOID_CHAIN: &[(&str, &str)] = &[
    ("pelvis", "spine_01"),
    ("spine_01", "spine_02"),
    ("spine_02", "spine_03"),
    ("spine_03", "neck_01"),
    ("neck_01", "head"),
    ("clavicle_l", "upperarm_l"),
    ("upperarm_l", "lowerarm_l"),
    ("lowerarm_l", "hand_l"),
    ("clavicle_r", "upperarm_r"),
    ("upperarm_r", "lowerarm_r"),
    ("lowerarm_r", "hand_r"),
    ("thigh_l", "calf_l"),
    ("calf_l", "foot_l"),
    ("thigh_r", "calf_r"),
    ("calf_r", "foot_r"),
];

/// VRM humanoid bone name → canonical role.
pub const VRM_ROLE_TO_CANONICAL: &[(&str, &str)] = &[
    ("hips", "pelvis"),
    ("spine", "spine_01"),
    ("chest", "spine_02"),
    ("upperChest", "spine_03"),
    ("neck", "neck_01"),
    ("head", "head"),
    ("leftShoulder", "clavicle_l"),
    ("leftUpperArm", "upperarm_l"),
    ("leftLowerArm", "lowerarm_l"),
    ("leftHand", "hand_l"),
    ("rightShoulder", "clavicle_r"),
    ("rightUpperArm", "upperarm_r"),
    ("rightLowerArm", "lowerarm_r"),
    ("rightHand", "hand_r"),
    ("leftUpperLeg", "thigh_l"),
    ("leftLowerLeg", "calf_l"),
    ("leftFoot", "foot_l"),
    ("rightUpperLeg", "thigh_r"),
    ("rightLowerLeg", "calf_r"),
    ("rightFoot", "foot_r"),
];

/// Source bone name → canonical role. Exact canonical names come first so
/// MPFB2 keeps a 1:1 mapping. UniVRM / VRoid `J_Bip_*` names are listed
/// so a VRM file can still be mapped if extras are missing.
pub const BONE_NAME_TO_ROLE: &[(&str, &str)] = &[
    // MPFB2 / canonical
    ("pelvis", "pelvis"),
    ("spine_01", "spine_01"),
    ("spine_02", "spine_02"),
    ("spine_03", "spine_03"),
    ("neck_01", "neck_01"),
    ("head", "head"),
    ("clavicle_l", "clavicle_l"),
    ("upperarm_l", "upperarm_l"),
    ("lowerarm_l", "lowerarm_l"),
    ("hand_l", "hand_l"),
    ("clavicle_r", "clavicle_r"),
    ("upperarm_r", "upperarm_r"),
    ("lowerarm_r", "lowerarm_r"),
    ("hand_r", "hand_r"),
    ("thigh_l", "thigh_l"),
    ("calf_l", "calf_l"),
    ("foot_l", "foot_l"),
    ("thigh_r", "thigh_r"),
    ("calf_r", "calf_r"),
    ("foot_r", "foot_r"),
    // UniVRM / VRoid
    ("J_Bip_C_Hips", "pelvis"),
    ("J_Bip_C_Spine", "spine_01"),
    ("J_Bip_C_Chest", "spine_02"),
    ("J_Bip_C_UpperChest", "spine_03"),
    ("J_Bip_C_Neck", "neck_01"),
    ("J_Bip_C_Head", "head"),
    ("J_Bip_L_Shoulder", "clavicle_l"),
    ("J_Bip_L_UpperArm", "upperarm_l"),
    ("J_Bip_L_LowerArm", "lowerarm_l"),
    ("J_Bip_L_Hand", "hand_l"),
    ("J_Bip_R_Shoulder", "clavicle_r"),
    ("J_Bip_R_UpperArm", "upperarm_r"),
    ("J_Bip_R_LowerArm", "lowerarm_r"),
    ("J_Bip_R_Hand", "hand_r"),
    ("J_Bip_L_UpperLeg", "thigh_l"),
    ("J_Bip_L_LowerLeg", "calf_l"),
    ("J_Bip_L_Foot", "foot_l"),
    ("J_Bip_R_UpperLeg", "thigh_r"),
    ("J_Bip_R_LowerLeg", "calf_r"),
    ("J_Bip_R_Foot", "foot_r"),

    // Official CloudRig / Rain DEF bones (game deform skeleton).
    ("DEF-Pelvis", "pelvis"),
    ("DEF-Spine1", "spine_01"),
    ("DEF-Spine2", "spine_02"),
    ("DEF-Spine3", "spine_03"),
    ("DEF-Neck", "neck_01"),
    ("DEF-Head", "head"),
    ("DEF-Clavicle.L", "clavicle_l"),
    ("DEF-Upperarm1.L", "upperarm_l"),
    ("DEF-Forearm1.L", "lowerarm_l"),
    ("DEF-Hand.L", "hand_l"),
    ("DEF-Clavicle.R", "clavicle_r"),
    ("DEF-Upperarm1.R", "upperarm_r"),
    ("DEF-Forearm1.R", "lowerarm_r"),
    ("DEF-Hand.R", "hand_r"),
    ("DEF-Thigh1.L", "thigh_l"),
    ("DEF-Shin1.L", "calf_l"),
    ("DEF-Foot.L", "foot_l"),
    ("DEF-Thigh1.R", "thigh_r"),
    ("DEF-Shin1.R", "calf_r"),
    ("DEF-Foot.R", "foot_r"),

    // Official Microsoft Rocketbox Bip01 adult rig (spaces in the bone names).
    ("Bip01 Pelvis", "pelvis"),
    ("Bip01 Spine", "spine_01"),
    ("Bip01 Spine1", "spine_02"),
    ("Bip01 Spine2", "spine_03"),
    ("Bip01 Neck", "neck_01"),
    ("Bip01 Head", "head"),
    ("Bip01 L Clavicle", "clavicle_l"),
    ("Bip01 L UpperArm", "upperarm_l"),
    ("Bip01 L Forearm", "lowerarm_l"),
    ("Bip01 L Hand", "hand_l"),
    ("Bip01 R Clavicle", "clavicle_r"),
    ("Bip01 R UpperArm", "upperarm_r"),
    ("Bip01 R Forearm", "lowerarm_r"),
    ("Bip01 R Hand", "hand_r"),
    ("Bip01 L Thigh", "thigh_l"),
    ("Bip01 L Calf", "calf_l"),
    ("Bip01 L Foot", "foot_l"),
    ("Bip01 R Thigh", "thigh_r"),
    ("Bip01 R Calf", "calf_r"),
    ("Bip01 R Foot", "foot_r"),
    // VRM role names used as node names
    ("hips", "pelvis"),
    ("spine", "spine_01"),
    ("chest", "spine_02"),
    ("upperChest", "spine_03"),
    ("neck", "neck_01"),
    ("leftShoulder", "clavicle_l"),
    ("leftUpperArm", "upperarm_l"),
    ("leftLowerArm", "lowerarm_l"),
    ("leftHand", "hand_l"),
    ("rightShoulder", "clavicle_r"),
    ("rightUpperArm", "upperarm_r"),
    ("rightLowerArm", "lowerarm_r"),
    ("rightHand", "hand_r"),
    ("leftUpperLeg", "thigh_l"),
    ("leftLowerLeg", "calf_l"),
    ("leftFoot", "foot_l"),
    ("rightUpperLeg", "thigh_r"),
    ("rightLowerLeg", "calf_r"),
    ("rightFoot", "foot_r"),
];

/// A resolved role → bone-id table. Roles that are missing are simply absent;
/// physics generation skips them.
#[derive(Clone, Debug, Default)]
pub struct HumanoidMap {
    pub role_to_bone: HashMap<String, BoneId>,
}

impl HumanoidMap {
    pub fn get(&self, role: &str) -> Option<BoneId> {
        self.role_to_bone.get(role).copied()
    }

    pub fn has_core_bodies(&self) -> bool {
        self.get("pelvis").is_some() && self.get("hand_l").is_some() && self.get("thigh_l").is_some()
    }

    /// Map from well-known bone names already on the skeleton.
    pub fn from_skeleton_names(skeleton: &Skeleton) -> Self {
        let mut role_to_bone = HashMap::new();
        // First pass: exact canonical names win.
        for bone in &skeleton.bones {
            if HUMANOID_ROLES.iter().any(|r| *r == bone.name) {
                role_to_bone.insert(bone.name.clone(), bone.id);
            }
        }
        for bone in &skeleton.bones {
            if let Some(role) = role_for_bone_name(&bone.name) {
                role_to_bone.entry(role.to_string()).or_insert(bone.id);
            }
        }
        Self { role_to_bone }
    }

    /// Map from a VRM humanoid table: (VRM bone name, glTF node index), plus
    /// the importer's node-index → BoneId function.
    pub fn from_vrm_nodes(
        vrm_bones: &[(String, usize)],
        node_to_bone: &HashMap<usize, BoneId>,
    ) -> Self {
        let mut role_to_bone = HashMap::new();
        for (vrm_name, node) in vrm_bones {
            let Some(role) = vrm_role_to_canonical(vrm_name) else {
                continue;
            };
            let Some(&id) = node_to_bone.get(node) else {
                continue;
            };
            role_to_bone.insert(role.to_string(), id);
        }
        Self { role_to_bone }
    }
}

pub fn role_for_bone_name(name: &str) -> Option<&'static str> {
    BONE_NAME_TO_ROLE
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, r)| *r)
}

pub fn vrm_role_to_canonical(vrm: &str) -> Option<&'static str> {
    VRM_ROLE_TO_CANONICAL
        .iter()
        .find(|(n, _)| *n == vrm)
        .map(|(_, r)| *r)
}

/// Names that mean "the character scene has spawned" in a Bevy glTF load.
/// Includes both canonical roles and common source node names.
pub fn is_scene_ready_bone_name(name: &str) -> bool {
    matches!(
        name,
        "pelvis"
            | "hand_l"
            | "hips"
            | "J_Bip_C_Hips"
            | "J_Bip_L_Hand"
            | "mixamorig:Hips"
            | "mixamorig_Hips"
            | "DEF-Pelvis"
            | "DEF-Hand.L"
            | "Bip01"
            | "Bip01 Pelvis"
            | "Bip01 L Hand"
    )
}


/// A bone that can be named in the viewer adjuster (canonical role + source name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdjustableBone {
    /// Name accepted by [`crate::pose::SkeletonPose::rotate_bone_world`]
    /// (canonical role when one exists, otherwise the source bone name).
    pub name: String,
    pub source_name: String,
    pub id: BoneId,
}

/// Humanoid bones present on `skeleton`, in [`HUMANOID_ROLES`] order.
/// This is the core-side picker list: any of these names can be selected
/// and rotated. It is not limited to `upperarm_l`.
pub fn adjustable_bones(skeleton: &Skeleton) -> Vec<AdjustableBone> {
    let mut out = Vec::new();
    for role in HUMANOID_ROLES {
        if let Some(bone) = skeleton.find_by_name(role) {
            out.push(AdjustableBone {
                name: (*role).to_string(),
                source_name: bone.name.clone(),
                id: bone.id,
            });
        }
    }
    out
}

impl Skeleton {
    /// Indented hierarchy dump (source names, with role aliases when present).
    pub fn hierarchy_dump(&self) -> String {
        let mut role_of: HashMap<BoneId, String> = HashMap::new();
        for (role, id) in &self.aliases {
            role_of.insert(*id, role.clone());
        }
        // If a bone is itself named as a role, record that too.
        for bone in &self.bones {
            if HUMANOID_ROLES.iter().any(|r| *r == bone.name) {
                role_of.entry(bone.id).or_insert_with(|| bone.name.clone());
            }
        }
        fn depth(skel: &Skeleton, id: BoneId, seen: &mut Vec<BoneId>) -> usize {
            if seen.contains(&id) {
                return 0;
            }
            seen.push(id);
            match skel.bone(id).and_then(|b| b.parent) {
                None => 0,
                Some(p) => 1 + depth(skel, p, seen),
            }
        }
        let mut lines = Vec::new();
        for bone in &self.bones {
            let d = depth(self, bone.id, &mut Vec::new());
            let alias = role_of
                .get(&bone.id)
                .map(|r| format!("  [{r}]"))
                .unwrap_or_default();
            lines.push(format!("{:indent$}{}{}", "", bone.name, alias, indent = d * 2));
        }
        lines.join("\n")
    }
}

impl Skeleton {
    /// Install canonical role aliases without renaming source bones.
    pub fn apply_humanoid_aliases(&mut self, map: &HumanoidMap) {
        for (role, id) in &map.role_to_bone {
            if let Some(bone) = self.bones.get(id.index()) {
                if bone.name != *role {
                    self.aliases.insert(role.clone(), *id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Transform3;
    use crate::skeleton::Bone;

    #[test]
    fn unvrm_names_map_to_roles() {
        let skel = Skeleton {
            bones: vec![Bone {
                id: BoneId(0),
                name: "J_Bip_C_Hips".into(),
                parent: None,
                rest_local: Transform3::IDENTITY,
            }],
            ..Default::default()
        };
        let map = HumanoidMap::from_skeleton_names(&skel);
        assert_eq!(map.get("pelvis"), Some(BoneId(0)));
        assert!(map.get("hand_l").is_none());
    }

    #[test]
    fn adjustable_bones_lists_roles_not_just_one_arm() {
        let mut skel = Skeleton {
            bones: vec![
                Bone {
                    id: BoneId(0),
                    name: "J_Bip_C_Head".into(),
                    parent: None,
                    rest_local: Transform3::IDENTITY,
                },
                Bone {
                    id: BoneId(1),
                    name: "J_Bip_R_UpperArm".into(),
                    parent: None,
                    rest_local: Transform3::IDENTITY,
                },
            ],
            ..Default::default()
        };
        let mut map = HumanoidMap::default();
        map.role_to_bone.insert("head".into(), BoneId(0));
        map.role_to_bone.insert("upperarm_r".into(), BoneId(1));
        skel.apply_humanoid_aliases(&map);
        let names: Vec<_> = adjustable_bones(&skel).into_iter().map(|b| b.name).collect();
        assert!(names.contains(&"head".to_string()), "got {names:?}");
        assert!(names.contains(&"upperarm_r".to_string()), "got {names:?}");
        assert_eq!(names.iter().filter(|n| *n == "head").count(), 1);
        let dump = skel.hierarchy_dump();
        assert!(dump.contains("J_Bip_C_Head"));
        assert!(dump.contains("[head]"));
    }
}
