//! Official Rocketbox Male_Adult_04 first-cut physics / interaction
//! (Prototype 001 / Stage 2).
//!
//! Reuses the existing Bevy-free humanoid / rigid-proxy / PD / stance /
//! anim-track path already accepted on Vita, MPFB2, and Rain. Rigid proxies
//! are generated from official `Bip01` bones already aliased in
//! character-core; this module does not invent bones, clothing, morphs, or
//! textures, and it does not add a second solver.
//!
//! Official stills default to a scratch folder so accepted preview folders
//! (including p001-view-rocketbox, p001-view-rain-physics, and p001-anim-r2)
//! are not overwritten.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::anim_track;

pub struct RocketboxPhysicsOptions {
    pub asset: PathBuf,
    pub out: PathBuf,
    pub render: bool,
    pub hz: u32,
}

#[derive(Serialize)]
struct RocketboxPhysicsReport {
    command: String,
    method: String,
    asset: String,
    character: String,
    credit: String,
    license: String,
    official_page: String,
    physics_path: String,
    notes: Vec<String>,
}

pub fn run(opts: RocketboxPhysicsOptions) -> Result<()> {
    std::fs::create_dir_all(&opts.out)?;
    let asset_path = opts
        .asset
        .canonicalize()
        .unwrap_or_else(|_| opts.asset.clone());
    anyhow::ensure!(
        asset_path.exists(),
        "Rocketbox runtime missing: {} (run scripts/export-rocketbox.sh)",
        asset_path.display()
    );
    let name = asset_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    anyhow::ensure!(
        name != "MPFB2-Adult.glb"
            && name != "Vita.vrm"
            && name != "MPFB2-Adult-body-shapes.glb"
            && name != "MPFB2-Adult-face-shapes.glb"
            && name != "Rain.glb",
        "view-rocketbox-physics refuses to load accepted/derived file {}",
        asset_path.display()
    );

    eprintln!(
        "view-rocketbox-physics: running the existing anim-track PD / stance / grab path on {}",
        asset_path.display()
    );
    // Official rest is an A-pose. Hands sit slightly in +Z, so the default
    // P001 camera (three-quarter on +Z) sees the front, same as the accepted
    // view-rocketbox three-quarter stills. vita_front_camera stays off.
    anim_track::run(anim_track::AnimRunOptions {
        asset: asset_path.clone(),
        out: opts.out.clone(),
        render: opts.render,
        hz: opts.hz,
        vita_front_camera: false,
    })?;

    if opts.render {
        let compares = [
            (
                "00-anim-only-wave.png",
                "02-physics-track-wave.png",
                "08-compare-anim-vs-physics-wave.png",
                "anim-only wave (kinematic, not this slice)",
                "PD-tracked wave (physics pose skins the mesh)",
            ),
            (
                "01-physics-track-rest.png",
                "03-motors-off-during-wave.png",
                "09-compare-hold-vs-motors-off.png",
                "quiet standing under gravity (PD + stance)",
                "motors off, gravity still on",
            ),
        ];
        for (left, right, dest, llabel, rlabel) in compares {
            let lp = opts.out.join(left);
            let rp = opts.out.join(right);
            if lp.is_file() && rp.is_file() {
                composite_side_by_side(&lp, &rp, &opts.out.join(dest), llabel, rlabel)?;
            }
        }
    }

    let report = RocketboxPhysicsReport {
        command: "view-rocketbox-physics".into(),
        method: "Existing Prototype 001 anim-track path: import_gltf → generate_humanoid_mapped from official Bip01 aliases → Rapier rigid proxies → joint-space PD + stance under gravity → PointerGrab spring-joint-to-kinematic-target. Skinning uses the physics pose only; no skinning blend, no IK ragdoll, no XPBD/FEM, no L3.".into(),
        asset: asset_path.to_string_lossy().into(),
        character: "Male_Adult_04".into(),
        credit: "Copyright (c) 2020 Microsoft".into(),
        license: "MIT".into(),
        official_page: "https://github.com/microsoft/Microsoft-Rocketbox".into(),
        physics_path: "targets_from_clip → joint PD motors + stance; grab is an extra spring joint; wrist rigid bodies are never teleported".into(),
        notes: vec![
            "First-cut single-character physics / interaction for official Microsoft Rocketbox Male_Adult_04.".into(),
            "Maps into the existing Bevy-free humanoid / rigid-proxy / PD / stance path already accepted on Vita, MPFB2, and Rain.".into(),
            "Official rest is an A-pose (honest bind). Standing stills are A-pose under gravity, not a kinematic view-rocketbox raise.".into(),
            "Software-GL softness on official stills is a named leftover, not a fail.".into(),
            "Does not overwrite p001-view-rocketbox, p001-view-rain-physics, or other accepted preview folders.".into(),
        ],
    };
    std::fs::write(
        opts.out.join("rocketbox-physics-report.json"),
        serde_json::to_string_pretty(&report)?,
    )
    .with_context(|| {
        format!(
            "write {}",
            opts.out.join("rocketbox-physics-report.json").display()
        )
    })?;
    Ok(())
}

fn composite_side_by_side(
    left: &Path,
    right: &Path,
    out: &Path,
    left_label: &str,
    right_label: &str,
) -> Result<()> {
    const SCRIPT: &str = r#"
import sys
from PIL import Image, ImageDraw, ImageFont
left_path, right_path, out, left_label, right_label = sys.argv[1:6]
left = Image.open(left_path).convert("RGB")
right = Image.open(right_path).convert("RGB")
h = max(left.height, right.height)
w = left.width + right.width
canvas = Image.new("RGB", (w, h + 36), (28, 30, 36))
canvas.paste(left, (0, 36))
canvas.paste(right, (left.width, 36))
draw = ImageDraw.Draw(canvas)
try:
    font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 18)
except Exception:
    font = ImageFont.load_default()
draw.text((12, 8), left_label, fill=(230, 230, 230), font=font)
draw.text((left.width + 12, 8), right_label, fill=(230, 230, 230), font=font)
canvas.save(out)
"#;
    let status = std::process::Command::new("python3")
        .args([
            "-c",
            SCRIPT,
            &left.to_string_lossy(),
            &right.to_string_lossy(),
            &out.to_string_lossy(),
            left_label,
            right_label,
        ])
        .status()
        .context("python3 composite")?;
    anyhow::ensure!(status.success(), "composite failed for {}", out.display());
    Ok(())
}
