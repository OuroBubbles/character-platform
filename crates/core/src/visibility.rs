//! Named character-part visibility. Bevy-free.
//!
//! Parts are source mesh / node / material / primitive names, not a render-only
//! hack. Hide and show toggle a visibility list; they do not delete the asset.

use serde::{Deserialize, Serialize};

/// One glTF mesh primitive, as imported (engine-agnostic).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MeshPrimitiveRef {
    pub mesh_name: String,
    pub primitive_index: u32,
    #[serde(default)]
    pub material_name: String,
    #[serde(default)]
    pub node_name: String,
}

impl MeshPrimitiveRef {
    /// Bevy 0.16 glTF entity name for this primitive (`mesh` or `mesh.index`).
    pub fn entity_name(&self, primitives_in_mesh: u32) -> String {
        if primitives_in_mesh <= 1 {
            self.mesh_name.clone()
        } else {
            format!("{}.{}", self.mesh_name, self.primitive_index)
        }
    }
}

/// A named, hideable part of the current character.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshPart {
    pub id: String,
    pub display_name: String,
    /// Names this part can be selected by (id, node, mesh, material, aliases).
    pub aliases: Vec<String>,
    /// Bevy/source entity names (mesh primitives) that belong to this part.
    pub match_names: Vec<String>,
}

impl MeshPart {
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return false;
        }
        let eq = |s: &str| s.eq_ignore_ascii_case(q);
        eq(&self.id)
            || eq(&self.display_name)
            || self.aliases.iter().any(|a| eq(a))
            || self.match_names.iter().any(|a| eq(a))
    }
}

/// In-window part list + hidden set. Used by live keys and official capture.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PartVisibility {
    pub parts: Vec<MeshPart>,
    pub hidden: Vec<String>,
    pub selected: usize,
}

impl PartVisibility {
    pub fn from_primitives(prims: &[MeshPrimitiveRef]) -> Self {
        let parts = parts_from_primitives(prims);
        Self {
            parts,
            hidden: Vec::new(),
            selected: 0,
        }
    }

    pub fn current(&self) -> Option<&MeshPart> {
        self.parts.get(self.selected)
    }

