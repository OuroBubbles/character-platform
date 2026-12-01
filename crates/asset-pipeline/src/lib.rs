//! Bevy-free importer entry: classify a source, and for `.blend` / `.fbx`
//! spawn official Blender headless as an external process.
//!
//! Blender is never embedded. glTF / GLB / VRM load through
//! `character-import-gltf` without conversion.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use character_core::{grade_from_asset, AssetCatalog, AssetKind, CatalogEntry, CatalogOrigin, CharacterAsset};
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


/// Known converted runtime for a retained source, when one already exists.
/// This is a project convention, not a silent substitution of the accepted
/// sample `data/samples/MPFB2-Adult.glb`.
pub fn companion_runtime(root: &Path, source: &Path) -> Option<PathBuf> {
    let kind = classify_path(source);
    let stem = source.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if stem != "MPFB2-Adult" {
        return None;
    }
    let dest = match kind {
        SourceKind::Fbx => root.join("data/generated/MPFB2-Adult-from-fbx.glb"),
        SourceKind::Blend => root.join("data/generated/MPFB2-Adult-from-blend.glb"),
        _ => return None,
    };
    dest.is_file().then_some(dest)
}

fn origin_of(rel: &Path) -> Option<CatalogOrigin> {
    let first = rel.components().next()?.as_os_str().to_str()?;
    match first {
        "samples" => Some(CatalogOrigin::Sample),
        "generated" => Some(CatalogOrigin::Generated),
        "sources" => Some(CatalogOrigin::Source),
        _ => None,
    }
}

fn is_character_file(path: &Path) -> bool {
    matches!(
        classify_path(path),
        SourceKind::Gltf | SourceKind::Vrm | SourceKind::Blend | SourceKind::Fbx
    )
}

fn list_dir(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return files;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if is_character_file(&p) {
            files.push(p);
        }
    }
    files.sort();
    files
}

fn make_id(origin: CatalogOrigin, path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("asset");
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match (origin, stem, ext.as_str()) {
        (CatalogOrigin::Sample, "Vita", _) => "vita".into(),
        (CatalogOrigin::Sample, "MPFB2-Adult", _) => "mpfb2".into(),
        (CatalogOrigin::Generated, "MPFB2-Adult-body-shapes", _) => "mpfb2-body-shapes".into(),
        (CatalogOrigin::Generated, "MPFB2-Adult-from-fbx", _) => "mpfb2-from-fbx".into(),
        (CatalogOrigin::Generated, "MPFB2-Adult-from-blend", _) => "mpfb2-from-blend".into(),
        (CatalogOrigin::Generated, "Rain", _) => "rain".into(),
        (CatalogOrigin::Generated, "Rocketbox-Male_Adult_04", _) => "rocketbox-male-adult-04".into(),
        (CatalogOrigin::Source, "MPFB2-Adult", "fbx") => "mpfb2-source-fbx".into(),
        (CatalogOrigin::Source, "MPFB2-Adult", "blend") => "mpfb2-source-blend".into(),
        (CatalogOrigin::Source, _, _) => format!("source-{stem}.{ext}"),
        (CatalogOrigin::Generated, _, _) => format!("generated-{stem}"),
        (CatalogOrigin::Sample, _, _) => format!("sample-{stem}"),
    }
}

fn inspect_grade(path: &Path) -> Option<character_core::AssetCapability> {
    match import_gltf(path) {
        Ok(asset) => Some(grade_from_asset(&asset)),
        Err(_) => None,
    }
}

