//! Named official-shape sliders over real glTF morph targets. Bevy-free.
//!
//! Vertex deltas stay in the derived assets written by the external Blender /
//! MPFB2 pipeline (body-shapes and face-shapes). This crate only stores names
//! and weights. It does not invent morph data and does not apply a uniform
//! whole-body scale. Vita facial expressions (Blink / Joy, etc.) are filtered
//! out and are not presented as official body or head/face shapes.

use serde::{Deserialize, Serialize};

use crate::morph::{MorphCatalog, MorphController, MorphEntry};

/// Official body-shape keys produced by `blender/export_mpfb2_body_shapes.py`.
pub const KNOWN_BODY_SHAPE_IDS: &[&str] = &[
    "Weight",
    "Cupsize",
    "TorsoWidth",
    "Hips",
    "Stomach",
];

/// Official head/face modeling keys produced by `blender/export_mpfb2_face_shapes.py`.
/// Separate named morphs from official MPFB2 2.0.18 / CC0 MakeHuman targets;
/// not a baked combination, and not Vita facial expressions.
pub const KNOWN_FACE_SHAPE_IDS: &[&str] = &[
    "HeadTransUp",
    "HeadTransForward",
    "HeadScaleDepthIncr",
    "HeadScaleHorizIncr",
    "HeadScaleVertIncr",
];

/// True when `query` names an official body-shape target (not a facial expression
/// and not a head/face modeling target).
pub fn is_body_shape_name(query: &str) -> bool {
    official_shape_id(query, KNOWN_BODY_SHAPE_IDS, BODY_ALIASES).is_some()
}

/// True when `query` names an official head/face modeling target.
pub fn is_face_shape_name(query: &str) -> bool {
    official_shape_id(query, KNOWN_FACE_SHAPE_IDS, FACE_ALIASES).is_some()
}

/// True when `query` is an official MPFB2 body or head/face modeling target
/// (not a Vita expression such as Blink / Joy).
pub fn is_official_shape_name(query: &str) -> bool {
    is_body_shape_name(query) || is_face_shape_name(query)
}

const BODY_ALIASES: &[(&str, &str)] = &[
    ("torso-scale-horiz-incr", "TorsoWidth"),
    ("torso-scale-horiz", "TorsoWidth"),
    ("torso_width", "TorsoWidth"),
    ("torso-width", "TorsoWidth"),
    ("hip-scale-horiz-incr", "Hips"),
    ("hip-scale-horiz", "Hips"),
    ("stomach-tone-decr", "Stomach"),
    ("stomach-tone", "Stomach"),
    ("cup-size", "Cupsize"),
];

const FACE_ALIASES: &[(&str, &str)] = &[
    ("head-trans-up", "HeadTransUp"),
    ("head-trans-forward", "HeadTransForward"),
    ("head-scale-depth-incr", "HeadScaleDepthIncr"),
    ("head-scale-horiz-incr", "HeadScaleHorizIncr"),
    ("head-scale-vert-incr", "HeadScaleVertIncr"),
];

fn official_shape_id(
    query: &str,
    known: &[&'static str],
    aliases: &[(&str, &'static str)],
) -> Option<&'static str> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    if let Some(n) = known.iter().copied().find(|n| n.eq_ignore_ascii_case(q)) {
        return Some(n);
    }
    let lower = q.to_ascii_lowercase();
    for (stem, id) in aliases {
        if lower == *stem || lower.ends_with(stem) {
            return Some(*id);
        }
    }
    None
}

fn is_official_shape_entry(entry: &MorphEntry) -> bool {
    if is_official_shape_name(&entry.id) || is_official_shape_name(&entry.display_name) {
        return true;
    }
    entry.aliases.iter().any(|a| is_official_shape_name(a))
}

/// Map an official target stem or short name onto a known slider id
/// (body or official head/face modeling target).
pub fn canonical_body_shape_id(name: &str) -> Option<&'static str> {
    official_shape_id(name, KNOWN_BODY_SHAPE_IDS, BODY_ALIASES)
        .or_else(|| official_shape_id(name, KNOWN_FACE_SHAPE_IDS, FACE_ALIASES))
}

fn attach_known_aliases(entries: &mut [MorphEntry]) {
    for e in entries {
        let mut found = canonical_body_shape_id(&e.id);
        if found.is_none() {
            found = canonical_body_shape_id(&e.display_name);
        }
        if found.is_none() {
            found = e.aliases.iter().find_map(|a| canonical_body_shape_id(a));
        }
        if let Some(known) = found {
            if !e.aliases.iter().any(|a| a.eq_ignore_ascii_case(known)) && !e.id.eq_ignore_ascii_case(known) {
                e.aliases.push(known.to_string());
            }
        }
    }
}

/// In-window body-shape state. Used by live keys and official capture.
///
/// Wraps [`MorphController`] and keeps official MPFB2 body and head/face
/// modeling targets so Vita facial morphs (Blink / Joy, etc.) are not
/// presented as official shapes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodyShape {
    pub morphs: MorphController,
}

