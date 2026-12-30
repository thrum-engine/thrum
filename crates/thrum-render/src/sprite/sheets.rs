//! Authored pixels, named frames and leases for one published set of sheets.
use std::sync::{Arc, RwLock};

use crate::render_config::sprite::SpriteSampling;
use thrum_asset::SheetProduct;

pub(super) const SHEET_SLOTS: usize = 8;

/// A cooked page array and the table from the same content product.
#[derive(Debug)]
pub struct SpriteSheetPage {
    /// Manifest name.
    pub name: String,
    /// Read-only 2D array view for this generation.
    pub view: wgpu::TextureView,
    /// Validated CPU frame table and sheet metadata.
    pub product: Arc<SheetProduct>,
}

/// All cooked sheets offered together by content residency.
#[derive(Debug)]
pub struct SpriteSheetPublication {
    /// Store generation selected for the recording.
    pub generation: u64,
    /// Device generation that owns the views.
    pub device_generation: u64,
    /// Named sheets from this publication.
    pub sheets: Vec<SpriteSheetPage>,
    /// Stamp required by interface lists laid out from this publication.
    pub paint_stamp: Option<PaintStamp>,
}

/// Read-only connection to residency, installed by the game.
pub trait SpriteSheetSource: std::fmt::Debug + wgpu::WasmNotSendSync {
    /// Return the same snapshot while the offered publication remains unchanged.
    fn sheet_publication(&self) -> Option<Arc<SpriteSheetPublication>>;
}

/// A named cooked sheet registered with a sprite scene.
#[derive(Clone, Debug)]
pub struct CookedSpriteSheet {
    name: String,
    slot: u32,
    indexed: bool,
    names: Arc<RwLock<Vec<String>>>,
}

impl CookedSpriteSheet {
    pub(super) fn new(name: String, slot: u32, indexed: bool) -> Self {
        Self {
            name,
            slot,
            indexed,
            names: Arc::default(),
        }
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn indexed(&self) -> bool {
        self.indexed
    }

    pub(super) fn registered_names(&self) -> std::sync::RwLockReadGuard<'_, Vec<String>> {
        self.names
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Sheet slot for a sprite row.
    pub fn slot(&self) -> u32 {
        self.slot
    }

    /// Stable handle to a frame name, valid even while its picture is absent.
    ///
    /// # Panics
    /// If more than 2³² frame names are registered with this sheet.
    pub fn frame(&self, name: &str) -> u32 {
        let mut names = self
            .names
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = names.iter().position(|known| known == name) {
            return u32::try_from(index).expect("registered frame index");
        }
        let index = u32::try_from(names.len()).expect("registered frame index");
        names.push(name.to_owned());
        index
    }
}

/// A rectangle in the embedded sheet. Texel coordinates begin at the top left.
#[derive(Clone, Copy, Debug)]
pub struct SpriteRect {
    /// First texel's column and row.
    pub origin: [u32; 2],
    /// Width and height in texels.
    pub size: [u32; 2],
}

/// Immutable authored RGBA8 sRGB pixels and their frame rectangles.
#[derive(Clone, Debug)]
pub struct EmbeddedSheet {
    /// Physical dimensions of the page.
    pub extent: [u32; 2],
    /// Top-to-bottom, tightly packed straight-alpha texels.
    pub rgba: Arc<[u8]>,
    /// Frame rectangles, in the order addressed by sprite rows.
    pub frames: Arc<[SpriteRect]>,
    /// Texels per world unit before applying the row's scale.
    pub texels_per_unit: f32,
}

/// One embedded sheet and its identity in preparation diagnostics.
#[derive(Clone, Debug)]
pub struct NamedSheet {
    /// Name reported for invalid sheets or an excess sheet slot.
    pub name: String,
    /// Authored pixels and their frames.
    pub sheet: EmbeddedSheet,
    /// Sampling applied to this sheet.
    pub sampling: SpriteSampling,
    /// Indices of frames that must share their outside edges with adjacent tiles.
    pub tiles: Vec<u32>,
    /// Indices of frames with their pivot at the centre of the rectangle.
    pub centred_frames: Vec<u32>,
    /// Indices of frames sampled as analytic anti-aliased discs.
    pub disc_frames: Vec<u32>,
    /// Indices of frames sampled as analytic per-axis 1-output-pixel anti-aliased boxes.
    pub box_frames: Vec<u32>,
}

impl NamedSheet {
    /// An embedded pixel sheet with transparent margins around its frames.
    #[must_use]
    pub fn pixel(name: impl Into<String>, sheet: EmbeddedSheet) -> Self {
        Self {
            name: name.into(),
            sheet,
            sampling: SpriteSampling::Pixel,
            tiles: Vec::new(),
            centred_frames: Vec::new(),
            disc_frames: Vec::new(),
            box_frames: Vec::new(),
        }
    }

    pub(super) fn pivot_offset(&self, frame: u32, size: [u32; 2]) -> [f32; 2] {
        if self.centred_frames.contains(&frame) {
            size.map(|side| -(side as f32) * 0.5)
        } else {
            [0.0; 2]
        }
    }
}

/// Identity of the publication and interface scale used to lay out a paint list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaintStamp {
    /// Store and manifest publication.
    pub head: thrum_asset::Head,
    /// Interface scale requested for this publication.
    pub scale: u32,
}