    pub fn select(&mut self, query: &str) -> Result<&MeshPart, String> {
        let i = self
            .parts
            .iter()
            .position(|p| p.matches(query))
            .ok_or_else(|| {
                format!(
                    "unknown part '{query}' (have {})",
                    self.parts
                        .iter()
                        .map(|p| p.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        self.selected = i;
        Ok(&self.parts[i])
    }

    pub fn cycle(&mut self, dir: i32) -> Option<&MeshPart> {
        let n = self.parts.len() as i32;
        if n == 0 {
            return None;
        }
        self.selected = (self.selected as i32 + dir).rem_euclid(n) as usize;
        self.current()
    }

    pub fn hide(&mut self, query: &str) -> Result<&MeshPart, String> {
        let id = self.select(query)?.id.clone();
        if !self.hidden.iter().any(|h| h == &id) {
            self.hidden.push(id);
        }
        Ok(self.current().expect("selected"))
    }

    pub fn show(&mut self, query: &str) -> Result<&MeshPart, String> {
        let id = self.select(query)?.id.clone();
        self.hidden.retain(|h| h != &id);
        Ok(self.current().expect("selected"))
    }

    pub fn toggle(&mut self, query: &str) -> Result<(&MeshPart, bool), String> {
        let id = {
            let p = self.select(query)?;
            p.id.clone()
        };
        let now_hidden = if self.is_hidden_id(&id) {
            self.hidden.retain(|h| h != &id);
            false
        } else {
            self.hidden.push(id);
            true
        };
        Ok((self.current().expect("selected"), now_hidden))
    }

    pub fn toggle_current(&mut self) -> Option<(&MeshPart, bool)> {
        let id = self.current()?.id.clone();
        self.toggle(&id).ok()
    }

    pub fn show_all(&mut self) {
        self.hidden.clear();
    }

    pub fn is_hidden_id(&self, id: &str) -> bool {
        self.hidden.iter().any(|h| h == id)
    }

    pub fn is_hidden_query(&self, query: &str) -> bool {
        self.parts
            .iter()
            .find(|p| p.matches(query))
            .map(|p| self.is_hidden_id(&p.id))
            .unwrap_or(false)
    }

    /// True when this entity name belongs to a currently hidden part.
    pub fn hides_entity(&self, entity_name: &str) -> bool {
        self.parts.iter().any(|p| {
            self.is_hidden_id(&p.id)
                && p.match_names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(entity_name))
        })
    }

    /// True when this entity name belongs to any known character part
    /// (so the ground plane is left alone).
    pub fn manages_entity(&self, entity_name: &str) -> bool {
        self.parts.iter().any(|p| {
            p.match_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(entity_name))
        })
    }
}

/// Build a general part list: family groups (hair, face, clothing, body) when
/// names suggest them, plus one part per source mesh so any named mesh can be
/// selected. Not a single hardcoded unnamed mesh.
pub fn parts_from_primitives(prims: &[MeshPrimitiveRef]) -> Vec<MeshPart> {
    if prims.is_empty() {
        return Vec::new();
    }
    let mut counts: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    for p in prims {
        *counts.entry(p.mesh_name.clone()).or_insert(0) += 1;
    }

    let mut families: std::collections::BTreeMap<
        &'static str,
        Vec<(String, MeshPrimitiveRef)>,
    > = std::collections::BTreeMap::new();
    for p in prims {
        let count = *counts.get(&p.mesh_name).unwrap_or(&1);
        let ename = p.entity_name(count);
        if let Some(fam) = family_of(p) {
            families.entry(fam).or_default().push((ename, p.clone()));
        }
    }

    let mut parts = Vec::new();
    for (fam, entries) in &families {
        let mut match_names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
        match_names.sort();
        match_names.dedup();
        let mut aliases = vec![(*fam).to_string()];
        for (_, p) in entries {
            push_alias(&mut aliases, &p.node_name);
            push_alias(&mut aliases, &p.mesh_name);
            push_alias(&mut aliases, &p.material_name);
            if let Some(short) = short_material(&p.material_name) {
                push_alias(&mut aliases, &short);
            }
        }
        parts.push(MeshPart {
            id: (*fam).to_string(),
            display_name: fam_display(fam).to_string(),
            aliases,
            match_names,
        });
    }

    // One part per source mesh so a mesh that is not in a family (or a mixed
    // mesh like Vita Body.baked) can still be named and toggled.
    let mut by_mesh: std::collections::BTreeMap<String, Vec<&MeshPrimitiveRef>> =
        std::collections::BTreeMap::new();
    for p in prims {
        by_mesh.entry(p.mesh_name.clone()).or_default().push(p);
    }
    for (mesh_name, group) in by_mesh {
        let count = group.len() as u32;
        let mut match_names: Vec<String> = group.iter().map(|p| p.entity_name(count)).collect();
        match_names.sort();
        match_names.dedup();
        // If a single family already covers exactly these primitives, just
        // add the mesh/node names as aliases on that family.
        if let Some(existing) = parts.iter_mut().find(|p| p.match_names == match_names) {
            push_alias(&mut existing.aliases, &mesh_name);
            if let Some(node) = group.first().map(|p| p.node_name.as_str()) {
                push_alias(&mut existing.aliases, node);
            }
            continue;
        }
        let node = group
            .iter()
            .find(|p| !p.node_name.is_empty())
            .map(|p| p.node_name.clone())
            .unwrap_or_default();
        let id = if !node.is_empty() {
            node.clone()
        } else {
            strip_baked(&mesh_name)
        };
        // Avoid colliding with a family id.
        let id = if parts.iter().any(|p| p.id.eq_ignore_ascii_case(&id)) {
            strip_baked(&mesh_name)
        } else {
            id
        };
        let mut aliases = vec![mesh_name.clone(), strip_baked(&mesh_name)];
        push_alias(&mut aliases, &node);
        parts.push(MeshPart {
            display_name: if !node.is_empty() {
                node
            } else {
                strip_baked(&mesh_name)
            },
            id,
            aliases,
            match_names,
        });
    }

    parts
}

fn family_of(p: &MeshPrimitiveRef) -> Option<&'static str> {
    let blob = format!(
        "{} {} {}",
        p.mesh_name, p.material_name, p.node_name
    )
    .to_ascii_lowercase();
    if blob.contains("cloth")
        || blob.contains("tops")
        || blob.contains("skirt")
        || blob.contains("shoe")
        || blob.contains("boot")
        || blob.contains("dress")
    {
        return Some("clothing");
    }
    if blob.contains("hair") {
        return Some("hair");
    }
    if blob.contains("face")
        || blob.contains("eyeline")
        || blob.contains("eyelash")
        || blob.contains("eyeiris")
        || blob.contains("eyewhite")
        || blob.contains("eyehighlight")
        || blob.contains("eyeextra")
        || blob.contains("brow")
        || blob.contains("mouth")
    {
        return Some("face");
    }
    if blob.contains("body") {
        return Some("body");
    }
    None
}

fn fam_display(fam: &str) -> &'static str {
    match fam {
        "hair" => "Hair",
        "face" => "Face",
        "clothing" => "Clothing",
        "body" => "Body",
        _ => "Part",
    }
}