/// Enumerate project character assets under `data/samples`, `data/generated`,
/// and `data/sources`. This is not a general filesystem picker.
///
/// `.blend` / `.fbx` sources are listed as their own type. When a converted
/// companion GLB already exists it is used only to inspect the grade and as
/// the reusable runtime path — never the accepted sample GLB.
pub fn scan_project_catalog(root: &Path) -> Result<AssetCatalog, PipelineError> {
    let data = root.join("data");
    if !data.is_dir() {
        return Err(PipelineError::Message(format!(
            "project data dir missing: {}",
            data.display()
        )));
    }
    let mut files = Vec::new();
    for sub in ["samples", "generated", "sources"] {
        files.extend(list_dir(&data.join(sub)));
    }

    let mut entries = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&data).unwrap_or(&path);
        let Some(origin) = origin_of(rel) else {
            continue;
        };
        let kind = match classify_path(&path) {
            SourceKind::Gltf => AssetKind::Gltf,
            SourceKind::Vrm => AssetKind::Vrm,
            SourceKind::Blend => AssetKind::Blend,
            SourceKind::Fbx => AssetKind::Fbx,
            SourceKind::Unknown => continue,
        };
        let source = path.canonicalize().unwrap_or(path.clone());
        let runtime = if kind.needs_conversion() {
            companion_runtime(root, &source)
        } else {
            None
        };
        // Never inspect a source by pointing at the accepted sample.
        if let Some(rt) = runtime.as_ref() {
            let accepted = root.join("data/samples/MPFB2-Adult.glb");
            if let (Ok(a), Ok(b)) = (rt.canonicalize(), accepted.canonicalize()) {
                if a == b {
                    return Err(PipelineError::Message(
                        "refusing to treat the accepted MPFB2-Adult.glb sample as a converted runtime".into(),
                    ));
                }
            }
        }
        let inspect = runtime.as_deref().unwrap_or(source.as_path());
        let capability = if kind.needs_conversion() && runtime.is_none() {
            None
        } else {
            inspect_grade(inspect)
        };
        let display = source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("asset")
            .to_string();
        entries.push(CatalogEntry {
            id: make_id(origin, &source),
            display_name: display,
            source_path: source,
            kind,
            origin,
            capability,
            runtime_path: runtime,
        });
    }
    Ok(AssetCatalog::new(entries))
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

    #[test]
    fn scan_project_catalog_lists_samples_generated_and_sources() {
        let root = find_repo_root().expect("repo root");
        let cat = scan_project_catalog(&root).expect("scan");
        let ids = cat.ids();
        for want in [
            "vita",
            "mpfb2",
            "mpfb2-body-shapes",
            "mpfb2-from-fbx",
            "mpfb2-from-blend",
            "mpfb2-source-fbx",
            "mpfb2-source-blend",
            "rain",
            "rocketbox-male-adult-04",
        ] {
            assert!(ids.contains(&want), "missing {want} in {ids:?}");
        }
        let rain = cat.entries.iter().find(|e| e.id == "rain").unwrap();
        assert_eq!(rain.kind, AssetKind::Gltf);
        assert_eq!(rain.origin, CatalogOrigin::Generated);
        assert_eq!(rain.display_name, "Rain.glb");
        assert!(
            rain.capability == Some(character_core::AssetCapability::Skinned)
                || rain.capability == Some(character_core::AssetCapability::Animated)
                || rain.capability == Some(character_core::AssetCapability::Interactive),
            "Rain grade {:?}",
            rain.capability
        );
        assert_ne!(
            rain.capability,
            Some(character_core::AssetCapability::AdvancedPhysics)
        );
        let rb = cat
            .entries
            .iter()
            .find(|e| e.id == "rocketbox-male-adult-04")
            .unwrap();
        assert_eq!(rb.kind, AssetKind::Gltf);
        assert_eq!(rb.origin, CatalogOrigin::Generated);
        assert_eq!(rb.display_name, "Rocketbox-Male_Adult_04.glb");
        assert!(
            rb.capability == Some(character_core::AssetCapability::Skinned)
                || rb.capability == Some(character_core::AssetCapability::Animated)
                || rb.capability == Some(character_core::AssetCapability::Interactive),
            "Rocketbox grade {:?}",
            rb.capability
        );
        assert_ne!(
            rb.capability,
            Some(character_core::AssetCapability::AdvancedPhysics)
        );
        let vita = cat.entries.iter().find(|e| e.id == "vita").unwrap();
        assert_eq!(vita.kind, AssetKind::Vrm);
        assert_eq!(vita.origin, CatalogOrigin::Sample);
        assert!(matches!(
            vita.capability,
            Some(character_core::AssetCapability::Animated)
                | Some(character_core::AssetCapability::Interactive)
        ));
        assert_ne!(vita.capability, Some(character_core::AssetCapability::AdvancedPhysics));

        let mpfb2 = cat.entries.iter().find(|e| e.id == "mpfb2").unwrap();
        assert_eq!(mpfb2.kind, AssetKind::Gltf);
        assert_eq!(mpfb2.origin, CatalogOrigin::Sample);
        assert!(matches!(
            mpfb2.capability,
            Some(character_core::AssetCapability::Animated)
                | Some(character_core::AssetCapability::Interactive)
        ));

        let fbx_gen = cat.entries.iter().find(|e| e.id == "mpfb2-from-fbx").unwrap();
        assert_eq!(fbx_gen.origin, CatalogOrigin::Generated);
        assert!(
            fbx_gen.capability
                == Some(character_core::AssetCapability::Skinned)
                || fbx_gen.capability
                    == Some(character_core::AssetCapability::Animated)
                || fbx_gen.capability
                    == Some(character_core::AssetCapability::Interactive),
            "converted GLB grade {:?}",
            fbx_gen.capability
        );
        assert_ne!(
            fbx_gen.capability,
            Some(character_core::AssetCapability::AdvancedPhysics)
        );

        let src = cat.entries.iter().find(|e| e.id == "mpfb2-source-fbx").unwrap();
        assert_eq!(src.kind, AssetKind::Fbx);
        assert_eq!(src.origin, CatalogOrigin::Source);
        let rt = src.runtime_path.as_ref().expect("companion runtime");
        assert!(rt.ends_with("MPFB2-Adult-from-fbx.glb"), "{}", rt.display());
        assert!(!rt.ends_with("data/samples/MPFB2-Adult.glb"));
        // Grade comes from the converted companion, not from inventing one.
        assert!(src.capability.is_some());
    }
}