impl BodyShape {
    pub fn from_catalog(catalog: MorphCatalog) -> Result<Self, String> {
        let mut morphs = MorphController::from_catalog(catalog);
        morphs.entries.retain(is_official_shape_entry);
        attach_known_aliases(&mut morphs.entries);
        morphs.entries.sort_by_key(|e| {
            KNOWN_BODY_SHAPE_IDS
                .iter()
                .position(|n| e.matches(n))
                .or_else(|| {
                    KNOWN_FACE_SHAPE_IDS
                        .iter()
                        .position(|n| e.matches(n))
                        .map(|i| KNOWN_BODY_SHAPE_IDS.len() + i)
                })
                .unwrap_or(usize::MAX)
        });
        if morphs.entries.is_empty() {
            return Err(
                "no official body or head/face morph targets in catalog (need official shapekeys such as Weight, Cupsize, TorsoWidth, or HeadTransUp; this type does not invent morphs or use uniform scale)"
                    .into(),
            );
        }
        morphs.selected = 0;
        Ok(Self { morphs })
    }

    pub fn entries(&self) -> &[MorphEntry] {
        &self.morphs.entries
    }

    pub fn current(&self) -> Option<&MorphEntry> {
        self.morphs.current()
    }

    pub fn current_id(&self) -> &str {
        self.current().map(|e| e.id.as_str()).unwrap_or("?")
    }

    pub fn current_weight(&self) -> f32 {
        self.morphs.current_weight()
    }

    pub fn select(&mut self, query: &str) -> Result<&MorphEntry, String> {
        self.morphs.select(query)
    }

    pub fn cycle(&mut self, dir: i32) -> Option<&MorphEntry> {
        self.morphs.cycle(dir)
    }

    pub fn set_weight(&mut self, weight: f32) -> Result<&MorphEntry, String> {
        self.morphs.set_weight(weight)
    }

    pub fn set_named(&mut self, query: &str, weight: f32) -> Result<&MorphEntry, String> {
        self.morphs.set_named(query, weight)
    }

    pub fn add_weight(&mut self, delta: f32) -> Result<&MorphEntry, String> {
        self.morphs.add_weight(delta)
    }

    pub fn reset(&mut self) {
        self.morphs.reset();
    }

    pub fn weights(&self) -> &[f32] {
        &self.morphs.weights
    }

    pub fn nonzero(&self) -> Vec<(String, f32)> {
        let mut out = Vec::new();
        for t in &self.morphs.catalog.targets {
            if let Some(w) = self.morphs.weights.get(t.index) {
                if w.abs() > 1e-4 {
                    out.push((t.name.clone(), *w));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::morph::{MorphTargetDef, MorphKind};

    fn catalog_with(names: &[&str]) -> MorphCatalog {
        MorphCatalog {
            targets: names
                .iter()
                .enumerate()
                .map(|(index, name)| MorphTargetDef {
                    name: (*name).into(),
                    index,
                    mesh_name: "Human".into(),
                })
                .collect(),
            expressions: vec![],
        }
    }

    #[test]
    fn filters_to_official_body_shapes_and_sets_solo_weights() {
        let mut shape = BodyShape::from_catalog(catalog_with(&[
            "Weight",
            "Cupsize",
            "TorsoWidth",
            "Hips",
            "Stomach",
            "Fcl_ALL_Joy",
        ]))
        .unwrap();
        let ids: Vec<_> = shape.entries().iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["Weight", "Cupsize", "TorsoWidth", "Hips", "Stomach"]);
        assert!(shape.entries().iter().all(|e| e.kind == MorphKind::Target));
        shape.select("TorsoWidth").unwrap();
        shape.set_weight(1.0).unwrap();
        assert!((shape.current_weight() - 1.0).abs() < 1e-6);
        assert_eq!(shape.nonzero(), vec![("TorsoWidth".into(), 1.0)]);
        shape.set_named("Stomach", 0.5).unwrap();
        assert_eq!(shape.current_id(), "Stomach");
        assert!((shape.current_weight() - 0.5).abs() < 1e-6);
        assert_eq!(shape.nonzero().len(), 1, "set is solo");
        shape.reset();
        assert!(shape.weights().iter().all(|w| *w == 0.0));
        assert!(shape.cycle(1).is_some());
    }

    #[test]
    fn rejects_face_only_catalog() {
        let err = BodyShape::from_catalog(catalog_with(&["Fcl_EYE_Close", "Fcl_ALL_Joy"])).unwrap_err();
        assert!(
            err.contains("no official body or head/face") || err.contains("no body-shape"),
            "{err}"
        );
    }

    #[test]
    fn accepts_official_head_face_targets() {
        let mut shape = BodyShape::from_catalog(catalog_with(&[
            "HeadTransUp",
            "HeadTransForward",
            "HeadScaleDepthIncr",
            "HeadScaleHorizIncr",
            "HeadScaleVertIncr",
            "Fcl_ALL_Joy",
        ]))
        .unwrap();
        let ids: Vec<_> = shape.entries().iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "HeadTransUp",
                "HeadTransForward",
                "HeadScaleDepthIncr",
                "HeadScaleHorizIncr",
                "HeadScaleVertIncr",
            ]
        );
        shape.select("HeadTransUp").unwrap();
        shape.set_weight(1.0).unwrap();
        assert_eq!(shape.nonzero(), vec![("HeadTransUp".into(), 1.0)]);
        shape.set_named("HeadTransForward", 1.0).unwrap();
        assert_eq!(shape.current_id(), "HeadTransForward");
    }

    #[test]
    fn accepts_official_target_file_stem_alias() {
        let mut shape =
            BodyShape::from_catalog(catalog_with(&["torso-scale-horiz-incr"])).unwrap();
        shape.select("TorsoWidth").unwrap();
        assert!(shape.current().unwrap().matches("TorsoWidth"));
        shape.set_named("TorsoWidth", 1.0).unwrap();
        assert!((shape.current_weight() - 1.0).abs() < 1e-6);
    }
}
