//! Bevy-free importer entry: classify a source, and for `.blend` / `.fbx`
//! spawn official Blender headless as an external process.
//!
//! Blender is never embedded. glTF / GLB / VRM load through
//! `character-import-gltf` without conversion.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use character_core::CharacterAsset;
use character_import_gltf::{import_gltf, ImportError};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Official 4.5.17 LTS binary on this box. `/workspace/tools/blender` is a
/// *directory* symlink, not the executable — do not use that path as-is.
pub const DEFAULT_BLENDER: &str = "/workspace/tools/blender-4.5.17-linux-x64/blender";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Gltf,
    Vrm,
    Blend,
    Fbx,
    Unknown,
}

impl SourceKind {
    pub fn needs_blender(self) -> bool {
        matches!(self, Self::Blend | Self::Fbx)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gltf => "gltf",
            Self::Vrm => "vrm",
            Self::Blend => "blend",
            Self::Fbx => "fbx",
            Self::Unknown => "unknown",
        }
    }
}

pub fn classify_path(path: &Path) -> SourceKind {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "gltf" | "glb" => SourceKind::Gltf,
        "vrm" => SourceKind::Vrm,
        "blend" => SourceKind::Blend,
        "fbx" => SourceKind::Fbx,
        _ => SourceKind::Unknown,
    }
}

pub fn blender_binary() -> PathBuf {
    std::env::var_os("CHARACTER_BLENDER")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BLENDER))
}

pub fn find_repo_root() -> Option<PathBuf> {
    let mut cands = Vec::new();
    cands.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    if let Ok(cwd) = std::env::current_dir() {
        let mut p = cwd;
        for _ in 0..8 {
            cands.push(p.clone());
            if !p.pop() {
                break;
            }
        }
    }
    cands.into_iter().find(|root| root.join("blender/convert_to_glb.py").is_file())
}

pub fn convert_script() -> Result<PathBuf, PipelineError> {
    let root = find_repo_root().ok_or_else(|| {
        PipelineError::Message("cannot locate blender/convert_to_glb.py from cwd or crate path".into())
    })?;
    Ok(root.join("blender/convert_to_glb.py"))
}

pub fn default_userdata() -> Option<PathBuf> {
    find_repo_root().map(|r| r.join("tools/blender-userdata"))
}

