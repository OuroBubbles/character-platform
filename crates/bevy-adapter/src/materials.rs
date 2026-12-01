//! Preview-only correction for glTF materials that were exported as
//! `alphaMode: BLEND` even when the base-color texture is opaque.
//!
//! The accepted MPFB2-Adult.glb (and the derived body-shape export) already
//! contain the correct CC0 skin and eye textures. Blender's glTF exporter
//! tagged every material BLEND + double-sided because the Principled BSDF
//! Alpha input was linked to the image (including RGB skin with no alpha).
//! Bevy then draws the body as transparent, so back faces, interior meshes,
//! and the red mouth/gum/tongue textures show through as blotchy patches and
//! reddish eyes.
//!
//! This does not invent textures and does not rewrite the sample files.
//! Legitimate blended materials (Vita hair, lashes, MPFB2 brows/lashes/teeth)
//! are left alone.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::render::render_resource::{Face, TextureFormat};

use crate::SceneProp;

/// Live / capture toggle for the preview material correction.
#[derive(Resource, Clone, Debug)]
pub struct PreviewMaterialFix {
    pub enabled: bool,
    applied: bool,
    backups: HashMap<AssetId<StandardMaterial>, (AlphaMode, Option<Face>)>,
}

impl Default for PreviewMaterialFix {
    fn default() -> Self {
        Self {
            enabled: true,
            applied: false,
            backups: HashMap::default(),
        }
    }
}

impl PreviewMaterialFix {
    pub fn enabled() -> Self {
        Self::default()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.applied = false;
        }
    }

    /// Call after the preview figure is despawned or replaced so the
    /// correction runs again on the newly loaded materials.
    pub fn on_scene_changed(&mut self) {
        self.applied = false;
        self.backups.clear();
    }
}

/// Fraction of texels whose alpha is below 254. `None` if the image has no
/// inspectable CPU alpha (treat as unknown — do not change the material).
fn transparent_fraction(image: &Image) -> Option<f32> {
    let data = image.data.as_ref()?;
    if data.is_empty() {
        return None;
    }
    let bpp = match image.texture_descriptor.format {
        TextureFormat::Rgba8Unorm
        | TextureFormat::Rgba8UnormSrgb
        | TextureFormat::Bgra8Unorm
        | TextureFormat::Bgra8UnormSrgb => 4,
        _ => return None,
    };
    if data.len() < bpp {
        return None;
    }
    let n = data.len() / bpp;
    let transparent = data.chunks_exact(bpp).filter(|px| px[3] < 254).count();
    Some(transparent as f32 / n as f32)
}

/// Returns the alpha mode a blended material should use, or `None` to leave it.
fn corrected_alpha_mode(material: &StandardMaterial, images: &Assets<Image>) -> Option<AlphaMode> {
    match material.alpha_mode {
        AlphaMode::Opaque | AlphaMode::Mask(_) => return None,
        // Blend and the other transparent modes (Premultiplied, Add,
        // AlphaToCoverage, Multiply, …) are candidates for correction.
        _ => {}
    }
    let handle = material.base_color_texture.as_ref()?;
    let image = images.get(handle)?;
    let frac = transparent_fraction(image)?;
    // Only maps with no meaningful alpha become Opaque (MPFB2 body and
    // tongue are RGB / fully opaque). A small reserved region still counts:
    // the MPFB2 high-poly eye map keeps a transparent highlight circle
    // (~1.3%) for the cornea shell, and forcing that to Opaque paints a
    // solid pale disc over the iris. Cutout maps (lashes, brows, teeth,
    // Vita hair) stay blended.
    if frac == 0.0 {
        Some(AlphaMode::Opaque)
    } else {
        None
    }
}

/// Apply or restore the preview correction once the glTF materials are loaded.
pub fn apply_preview_material_fix(
    ready: Res<crate::SceneReady>,
    mut fix: ResMut<PreviewMaterialFix>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    images: Res<Assets<Image>>,
    used: Query<&MeshMaterial3d<StandardMaterial>, Without<SceneProp>>,
) {
    if !ready.0 || fix.applied {
        return;
    }
    if !fix.enabled {
        for (id, (alpha, cull)) in fix.backups.drain() {
            if let Some(mat) = materials.get_mut(id) {
                mat.alpha_mode = alpha;
                mat.cull_mode = cull;
            }
        }
        fix.applied = true;
        return;
    }

    let mut n = 0;
    for handle in used.iter() {
        let id = handle.id();
        let Some(mat) = materials.get(id) else {
            // Texture/material not ready this frame; try again.
            return;
        };
        let Some(new_mode) = corrected_alpha_mode(mat, &images) else {
            continue;
        };
        if !fix.backups.contains_key(&id) {
            fix.backups.insert(id, (mat.alpha_mode, mat.cull_mode));
        }
        if let Some(mat) = materials.get_mut(id) {
            mat.alpha_mode = new_mode;
            if matches!(new_mode, AlphaMode::Opaque) {
                mat.cull_mode = Some(Face::Back);
            }
            n += 1;
        }
    }
    fix.applied = true;
    if n > 0 {
        info!("preview material fix: set {n} opaque-but-exported-as-blend material(s) to Opaque");
    }
}

#[cfg(test)]
mod tests {
    use super::transparent_fraction;
    use bevy::prelude::*;
    use bevy::render::render_resource::{
        Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    };

    fn rgba_image(pixels: Vec<[u8; 4]>) -> Image {
        let n = pixels.len() as u32;
        Image {
            data: Some(pixels.into_iter().flatten().collect()),
            texture_descriptor: TextureDescriptor {
                label: None,
                size: Extent3d {
                    width: n,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            ..default()
        }
    }

    #[test]
    fn rgb_like_pixels_are_opaque() {
        let img = rgba_image(vec![[200, 150, 120, 255]; 8]);
        assert_eq!(transparent_fraction(&img), Some(0.0));
    }

    #[test]
    fn eye_highlight_circle_is_not_treated_as_opaque() {
        // 1 of 64 texels transparent (~1.6%), like brown_eye's cornea/highlight.
        let mut px = vec![[180, 180, 180, 255]; 64];
        px[0] = [182, 195, 255, 0];
        let img = rgba_image(px);
        let f = transparent_fraction(&img).unwrap();
        assert!(f > 0.0, "{f}");
        assert!(f > 0.0, "cornea/highlight alpha must keep the material blended");
    }

    #[test]
    fn teeth_like_coverage_stays_above_threshold() {
        let mut px = vec![[255, 255, 255, 255]; 10];
        for p in px.iter_mut().take(5) {
            p[3] = 0;
        }
        let img = rgba_image(px);
        assert!((transparent_fraction(&img).unwrap() - 0.5).abs() < 1e-6);
    }
}
