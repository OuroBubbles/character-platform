//! Bevy-free project character-asset catalog (technical route §11 resource browser).
//!
//! This is a library of assets already in the project, not a general OS
//! file-system explorer.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::asset::AssetCapability;

/// Source format of a catalog entry, from the file extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    Gltf,
    Vrm,
    Blend,
    Fbx,
    Unknown,
}

impl AssetKind {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "gltf" | "glb" => Self::Gltf,
            "vrm" => Self::Vrm,
            "blend" => Self::Blend,
            "fbx" => Self::Fbx,
            _ => Self::Unknown,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gltf => "glb",
            Self::Vrm => "vrm",
            Self::Blend => "blend",
            Self::Fbx => "fbx",
            Self::Unknown => "unknown",
        }
    }

    pub fn needs_conversion(self) -> bool {
        matches!(self, Self::Blend | Self::Fbx)
    }
}

/// Where the file lives in this repo's character library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogOrigin {
    Sample,
    Generated,
    Source,
}

impl CatalogOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sample => "sample",
            Self::Generated => "generated",
            Self::Source => "source",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub display_name: String,
    pub source_path: PathBuf,
    pub kind: AssetKind,
    pub origin: CatalogOrigin,
    /// Capability grade from inspection, if it could be determined.
    /// `None` means not inspected — do not invent a grade.
    pub capability: Option<AssetCapability>,
    /// Runtime glTF/GLB used to inspect or load this entry, when different
    /// from `source_path` (converted .blend / .fbx). Never the accepted
    /// sample used as a stand-in for a source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_path: Option<PathBuf>,
}

impl CatalogEntry {
    pub fn grade_code(&self) -> &'static str {
        self.capability.map(|c| c.code()).unwrap_or("—")
    }

    pub fn inspect_path(&self) -> &Path {
        self.runtime_path
            .as_deref()
            .unwrap_or(self.source_path.as_path())
    }
}

/// In-memory catalog: list, highlight, and loaded/unloaded state.
/// Import and Bevy scene swap stay in the desktop/preview path.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AssetCatalog {
    pub entries: Vec<CatalogEntry>,
    highlight: usize,
    loaded: Option<usize>,
}

impl AssetCatalog {
    pub fn new(entries: Vec<CatalogEntry>) -> Self {
        Self {
            entries,
            highlight: 0,
            loaded: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn highlight_index(&self) -> usize {
        self.highlight
    }

    pub fn highlighted(&self) -> Option<&CatalogEntry> {
        self.entries.get(self.highlight)
    }

    pub fn loaded_index(&self) -> Option<usize> {
        self.loaded
    }

    pub fn loaded(&self) -> Option<&CatalogEntry> {
        self.loaded.and_then(|i| self.entries.get(i))
    }

    pub fn is_loaded(&self, id: &str) -> bool {
        self.loaded()
            .map(|e| e.id == id || e.display_name.eq_ignore_ascii_case(id))
            .unwrap_or(false)
    }

    pub fn index_of(&self, query: &str) -> Option<usize> {
        let q = query.trim();
        self.entries
            .iter()
            .position(|e| e.id == q || e.display_name.eq_ignore_ascii_case(q))
    }

    /// Move the highlight without loading. Wraps. Returns true if it changed.
    pub fn move_highlight(&mut self, delta: i32) -> bool {
        let n = self.entries.len() as i32;
        if n == 0 {
            return false;
        }
        let next = (self.highlight as i32 + delta).rem_euclid(n) as usize;
        if next == self.highlight {
            return false;
        }
        self.highlight = next;
        true
    }

    pub fn highlight_id(&mut self, query: &str) -> Result<bool, String> {
        let Some(i) = self.index_of(query) else {
            return Err(format!(
                "unknown catalog entry '{query}' (have {})",
                self.ids().join(", ")
            ));
        };
        if i == self.highlight {
            return Ok(false);
        }
        self.highlight = i;
        Ok(true)
    }

    /// Mark the highlighted entry as loaded (core state only).
    pub fn load_highlighted(&mut self) -> Result<&CatalogEntry, String> {
        if self.entries.is_empty() {
            return Err("empty character catalog".into());
        }
        self.loaded = Some(self.highlight);
        Ok(&self.entries[self.highlight])
    }

    /// Highlight and mark `query` as loaded. Returns whether the loaded
    /// entry changed.
    pub fn load_id(&mut self, query: &str) -> Result<bool, String> {
        self.highlight_id(query)?;
        let changed = self.loaded != Some(self.highlight);
        self.loaded = Some(self.highlight);
        Ok(changed)
    }

    /// Clear the loaded character. Highlight is left where it is.
    /// Returns true if something was loaded.
    pub fn unload(&mut self) -> bool {
        if self.loaded.is_none() {
            return false;
        }
        self.loaded = None;
        true
    }

    pub fn ids(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.id.as_str()).collect()
    }
}

/// Map an inspected `CharacterAsset` to a route §5 grade. Does not invent
/// A4: soft-tissue / clothing data is not part of the imported core asset.
pub fn grade_from_asset(asset: &crate::asset::CharacterAsset) -> AssetCapability {
    let mut a = asset.clone();
    a.refresh_capability();
    a.capability
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, name: &str, kind: AssetKind) -> CatalogEntry {
        CatalogEntry {
            id: id.into(),
            display_name: name.into(),
            source_path: PathBuf::from(format!("data/samples/{name}")),
            kind,
            origin: CatalogOrigin::Sample,
            capability: Some(AssetCapability::Interactive),
            runtime_path: None,
        }
    }

