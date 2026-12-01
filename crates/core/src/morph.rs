//! Named morph / blend-shape weights. Bevy-free.
//!
//! Catalogs names and expression binds from the source glTF / VRM. Vertex
//! deltas stay in the asset file; this crate only stores names and weights.

use serde::{Deserialize, Serialize};

/// One glTF morph target on a named mesh.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MorphTargetDef {
    pub name: String,
    pub index: usize,
    pub mesh_name: String,
}

/// One VRM/glTF expression bind: a target index with a bind weight in 0..=1
/// (VRM `weight: 100` becomes 1.0).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphBind {
    pub mesh_name: String,
    pub target_index: usize,
    pub bind_weight: f32,
}

/// A named VRM blend-shape group / expression (Blink, Joy, A, …).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphExpression {
    pub name: String,
    #[serde(default)]
    pub preset: String,
    pub binds: Vec<MorphBind>,
}

/// Morph targets and expressions imported from a character file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MorphCatalog {
    pub targets: Vec<MorphTargetDef>,
    pub expressions: Vec<MorphExpression>,
}

impl MorphCatalog {
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty() && self.expressions.iter().all(|e| e.binds.is_empty())
    }

    pub fn weight_count(&self) -> usize {
        self.targets
            .iter()
            .map(|t| t.index + 1)
            .max()
            .or_else(|| {
                self.expressions
                    .iter()
                    .flat_map(|e| e.binds.iter().map(|b| b.target_index + 1))
                    .max()
            })
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MorphKind {
    Expression,
    Target,
}

/// A selectable named morph (expression or raw target).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MorphEntry {
    pub id: String,
    pub display_name: String,
    pub kind: MorphKind,
    pub index: usize,
    pub aliases: Vec<String>,
}

impl MorphEntry {
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return false;
        }
        let eq = |s: &str| s.eq_ignore_ascii_case(q);
        if eq(&self.id) || eq(&self.display_name) || self.aliases.iter().any(|a| eq(a)) {
            return true;
        }
        // Allow a short suffix: "EYE_Close" or "Joy" against a long Fcl_ name.
        self.aliases.iter().chain(std::iter::once(&self.id)).any(|a| {
            a.rsplit(['.', '_'])
                .next()
                .map(|s| s.eq_ignore_ascii_case(q))
                .unwrap_or(false)
        })
    }
}

/// In-window morph weight state. Used by live keys and official capture.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MorphController {
    pub catalog: MorphCatalog,
    pub entries: Vec<MorphEntry>,
    pub weights: Vec<f32>,
    pub selected: usize,
}

impl MorphController {
    pub fn from_catalog(catalog: MorphCatalog) -> Self {
        let n = catalog.weight_count();
        let entries = build_entries(&catalog);
        Self {
            weights: vec![0.0; n],
            catalog,
            entries,
            selected: 0,
        }
    }

    pub fn current(&self) -> Option<&MorphEntry> {
        self.entries.get(self.selected)
    }

