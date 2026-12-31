//! Supported source and product specifications for the asset cooker.

use super::identity;
use crate::{audio, font, sheet, soil};
use std::path::Path;
use thrum_asset::ProductKind;

pub(super) const MESH_EXTENSIONS: &[&str] = &["gltf", "glb"];
pub(super) const TEXTURE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg"];
pub(super) const VOLUME_EXTENSIONS: &[&str] = &["tvol"];
pub(super) const SOUND_EXTENSIONS: &[&str] = &["wav", "ogg"];
pub(super) const ANIMATION_EXTENSION: &str = "thanim";
pub(super) const LOCOMOTION_EXTENSION: &str = "thloco";
pub(super) const RAGDOLL_EXTENSION: &str = "thragdoll";

/// One cooked product produced by a source kind, with its recipe version.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ProductSpec {
    /// Product kind name (`mesh`, `texture`, `skeleton`, ...).
    pub kind: &'static str,
    /// Product kind enum value.
    #[serde(skip)]
    pub product_kind: ProductKind,
    /// Recipe version hash from the cooker's action identity.
    pub version: &'static str,
}

/// One kind of authoring source file the installed cooker accepts.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SourceSpec {
    /// Stable source kind identifier (`mesh`, `texture`, `soil`, `volume`, `sprite_sheet`, `font`,
    /// `sound`, `music`, `animation_rig`, `locomotion_set`, `ragdoll_rig`, `face`).
    pub kind: &'static str,
    /// File extensions or filename patterns matched by the cooker.
    pub patterns: &'static [&'static str],
    /// Products cooked from this source kind, each with its recipe version.
    pub produces: Vec<ProductSpec>,
}

/// Installed cooker capabilities and version metadata.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CookerCapabilities {
    /// Installed `thrum-cook` package version.
    pub cooker_version: &'static str,
    /// Cooked container binary format version.
    pub container_format: u32,
    /// Locked cooker library versions baked into action keys.
    pub libraries: &'static str,
    /// Every source kind the installed cooker accepts.
    pub sources: Vec<SourceSpec>,
}

fn product_spec(kind: ProductKind) -> ProductSpec {
    let name = match kind {
        ProductKind::Mesh => "mesh",
        ProductKind::Texture => "texture",
        ProductKind::Volume => "volume",
        ProductKind::SpriteSheet => "sprite_sheet",
        ProductKind::Font => "font",
        ProductKind::Sound => "sound",
        ProductKind::Music => "music",
        ProductKind::Skeleton => "skeleton",
        ProductKind::Skin => "skin",
        ProductKind::AnimationClip => "animation_clip",
        ProductKind::LocomotionSet => "locomotion_set",
        ProductKind::RagdollRig => "ragdoll_rig",
        ProductKind::FaceRig => "face_rig",
        ProductKind::ClothRig => "cloth_rig",
        ProductKind::NavTile => "nav_tile",
    };
    ProductSpec {
        kind: name,
        product_kind: kind,
        version: identity::recipe_version(kind),
    }
}

/// Every kind of authoring source the installed cooker accepts, with its version and products.
#[must_use]
pub fn supported_sources() -> Vec<SourceSpec> {
    vec![
        SourceSpec {
            kind: "mesh",
            patterns: &["*.gltf", "*.glb"],
            // The textures are the images of the model's own materials.
            produces: vec![
                product_spec(ProductKind::Mesh),
                product_spec(ProductKind::Texture),
            ],
        },
        SourceSpec {
            kind: "texture",
            patterns: &["*.png", "*.jpg", "*.jpeg"],
            produces: vec![product_spec(ProductKind::Texture)],
        },
        SourceSpec {
            kind: "soil",
            patterns: &["soils/*/*.png", "soils/*/*.jpg", "soils/*/*.jpeg"],
            produces: vec![product_spec(ProductKind::Texture)],
        },
        SourceSpec {
            kind: "volume",
            patterns: &["*.tvol"],
            produces: vec![product_spec(ProductKind::Volume)],
        },
        SourceSpec {
            kind: "sprite_sheet",
            patterns: &["sheet.json", "*.sheet.ron"],
            produces: vec![product_spec(ProductKind::SpriteSheet)],
        },
        SourceSpec {
            kind: "font",
            patterns: &["font.json"],
            produces: vec![product_spec(ProductKind::Font)],
        },
        SourceSpec {
            kind: "sound",
            patterns: &["*.wav", "*.ogg", "*.standin.ron"],
            produces: vec![product_spec(ProductKind::Sound)],
        },
        SourceSpec {
            kind: "music",
            patterns: &["*.music.json", "*.music.ron"],
            produces: vec![product_spec(ProductKind::Music)],
        },
        SourceSpec {
            kind: "animation_rig",
            patterns: &["*.thanim"],
            produces: crate::animation::KINDS
                .into_iter()
                .map(|(kind, _)| product_spec(kind))
                .collect(),
        },
        SourceSpec {
            kind: "locomotion_set",
            patterns: &["*.thloco"],
            produces: vec![product_spec(ProductKind::LocomotionSet)],
        },
        SourceSpec {
            kind: "ragdoll_rig",
            patterns: &["*.thragdoll"],
            produces: vec![product_spec(ProductKind::RagdollRig)],
        },
        SourceSpec {
            kind: "face",
            patterns: &["*.face.gltf", "*.face.glb"],
            produces: crate::face::KINDS
                .into_iter()
                .map(|(kind, _)| kind)
                .chain([ProductKind::Texture])
                .map(product_spec)
                .collect(),
        },
    ]
}

/// Capabilities and versions of the installed cooker.
#[must_use]
pub fn capabilities() -> CookerCapabilities {
    CookerCapabilities {
        cooker_version: env!("CARGO_PKG_VERSION"),
        container_format: identity::container_format(),
        libraries: identity::libraries(),
        sources: supported_sources(),
    }
}

/// Match `path` against the cooker's own source list, returning its [`SourceSpec`] if supported.
#[must_use]
pub fn classify_source(path: &Path) -> Option<SourceSpec> {
    let kind = if audio::is_music_description(path) {
        Some("music")
    } else if audio::is_stand_in(path) {
        Some("sound")
    } else if sheet::is_description(path) {
        Some("sprite_sheet")
    } else if font::is_description(path) {
        Some("font")
    } else if crate::document::is_face(path) {
        Some("face")
    } else if soil::folder(path).is_some() {
        Some("soil")
    } else {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        if extension == ANIMATION_EXTENSION {
            Some("animation_rig")
        } else if extension == LOCOMOTION_EXTENSION {
            Some("locomotion_set")
        } else if extension == RAGDOLL_EXTENSION {
            Some("ragdoll_rig")
        } else if MESH_EXTENSIONS.contains(&extension.as_str()) {
            Some("mesh")
        } else if TEXTURE_EXTENSIONS.contains(&extension.as_str()) {
            Some("texture")
        } else if VOLUME_EXTENSIONS.contains(&extension.as_str()) {
            Some("volume")
        } else if SOUND_EXTENSIONS.contains(&extension.as_str()) {
            Some("sound")
        } else {
            None
        }
    }?;
    supported_sources()
        .into_iter()
        .find(|spec| spec.kind == kind)
}