    #[test]
    fn kind_from_extension() {
        assert_eq!(AssetKind::from_path(Path::new("a.glb")), AssetKind::Gltf);
        assert_eq!(AssetKind::from_path(Path::new("Vita.vrm")), AssetKind::Vrm);
        assert_eq!(AssetKind::from_path(Path::new("x.blend")), AssetKind::Blend);
        assert_eq!(AssetKind::from_path(Path::new("x.FBX")), AssetKind::Fbx);
        assert!(AssetKind::Blend.needs_conversion());
        assert!(!AssetKind::Vrm.needs_conversion());
    }

    #[test]
    fn highlight_and_load_unload() {
        let mut cat = AssetCatalog::new(vec![
            sample("vita", "Vita.vrm", AssetKind::Vrm),
            sample("mpfb2", "MPFB2-Adult.glb", AssetKind::Gltf),
        ]);
        assert_eq!(cat.highlighted().unwrap().id, "vita");
        assert!(cat.loaded().is_none());
        assert!(cat.move_highlight(1));
        assert_eq!(cat.highlighted().unwrap().id, "mpfb2");
        assert!(cat.load_id("vita").unwrap());
        assert_eq!(cat.loaded().unwrap().id, "vita");
        assert_eq!(cat.highlight_index(), 0);
        assert!(cat.unload());
        assert!(cat.loaded().is_none());
        assert!(!cat.unload());
        assert!(cat.load_id("mpfb2").unwrap());
        assert!(!cat.load_id("mpfb2").unwrap());
        assert!(cat.highlight_id("vita").unwrap());
        // highlight moved, loaded stays on mpfb2 until load/unload
        assert_eq!(cat.loaded().unwrap().id, "mpfb2");
        assert_eq!(cat.highlighted().unwrap().id, "vita");
    }

    #[test]
    fn unknown_id_is_an_error() {
        let mut cat = AssetCatalog::new(vec![sample("vita", "Vita.vrm", AssetKind::Vrm)]);
        let err = cat.load_id("nope").unwrap_err();
        assert!(err.contains("nope"), "{err}");
        assert_eq!(AssetCapability::Interactive.code(), "A3");
        assert_eq!(AssetCapability::Animated.code(), "A2");
        assert_eq!(AssetCapability::Skinned.code(), "A1");
    }
}
