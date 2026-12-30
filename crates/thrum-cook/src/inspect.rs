//! Read-only capability reporting and local content inspection.
//!
//! Reports every authoring source the installed cooker accepts (straight from [`crate::cooker`])
//! and inspects local models (`.gltf`, `.glb`), rigs with clips (`.thanim`), and instance lists
//! (`*.instances.json`) without modifying any file on disk, reaching the network, or running any
//! external tool.

pub(crate) mod model;
pub(crate) mod records;

pub use model::{MaterialSummary, MeshInspection};
pub use records::{Bounds3, ClipSummary, Extent3, InspectError, MissingInput, RigInspection};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

use serde::{Deserialize, Serialize};

use crate::cooker::{CookerCapabilities, ProductSpec, classify_source, supported_sources};

/// Filename suffix for local instance list files.
pub const INSTANCE_LIST_SUFFIX: &str = ".instances.json";

/// Instance count grouped by referenced asset name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstanceAssetCount {
    /// Referenced asset path.
    pub asset: String,
    /// Number of instances referencing this asset.
    pub count: usize,
}

/// Read-only inspection summary for a `*.instances.json` patch of instances.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InstanceListInspection {
    /// Instance list schema version.
    pub version: u32,
    /// Total number of placed instances.
    pub instance_count: usize,
    /// Spatial extent covered by instance positions, or `None` if empty.
    pub extent: Option<Extent3>,
    /// Distinct assets referenced by instances, with counts.
    pub assets: Vec<InstanceAssetCount>,
}

/// Basic inspection summary for a cookable source format without a dedicated structural inspector.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceSummary {
    /// File size in bytes.
    pub byte_len: u64,
}

/// Kind-specific inspection payload.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InspectDetails {
    /// Static glTF/GLB model summary.
    Mesh(Box<MeshInspection>),
    /// `.thanim` rig and clip summary.
    AnimationRig(RigInspection),
    /// `*.instances.json` instance patch summary.
    InstanceList(InstanceListInspection),
    /// Generic cookable source summary.
    Source(SourceSummary),
}

/// Complete read-only inspection report for one local file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InspectReport {
    /// Inspected file path.
    pub path: String,
    /// Source kind identifier.
    pub kind: &'static str,
    /// Whether the installed cooker accepts this file directly.
    pub cookable: bool,
    /// Cooked products and recipe versions produced from this file (empty when inspect-only).
    pub produces: Vec<ProductSpec>,
    /// Structured inspection details.
    pub details: InspectDetails,
}

/// One format that [`inspect_path`] can inspect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InspectableSpec {
    /// Source kind identifier.
    pub kind: &'static str,
    /// Filename patterns matched by the inspector.
    pub patterns: &'static [&'static str],
    /// Whether the installed cooker also cooks this format.
    pub cookable: bool,
}

/// Combined capability report for what the installed tool can cook and inspect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContentCapabilities {
    /// Installed cooker capabilities and canonical source list.
    pub cooker: CookerCapabilities,
    /// Formats accepted by local inspection.
    pub inspectable: Vec<InspectableSpec>,
}

/// Return what the installed cooker can cook and what local files can be inspected.
#[must_use]
pub fn capabilities() -> ContentCapabilities {
    let cooker = crate::cooker::capabilities();
    let mut inspectable: Vec<InspectableSpec> = cooker
        .sources
        .iter()
        .map(|spec| InspectableSpec {
            kind: spec.kind,
            patterns: spec.patterns,
            cookable: true,
        })
        .collect();
    inspectable.push(InspectableSpec {
        kind: "instance_list",
        patterns: &["*.instances.json"],
        cookable: false,
    });
    ContentCapabilities {
        cooker,
        inspectable,
    }
}

/// Check whether `path` is a local instance list (`*.instances.json`).
#[must_use]
pub fn is_instance_list(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(INSTANCE_LIST_SUFFIX))
}

/// What the disk says of the file at `path`.
pub(crate) fn file(path: &Path) -> Result<fs::Metadata, InspectError> {
    let metadata = fs::metadata(path).map_err(|source| InspectError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.is_file() {
        return Ok(metadata);
    }
    Err(InspectError::InvalidSource {
        path: path.to_path_buf(),
        reason: "path is not a file".into(),
    })
}

fn unsupported(path: &Path) -> InspectError {
    let format = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| format!(".{ext}"))
        .or_else(|| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "<unknown>".into());
    let supported_cooker_formats: Vec<String> = supported_sources()
        .into_iter()
        .flat_map(|source| source.patterns.iter().map(|&p| p.to_owned()))
        .collect();
    let mut supported_inspect_formats = supported_cooker_formats.clone();
    supported_inspect_formats.push(format!("*{INSTANCE_LIST_SUFFIX}"));
    InspectError::UnsupportedFormat {
        path: path.to_path_buf(),
        format,
        supported_cooker_formats,
        supported_inspect_formats,
    }
}

