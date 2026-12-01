//! Emit a Bevy-free writeback JSON document for an accepted clip.
//!
//! Default: authored `arm_wave` on the official MPFB2 adult sample. The JSON
//! is consumed by `blender/writeback_arm_wave.py`; this binary does not
//! invoke Blender itself.

use std::path::PathBuf;

use character_core::{writeback_document, WRITEBACK_FPS};
use character_import_gltf::import_gltf;

fn repo_default_asset() -> PathBuf {
    let cands = [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/samples/MPFB2-Adult.glb"),
        PathBuf::from("data/samples/MPFB2-Adult.glb"),
    ];
    for c in cands {
        if c.exists() {
            return c;
        }
    }
    PathBuf::from("data/samples/MPFB2-Adult.glb")
}

fn main() {
    let mut asset = repo_default_asset();
    let mut out: Option<PathBuf> = None;
    let mut clip_name = "arm_wave".to_string();
    let mut fps = WRITEBACK_FPS;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--asset" => {
                asset = PathBuf::from(args.next().expect("--asset needs a path"));
            }
            "--out" => {
                out = Some(PathBuf::from(args.next().expect("--out needs a path")));
            }
            "--clip" => {
                clip_name = args.next().expect("--clip needs a name");
            }
            "--fps" => {
                fps = args
                    .next()
                    .expect("--fps needs a number")
                    .parse()
                    .expect("fps must be an integer");
            }
            "-h" | "--help" => {
                eprintln!(
                    "writeback-clip — emit JSON for one-way Blender animation writeback\n\
                     \n  writeback-clip [--asset PATH] [--clip arm_wave] [--fps 60] --out FILE.json\n"
                );
                return;
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    let out = out.unwrap_or_else(|| {
        eprintln!("--out is required");
        std::process::exit(2);
    });
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    eprintln!("writeback-clip: importing {}", asset.display());
    let imported = import_gltf(&asset).unwrap_or_else(|e| {
        eprintln!("import failed: {e}");
        std::process::exit(1);
    });
    let clip = imported.animation(&clip_name).cloned().unwrap_or_else(|| {
        eprintln!(
            "no clip named '{clip_name}' on {} (available: {:?})",
            asset.display(),
            imported
                .animations
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
        );
        std::process::exit(1);
    });
    let doc = writeback_document(&imported.skeleton, &clip, fps);
    eprintln!(
        "writeback-clip: {} {:.2}s fps={} hand_l y rest {:.3} mid@{:.2}s {:.3} peak@{:.2}s {:.3} (dy {:.1} cm, {} frames)",
        doc.clip,
        doc.duration,
        doc.fps,
        doc.expected.hand_l_rest_y,
        doc.mid_time,
        doc.expected.hand_l_mid_y,
        doc.peak_time,
        doc.expected.hand_l_peak_y,
        doc.expected.hand_l_peak_dy * 100.0,
        doc.frames.len()
    );
    if doc.expected.hand_l_peak_dy < 0.25 {
        eprintln!(
            "refusing to write a half-raise (dy {:.3} m)",
            doc.expected.hand_l_peak_dy
        );
        std::process::exit(1);
    }
    let json = serde_json::to_string_pretty(&doc).expect("serialize writeback document");
    std::fs::write(&out, json).unwrap_or_else(|e| {
        eprintln!("write {}: {e}", out.display());
        std::process::exit(1);
    });
    eprintln!("wrote {}", out.display());
}