#[derive(Debug, Error)]
pub enum PipelineError {
    #[error("unsupported source type for {0}")]
    Unsupported(String),
    #[error("source missing: {0}")]
    MissingSource(String),
    #[error("Blender binary not executable: {0}")]
    BlenderMissing(String),
    #[error("Blender conversion failed (status {status}): {detail}")]
    ConvertFailed { status: String, detail: String },
    #[error("{0}")]
    Message(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Import(#[from] ImportError),
}

#[derive(Debug, Clone)]
pub struct ConvertRequest {
    pub source: PathBuf,
    pub output: PathBuf,
    pub report: PathBuf,
    pub force: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreparedAsset {
    pub source: PathBuf,
    pub kind: SourceKind,
    pub runtime_glb: PathBuf,
    pub report: Option<PathBuf>,
    pub converted: bool,
    pub reused_existing: bool,
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Classify `source` and produce a runtime GLB path.
///
/// glTF / GLB / VRM are used as-is. `.blend` / `.fbx` are converted by
/// spawning official Blender (`--background --python`). If `output` already
/// exists and is newer than `source`, conversion is skipped unless `force`.
pub fn prepare_runtime_asset(req: &ConvertRequest) -> Result<PreparedAsset, PipelineError> {
    let source = if req.source.exists() {
        req.source.canonicalize().unwrap_or_else(|_| req.source.clone())
    } else {
        return Err(PipelineError::MissingSource(req.source.display().to_string()));
    };
    let kind = classify_path(&source);
    match kind {
        SourceKind::Unknown => {
            Err(PipelineError::Unsupported(source.display().to_string()))
        }
        SourceKind::Gltf | SourceKind::Vrm => Ok(PreparedAsset {
            source,
            kind,
            runtime_glb: req.output.clone(), // caller may ignore and load source
            report: None,
            converted: false,
            reused_existing: false,
        }),
        SourceKind::Blend | SourceKind::Fbx => {
            convert_with_blender(&source, kind, req)
        }
    }
}

pub fn convert_with_blender(
    source: &Path,
    kind: SourceKind,
    req: &ConvertRequest,
) -> Result<PreparedAsset, PipelineError> {
    if let Some(parent) = req.output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(parent) = req.report.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let reusable = !req.force
        && req.output.is_file()
        && req.report.is_file()
        && mtime(&req.output).is_some()
        && mtime(source).is_some()
        && mtime(&req.output) >= mtime(source);

    if reusable {
        return Ok(PreparedAsset {
            source: source.to_path_buf(),
            kind,
            runtime_glb: req.output.clone(),
            report: Some(req.report.clone()),
            converted: false,
            reused_existing: true,
        });
    }

    let blender = blender_binary();
    if !blender.is_file() {
        return Err(PipelineError::BlenderMissing(blender.display().to_string()));
    }
    let script = convert_script()?;

    let mut cmd = Command::new(&blender);
    cmd.arg("--background")
        .arg("--python")
        .arg(&script)
        .arg("--")
        .arg("--source")
        .arg(source)
        .arg("--out")
        .arg(&req.output)
        .arg("--report")
        .arg(&req.report);
    if let Some(userdata) = default_userdata() {
        if userdata.is_dir() {
            cmd.env("BLENDER_USER_RESOURCES", userdata);
        }
    }

    let output = cmd.output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = format!("{stdout}\n{stderr}");
    if !output.status.success() {
        let tail: String = detail
            .lines()
            .rev()
            .take(40)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        return Err(PipelineError::ConvertFailed {
            status: output.status.to_string(),
            detail: tail,
        });
    }
    if !req.output.is_file() {
        return Err(PipelineError::Message(format!(
            "Blender reported success but {} was not written",
            req.output.display()
        )));
    }
    Ok(PreparedAsset {
        source: source.to_path_buf(),
        kind,
        runtime_glb: req.output.clone(),
        report: Some(req.report.clone()),
        converted: true,
        reused_existing: false,
    })
}

/// Import a prepared runtime GLB (or a native glTF/VRM source) into core types.
pub fn import_prepared(prepared: &PreparedAsset) -> Result<CharacterAsset, PipelineError> {
    let path = if prepared.kind.needs_blender() {
        &prepared.runtime_glb
    } else {
        &prepared.source
    };
    Ok(import_gltf(path)?)
}

/// Convenience: classify, convert if needed, and import.
pub fn import_source(
    source: &Path,
    output_glb: &Path,
    report: &Path,
    force: bool,
) -> Result<(PreparedAsset, CharacterAsset), PipelineError> {
    let prepared = prepare_runtime_asset(&ConvertRequest {
        source: source.to_path_buf(),
        output: output_glb.to_path_buf(),
        report: report.to_path_buf(),
        force,
    })?;
    let asset = import_prepared(&prepared)?;
    Ok((prepared, asset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_extensions() {
        assert_eq!(classify_path(Path::new("a.glb")), SourceKind::Gltf);
        assert_eq!(classify_path(Path::new("a.GLTF")), SourceKind::Gltf);
        assert_eq!(classify_path(Path::new("Vita.vrm")), SourceKind::Vrm);
        assert_eq!(classify_path(Path::new("x.blend")), SourceKind::Blend);
        assert_eq!(classify_path(Path::new("x.FBX")), SourceKind::Fbx);
        assert_eq!(classify_path(Path::new("x.txt")), SourceKind::Unknown);
        assert!(SourceKind::Fbx.needs_blender());
        assert!(!SourceKind::Gltf.needs_blender());
        assert!(!SourceKind::Vrm.needs_blender());
    }

    #[test]
    fn default_blender_path_is_the_official_binary() {
        // The env override is tested only when unset so this run stays deterministic
        // if the caller already exported CHARACTER_BLENDER (this box does not).
        let path = blender_binary();
        if std::env::var_os("CHARACTER_BLENDER").is_none() {
            assert_eq!(path, PathBuf::from(DEFAULT_BLENDER));
        }
        // The documented default must be a file, not the /workspace/tools/blender directory.
        assert!(
            !DEFAULT_BLENDER.ends_with("/tools/blender"),
            "DEFAULT_BLENDER must not be the directory symlink"
        );
    }

    #[test]
    fn convert_script_is_located() {
        let script = convert_script().expect("repo root with convert_to_glb.py");
        assert!(script.is_file(), "{}", script.display());
    }
}