fn strip_baked(name: &str) -> String {
    name.strip_suffix(".baked")
        .unwrap_or(name)
        .to_string()
}

fn short_material(name: &str) -> Option<String> {
    // "F00_002_01_Tops_01_CLOTH" -> "Tops_01_CLOTH" (last meaningful tokens)
    if name.is_empty() {
        return None;
    }
    let parts: Vec<&str> = name.split('_').collect();
    if parts.len() >= 3 {
        Some(parts[parts.len() - 3..].join("_"))
    } else {
        None
    }
}

fn push_alias(aliases: &mut Vec<String>, name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    if !aliases.iter().any(|a| a.eq_ignore_ascii_case(name)) {
        aliases.push(name.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vita_like() -> Vec<MeshPrimitiveRef> {
        let mut v = Vec::new();
        for i in 0..10 {
            v.push(MeshPrimitiveRef {
                mesh_name: "Face.baked".into(),
                primitive_index: i,
                material_name: "F00_000_00_Face_00_SKIN".into(),
                node_name: "Face".into(),
            });
        }
        for i in 0..4 {
            v.push(MeshPrimitiveRef {
                mesh_name: "Body.baked".into(),
                primitive_index: i,
                material_name: "F00_002_02_Body_00_SKIN".into(),
                node_name: "Body".into(),
            });
        }
        v.push(MeshPrimitiveRef {
            mesh_name: "Body.baked".into(),
            primitive_index: 4,
            material_name: "F00_002_01_Tops_01_CLOTH".into(),
            node_name: "Body".into(),
        });
        v.push(MeshPrimitiveRef {
            mesh_name: "Body.baked".into(),
            primitive_index: 5,
            material_name: "F00_002_01_Shoes_01_CLOTH".into(),
            node_name: "Body".into(),
        });
        v.push(MeshPrimitiveRef {
            mesh_name: "Body.baked".into(),
            primitive_index: 6,
            material_name: "F00_000_HairBack_00_HAIR".into(),
            node_name: "Body".into(),
        });
        for i in 0..3 {
            v.push(MeshPrimitiveRef {
                mesh_name: "Hair001.baked".into(),
                primitive_index: i,
                material_name: "F00_000_Hair_00_HAIR_01".into(),
                node_name: "Hair001".into(),
            });
        }
        v
    }

    #[test]
    fn parts_are_named_and_include_at_least_two_families() {
        let mut vis = PartVisibility::from_primitives(&vita_like());
        let ids: Vec<_> = vis.parts.iter().map(|p| p.id.as_str()).collect();
        assert!(ids.contains(&"hair"), "{ids:?}");
        assert!(ids.contains(&"clothing"), "{ids:?}");
        assert!(ids.contains(&"face"), "{ids:?}");
        // hair is selectable by mesh / node name, not only the family id
        vis.select("Hair001").expect("select Hair001");
        assert_eq!(vis.current().unwrap().id, "hair");
        vis.select("Tops_01_CLOTH").expect("select clothing alias");
        assert_eq!(vis.current().unwrap().id, "clothing");
        let hair = vis.parts.iter().find(|p| p.id == "hair").unwrap();
        assert!(hair.match_names.iter().any(|n| n.starts_with("Hair001.baked")));
        assert!(hair.match_names.contains(&"Body.baked.6".to_string()));
        let cloth = vis.parts.iter().find(|p| p.id == "clothing").unwrap();
        assert!(cloth.match_names.contains(&"Body.baked.4".to_string()));
        assert!(cloth.match_names.contains(&"Body.baked.5".to_string()));
        assert!(!cloth.match_names.contains(&"Body.baked.0".to_string()));
    }

    #[test]
    fn hide_show_toggle_and_show_all() {
        let mut vis = PartVisibility::from_primitives(&vita_like());
        vis.hide("hair").unwrap();
        vis.hide("clothing").unwrap();
        assert!(vis.hides_entity("Hair001.baked.0"));
        assert!(vis.hides_entity("Body.baked.4"));
        assert!(!vis.hides_entity("Body.baked.0"));
        assert!(!vis.hides_entity("Face.baked.0"));
        vis.show("hair").unwrap();
        assert!(!vis.hides_entity("Hair001.baked.0"));
        assert!(vis.hides_entity("Body.baked.4"));
        vis.show_all();
        assert!(vis.hidden.is_empty());
        assert!(!vis.hides_entity("Body.baked.4"));
        let (_, hidden) = vis.toggle("face").unwrap();
        assert!(hidden);
        assert!(vis.hides_entity("Face.baked.1"));
        vis.cycle(1);
        assert!(vis.current().is_some());
    }
}
