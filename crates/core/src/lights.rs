//! Scene lighting setups for the live viewer. Bevy-free.
//!
//! This is lighting *tooling* (named presets + intensity), not a lookdev
//! pass and not a shader graph. Sample textures are not rewritten here.

use serde::{Deserialize, Serialize};

use crate::math::Vec3;
use crate::visibility::MeshPrimitiveRef;

/// Current default preview key light (matches `add_preview_scene`).
pub const STUDIO_KEY_ILLUMINANCE: f32 = 12_000.0;
pub const STUDIO_AMBIENT_BRIGHTNESS: f32 = 400.0;
pub const STUDIO_KEY_POSITION: [f32; 3] = [2.4, 6.0, 3.2];
pub const STUDIO_KEY_LOOK_AT: [f32; 3] = [0.0, 1.0, 0.0];

/// One directional key light, described in world meters / Y-up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectionalKey {
    /// sRGB 0..=1.
    pub color: [f32; 3],
    /// Lux-like illuminance, same units the preview window already uses.
    pub illuminance: f32,
    pub position: [f32; 3],
    pub look_at: [f32; 3],
}

impl DirectionalKey {
    pub fn position_vec(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }

    pub fn look_at_vec(&self) -> Vec3 {
        Vec3::from_array(self.look_at)
    }
}

/// Hemisphere / ambient fill.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientLightParams {
    /// sRGB 0..=1.
    pub color: [f32; 3],
    pub brightness: f32,
}

/// A named, switchable lighting setup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightSetup {
    pub id: String,
    pub name: String,
    pub key: DirectionalKey,
    pub ambient: AmbientLightParams,
}

impl LightSetup {
    /// The accepted preview default: white key from upper front-right,
    /// illuminance 12_000, ambient 400.
    pub fn studio() -> Self {
        Self {
            id: "studio".into(),
            name: "Studio (default)".into(),
            key: DirectionalKey {
                color: [1.0, 1.0, 1.0],
                illuminance: STUDIO_KEY_ILLUMINANCE,
                position: STUDIO_KEY_POSITION,
                look_at: STUDIO_KEY_LOOK_AT,
            },
            ambient: AmbientLightParams {
                color: [1.0, 1.0, 1.0],
                brightness: STUDIO_AMBIENT_BRIGHTNESS,
            },
        }
    }

    /// Distinctly warmer and side-lit, with a dimmer fill so the change
    /// is obvious on a front T-pose (not just a log number).
    pub fn warm_side() -> Self {
        Self {
            id: "warm-side".into(),
            name: "Warm side".into(),
            key: DirectionalKey {
                color: [1.0, 0.68, 0.38],
                illuminance: 6_800.0,
                // From camera-right / character-right (−X) and slightly in front (−Z).
                position: [-3.4, 2.3, -2.1],
                look_at: [0.0, 1.05, 0.0],
            },
            ambient: AmbientLightParams {
                color: [1.0, 0.78, 0.58],
                brightness: 70.0,
            },
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim();
        self.id.eq_ignore_ascii_case(q) || self.name.eq_ignore_ascii_case(q)
    }
}

/// Live lighting state: named presets plus a user intensity scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneLighting {
    pub setups: Vec<LightSetup>,
    pub selected: usize,
    /// Multiplier applied to key illuminance and ambient brightness (1.0 = as authored).
    pub intensity: f32,
}

impl SceneLighting {
    pub fn studio_and_warm_side() -> Self {
        Self {
            setups: vec![LightSetup::studio(), LightSetup::warm_side()],
            selected: 0,
            intensity: 1.0,
        }
    }

    pub fn current(&self) -> &LightSetup {
        &self.setups[self.selected.min(self.setups.len().saturating_sub(1))]
    }

    pub fn current_id(&self) -> &str {
        self.current().id.as_str()
    }