    pub fn select(&mut self, query: &str) -> Result<&MorphEntry, String> {
        let i = self
            .entries
            .iter()
            .position(|e| e.matches(query))
            .ok_or_else(|| {
                format!(
                    "unknown morph '{query}' (have {})",
                    self.entries
                        .iter()
                        .map(|e| e.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        self.selected = i;
        Ok(&self.entries[i])
    }

    pub fn cycle(&mut self, dir: i32) -> Option<&MorphEntry> {
        let n = self.entries.len() as i32;
        if n == 0 {
            return None;
        }
        self.selected = (self.selected as i32 + dir).rem_euclid(n) as usize;
        self.current()
    }

    pub fn current_weight(&self) -> f32 {
        let Some(e) = self.current() else {
            return 0.0;
        };
        match e.kind {
            MorphKind::Expression => self
                .catalog
                .expressions
                .get(e.index)
                .and_then(|ex| ex.binds.first())
                .map(|b| {
                    let w = self.weights.get(b.target_index).copied().unwrap_or(0.0);
                    if b.bind_weight.abs() > 1e-6 {
                        (w / b.bind_weight).clamp(0.0, 1.0)
                    } else {
                        w
                    }
                })
                .unwrap_or(0.0),
            MorphKind::Target => self
                .catalog
                .targets
                .get(e.index)
                .and_then(|t| self.weights.get(t.index).copied())
                .unwrap_or(0.0),
        }
    }

    /// Set the selected morph to `weight` (0..=1), solo: other weights go to 0.
    pub fn set_weight(&mut self, weight: f32) -> Result<&MorphEntry, String> {
        let id = self
            .current()
            .ok_or_else(|| "no morph selected".to_string())?
            .id
            .clone();
        self.set_named(&id, weight)
    }

    pub fn set_named(&mut self, query: &str, weight: f32) -> Result<&MorphEntry, String> {
        let weight = weight.clamp(0.0, 1.0);
        let i = {
            self.select(query)?;
            self.selected
        };
        let entry = self.entries[i].clone();
        self.weights.fill(0.0);
        match entry.kind {
            MorphKind::Expression => {
                if let Some(ex) = self.catalog.expressions.get(entry.index) {
                    for b in &ex.binds {
                        if b.target_index < self.weights.len() {
                            self.weights[b.target_index] = (b.bind_weight * weight).clamp(0.0, 1.0);
                        }
                    }
                }
            }
            MorphKind::Target => {
                if let Some(t) = self.catalog.targets.get(entry.index) {
                    if t.index < self.weights.len() {
                        self.weights[t.index] = weight;
                    }
                }
            }
        }
        Ok(&self.entries[self.selected])
    }

    pub fn add_weight(&mut self, delta: f32) -> Result<&MorphEntry, String> {
        let w = (self.current_weight() + delta).clamp(0.0, 1.0);
        self.set_weight(w)
    }

    pub fn reset(&mut self) {
        self.weights.fill(0.0);
    }
}

fn short_target_name(name: &str) -> String {
    // "Face.M_F00_000_00_Fcl_ALL_Joy" -> "Fcl_ALL_Joy" or last two tokens
    if let Some(pos) = name.find("Fcl_") {
        return name[pos..].to_string();
    }
    name.rsplit('.').next().unwrap_or(name).to_string()
}

fn build_entries(catalog: &MorphCatalog) -> Vec<MorphEntry> {
    let mut entries = Vec::new();
    for (i, ex) in catalog.expressions.iter().enumerate() {
        if ex.binds.is_empty() {
            continue;
        }
        let mut aliases = vec![ex.name.clone()];
        if !ex.preset.is_empty() && !ex.preset.eq_ignore_ascii_case(&ex.name) {
            aliases.push(ex.preset.clone());
        }
        for b in &ex.binds {
            if let Some(t) = catalog
                .targets
                .iter()
                .find(|t| t.index == b.target_index && (t.mesh_name.is_empty() || t.mesh_name == b.mesh_name))
            {
                aliases.push(t.name.clone());
                aliases.push(short_target_name(&t.name));
            }
        }
        aliases.sort();
        aliases.dedup();
        entries.push(MorphEntry {
            id: ex.name.clone(),
            display_name: ex.name.clone(),
            kind: MorphKind::Expression,
            index: i,
            aliases,
        });
    }
    for (i, t) in catalog.targets.iter().enumerate() {
        let short = short_target_name(&t.name);
        // Skip raw targets that are already the sole bind of an expression.
        let covered = catalog.expressions.iter().any(|ex| {
            ex.binds.len() == 1
                && ex.binds[0].target_index == t.index
                && (ex.binds[0].mesh_name.is_empty() || ex.binds[0].mesh_name == t.mesh_name)
        });
        if covered {
            continue;
        }
        let mut aliases = vec![t.name.clone(), short.clone(), format!("{}", t.index)];
        aliases.sort();
        aliases.dedup();
        entries.push(MorphEntry {
            id: short.clone(),
            display_name: short,
            kind: MorphKind::Target,
            index: i,
            aliases,
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vita_like() -> MorphCatalog {
        let mut targets = Vec::new();
        let names = [
            (0, "Face.M_F00_000_00_Fcl_ALL_Angry"),
            (2, "Face.M_F00_000_00_Fcl_ALL_Joy"),
            (12, "Face.M_F00_000_00_Fcl_EYE_Close"),
            (29, "Face.M_F00_000_00_Fcl_MTH_A"),
        ];
        for (index, name) in names {
            targets.push(MorphTargetDef {
                name: name.into(),
                index,
                mesh_name: "Face.baked".into(),
            });
        }
        let expr = |name: &str, idx: usize| MorphExpression {
            name: name.into(),
            preset: name.to_ascii_lowercase(),
            binds: vec![MorphBind {
                mesh_name: "Face.baked".into(),
                target_index: idx,
                bind_weight: 1.0,
            }],
        };
        MorphCatalog {
            targets,
            expressions: vec![
                MorphExpression {
                    name: "Neutral".into(),
                    preset: "neutral".into(),
                    binds: vec![],
                },
                expr("Blink", 12),
                expr("Joy", 2),
                expr("A", 29),
                expr("Angry", 0),
            ],
        }
    }

    #[test]
    fn catalog_lists_named_expressions_and_can_set_and_reset() {
        let mut c = MorphController::from_catalog(vita_like());
        assert!(c.entries.len() >= 2);
        c.select("Blink").unwrap();
        c.set_weight(1.0).unwrap();
        assert!((c.weights[12] - 1.0).abs() < 1e-6);
        assert_eq!(c.weights[2], 0.0);
        c.set_named("Joy", 1.0).unwrap();
        assert!((c.weights[2] - 1.0).abs() < 1e-6);
        assert_eq!(c.weights[12], 0.0, "set is solo");
        c.select("Fcl_EYE_Close").unwrap();
        assert_eq!(c.current().unwrap().id, "Blink");
        c.reset();
        assert!(c.weights.iter().all(|w| *w == 0.0));
        c.select("A").unwrap();
        c.add_weight(0.5).unwrap();
        assert!((c.current_weight() - 0.5).abs() < 1e-6);
        assert!(c.cycle(1).is_some());
    }
}