/// Inspect a local content file without modifying any file on disk.
///
/// # Errors
/// Returns [`InspectError`] when the file cannot be read, has an unsupported format, references
/// missing local inputs, or fails content validation.
pub fn inspect_path(path: &Path) -> Result<InspectReport, InspectError> {
    let metadata = file(path)?;

    if is_instance_list(path) {
        let details = inspect_instance_list(path)?;
        return Ok(InspectReport {
            path: path.display().to_string(),
            kind: "instance_list",
            cookable: false,
            produces: Vec::new(),
            details: InspectDetails::InstanceList(details),
        });
    }

    let spec = classify_source(path).ok_or_else(|| unsupported(path))?;

    let details = match spec.kind {
        "mesh" => InspectDetails::Mesh(Box::new(model::inspect(path)?)),
        "animation_rig" => InspectDetails::AnimationRig(crate::animation::inspect(path)?),
        _ => InspectDetails::Source(SourceSummary {
            byte_len: metadata.len(),
        }),
    };

    Ok(InspectReport {
        path: path.display().to_string(),
        kind: spec.kind,
        cookable: true,
        produces: spec.produces,
        details,
    })
}

const fn default_instance_list_version() -> u32 {
    1
}

const fn default_rotation() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

const fn default_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceListSource {
    #[serde(default = "default_instance_list_version")]
    version: u32,
    instances: Vec<InstanceEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceEntry {
    id: String,
    #[serde(default)]
    asset: Option<String>,
    position: [f32; 3],
    #[serde(default = "default_rotation")]
    rotation: [f32; 4],
    #[serde(default = "default_scale")]
    scale: [f32; 3],
}

fn inspect_instance_list(path: &Path) -> Result<InstanceListInspection, InspectError> {
    let bytes = fs::read(path).map_err(|source| InspectError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let source: InstanceListSource =
        serde_json::from_slice(&bytes).map_err(|error| InspectError::InvalidSource {
            path: path.to_path_buf(),
            reason: format!("instance list JSON: {error}"),
        })?;

    let base_dir = path.parent().unwrap_or_else(|| Path::new(""));
    let mut missing = Vec::new();
    let mut asset_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut positions = Vec::with_capacity(source.instances.len());

    for (index, instance) in source.instances.iter().enumerate() {
        if instance.id.is_empty() {
            return Err(InspectError::InvalidSource {
                path: path.to_path_buf(),
                reason: format!("instance {index} has an empty id"),
            });
        }
        if !instance.position.iter().all(|v| v.is_finite())
            || !instance.rotation.iter().all(|v| v.is_finite())
            || !instance.scale.iter().all(|v| v.is_finite())
        {
            return Err(InspectError::InvalidSource {
                path: path.to_path_buf(),
                reason: format!("instance {index} has non-finite transform values"),
            });
        }
        positions.push(instance.position);
        if let Some(asset) = &instance.asset {
            *asset_counts.entry(asset.clone()).or_default() += 1;
            let rel = Path::new(asset);
            let outside = rel
                .components()
                .any(|component| !matches!(component, Component::Normal(_)));
            if outside || !base_dir.join(rel).is_file() {
                let entry = MissingInput {
                    kind: "asset".into(),
                    path: asset.clone(),
                };
                if !missing.contains(&entry) {
                    missing.push(entry);
                }
            }
        }
    }

    if !missing.is_empty() {
        return Err(InspectError::MissingInputs {
            path: path.to_path_buf(),
            missing,
        });
    }

    let extent = Bounds3::from_points(positions).map(|bounds| Extent3 {
        min: bounds.min,
        max: bounds.max,
        size: [
            bounds.max[0] - bounds.min[0],
            bounds.max[1] - bounds.min[1],
            bounds.max[2] - bounds.min[2],
        ],
    });

    let assets = asset_counts
        .into_iter()
        .map(|(asset, count)| InstanceAssetCount { asset, count })
        .collect();

    Ok(InstanceListInspection {
        version: source.version,
        instance_count: source.instances.len(),
        extent,
        assets,
    })
}