    pub fn select(&mut self, query: &str) -> Result<&LightSetup, String> {
        let i = self
            .setups
            .iter()
            .position(|s| s.matches(query))
            .ok_or_else(|| {
                format!(
                    "unknown light setup '{query}' (have {})",
                    self.setups
                        .iter()
                        .map(|s| s.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        self.selected = i;
        Ok(self.current())
    }

    pub fn cycle(&mut self, dir: i32) -> &LightSetup {
        let n = self.setups.len() as i32;
        if n == 0 {
            self.selected = 0;
            return self.current();
        }
        self.selected = (self.selected as i32 + dir).rem_euclid(n) as usize;
        self.current()
    }

    pub fn add_intensity(&mut self, delta: f32) -> f32 {
        self.intensity = (self.intensity + delta).clamp(0.20, 3.0);
        self.intensity
    }

    pub fn reset_intensity(&mut self) {
        self.intensity = 1.0;
    }

    /// Key illuminance after the live intensity scale.
    pub fn effective_illuminance(&self) -> f32 {
        self.current().key.illuminance * self.intensity
    }

    /// Ambient brightness after the live intensity scale.
    pub fn effective_ambient(&self) -> f32 {
        self.current().ambient.brightness * self.intensity
    }
}

/// Unique imported material names, in first-seen order. Inspection only;
/// this does not touch textures or rewrite the sample file.
pub fn imported_material_names(prims: &[MeshPrimitiveRef]) -> Vec<String> {
    let mut out = Vec::new();
    for p in prims {
        let name = p.material_name.trim();
        if name.is_empty() {
            continue;
        }
        if !out.iter().any(|e: &String| e.eq_ignore_ascii_case(name)) {
            out.push(name.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_matches_the_accepted_preview_default() {
        let s = LightSetup::studio();
        assert_eq!(s.id, "studio");
        assert!((s.key.illuminance - 12_000.0).abs() < 1e-3);
        assert_eq!(s.key.position, [2.4, 6.0, 3.2]);
        assert_eq!(s.key.look_at, [0.0, 1.0, 0.0]);
        assert_eq!(s.key.color, [1.0, 1.0, 1.0]);
        assert!((s.ambient.brightness - 400.0).abs() < 1e-3);
    }

    #[test]
    fn warm_side_is_distinctly_warmer_and_from_another_direction() {
        let studio = LightSetup::studio();
        let warm = LightSetup::warm_side();
        assert_eq!(warm.id, "warm-side");
        // Warmer: green and blue channels drop vs a white key.
        assert!(warm.key.color[1] < 0.85 && warm.key.color[2] < 0.6);
        assert!(warm.key.color != studio.key.color);
        // Side-lit: the key is on the opposite side of the studio X, and in front (−Z).
        assert!(warm.key.position[0] < 0.0);
        assert!(studio.key.position[0] > 0.0);
        assert!(warm.key.position[2] < 0.0);
        // Dimmer fill, so the unlit side reads darker.
        assert!(warm.ambient.brightness < studio.ambient.brightness * 0.5);
        assert!(warm.key.illuminance < studio.key.illuminance);
    }

    #[test]
    fn cycle_select_and_intensity_roundtrip() {
        let mut lights = SceneLighting::studio_and_warm_side();
        assert_eq!(lights.setups.len(), 2);
        assert_eq!(lights.current_id(), "studio");
        assert!((lights.effective_illuminance() - 12_000.0).abs() < 1e-3);
        lights.cycle(1);
        assert_eq!(lights.current_id(), "warm-side");
        lights.select("studio").expect("select studio");
        assert_eq!(lights.current_id(), "studio");
        lights.add_intensity(-0.5);
        assert!((lights.intensity - 0.5).abs() < 1e-5);
        assert!((lights.effective_illuminance() - 6_000.0).abs() < 1e-2);
        lights.reset_intensity();
        assert!((lights.intensity - 1.0).abs() < 1e-6);

        let text = serde_json::to_string_pretty(&lights).expect("json");
        assert!(text.contains("\"studio\""));
        assert!(text.contains("\"warm-side\""));
        let loaded: SceneLighting = serde_json::from_str(&text).expect("load");
        assert_eq!(loaded, lights);
    }

    #[test]
    fn imported_material_names_are_unique_and_skip_empty() {
        let prims = vec![
            MeshPrimitiveRef {
                mesh_name: "Body".into(),
                primitive_index: 0,
                material_name: "Skin".into(),
                node_name: "Body".into(),
            },
            MeshPrimitiveRef {
                mesh_name: "Body".into(),
                primitive_index: 1,
                material_name: "skin".into(),
                node_name: "Body".into(),
            },
            MeshPrimitiveRef {
                mesh_name: "Hair".into(),
                primitive_index: 0,
                material_name: "Hair".into(),
                node_name: "Hair".into(),
            },
            MeshPrimitiveRef {
                mesh_name: "X".into(),
                primitive_index: 0,
                material_name: "  ".into(),
                node_name: "X".into(),
            },
        ];
        let names = imported_material_names(&prims);
        assert_eq!(names, vec!["Skin".to_string(), "Hair".to_string()]);
    }
}
