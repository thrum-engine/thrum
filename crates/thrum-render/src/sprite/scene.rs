//! Scene declarations fix row capacities, sheet slots, optional light and shader inputs
//! before a pass can prepare its buffers and pipelines.
use super::{
    exported,
    light::SpriteLighting,
    paint::InterfaceConfig,
    shader::SpriteShader,
    sheets::{CookedSpriteSheet, EmbeddedSheet, NamedSheet, SHEET_SLOTS, SpriteSheetSource},
};
use std::sync::Arc;

/// Preparation-time assets and maximum frame-row count for a 2D scene.
#[derive(Clone, Debug)]
pub struct SpriteScene {
    /// Sheets in slot order, addressed by sprite rows.
    pub sheets: Vec<NamedSheet>,
    /// Number of physical world slots available to extraction.
    pub world_capacity: u32,
    /// Maximum number of valid rows retained from any frame's list.
    pub row_capacity: u32,
    /// World-space tolerance for exchanges between nearby world rows.
    pub order_band: f64,
    lighting: Option<SpriteLighting>,
    shaders: Vec<SpriteShader>,
    cooked: Vec<CookedSpriteSheet>,
    lease: Option<Arc<dyn SpriteSheetSource>>,
    exported: Option<Arc<exported::ExportedSheets>>,
    /// The interface's glyph page, in the slot after its embedded sheets.
    glyphs: bool,
}

impl SpriteScene {
    /// Glyphs occupy a slot before any cooked sheets are registered.
    pub(super) fn interface(config: &InterfaceConfig) -> Result<Self, crate::error::RenderError> {
        let mut scene = Self::empty(config.row_capacity);
        scene.sheets.clone_from(&config.sheets);
        scene.glyphs = config.glyphs;
        if let Some(cooked) = &config.cooked {
            for name in &cooked.names {
                scene.add_indexed_sheet(name)?;
            }
            scene.lease = Some(Arc::clone(&cooked.source));
        }
        Ok(scene)
    }

    pub(super) fn uses_glyphs(&self) -> bool {
        self.glyphs
    }

    pub(super) fn cooked(&self) -> &[CookedSpriteSheet] {
        &self.cooked
    }

    pub(super) fn offer(&self) -> Option<Arc<super::sheets::SpriteSheetPublication>> {
        self.lease
            .as_ref()
            .and_then(|source| source.sheet_publication())
    }

    pub(super) fn exported(&self) -> Option<&exported::ExportedSheets> {
        self.exported.as_deref()
    }

    pub(super) fn shaders(&self) -> &[SpriteShader] {
        &self.shaders
    }

    /// The update was admitted against this exact set of declared slots.
    pub(super) fn accept_shaders(&mut self, shaders: &[SpriteShader]) {
        self.shaders.clone_from_slice(shaders);
    }

    /// Install the portable sheets from a frozen release store. UI and scene share the returned
    /// read-only source. Live stores publish their own lease through [`Self::set_sheet_source`].
    ///
    /// # Errors
    /// A named product is missing, malformed or of a different kind. The previous source stays.
    pub fn bind_exported_sheets(
        &mut self,
        generation: u64,
        source: thrum_asset::Products<'_>,
    ) -> Result<Arc<dyn SpriteSheetSource>, crate::error::RenderError> {
        #[cfg_attr(
            target_arch = "wasm32",
            expect(
                clippy::arc_with_non_send_sync,
                reason = "sprite and UI readers share one publication on native workers or the page thread"
            )
        )]
        let source = Arc::new(exported::ExportedSheets::open(
            generation,
            source,
            &self.cooked,
        )?);
        self.exported = Some(Arc::clone(&source));
        let lease: Arc<dyn SpriteSheetSource> = source;
        self.lease = Some(Arc::clone(&lease));
        Ok(lease)
    }

    /// Prepare a scene with one sheet and frame rows only.
    #[must_use]
    pub fn new(sheet: EmbeddedSheet, row_capacity: u32) -> Self {
        Self {
            sheets: vec![NamedSheet::pixel("default", sheet)],
            ..Self::empty(row_capacity)
        }
    }

    /// Prepare an empty scene to which cooked sheets can be added.
    #[must_use]
    pub fn empty(row_capacity: u32) -> Self {
        Self {
            sheets: Vec::new(),
            shaders: Vec::new(),
            cooked: Vec::new(),
            lease: None,
            exported: None,
            world_capacity: 0,
            row_capacity,
            order_band: 0.0,
            lighting: None,
            glyphs: false,
        }
    }

    /// Declare the scene lit, or not. A lit scene prepares its light pass, light
    /// buffer and lit pipelines here; one that is not lit prepares none of them.
    pub fn set_lighting(&mut self, lighting: Option<SpriteLighting>) {
        self.lighting = lighting;
    }

    /// The scene's lighting declaration, if it is lit.
    #[must_use]
    pub const fn lighting(&self) -> Option<SpriteLighting> {
        self.lighting
    }

    /// Bind a read-only publication source for all cooked sheets in this scene.
    pub fn set_sheet_source(&mut self, source: impl SpriteSheetSource + 'static) {
        self.exported = None;
        self.lease = Some(Arc::new(source));
    }

    /// Register a cooked sheet by its manifest name. Add embedded sheets first.
    ///
    /// # Errors
    /// At most eight sheets may be registered, including embedded sheets.
    pub fn add_cooked_sheet(
        &mut self,
        name: impl Into<String>,
    ) -> Result<CookedSpriteSheet, crate::error::RenderError> {
        self.register_sheet(name.into(), false)
    }

    /// Register a cooked sheet addressed by validated frame-table indices. Its world rows
    /// must be sampled from the same publication; interface rows carry a paint stamp.
    ///
    /// # Errors
    /// At most eight sheets may be registered, including embedded sheets.
    pub fn add_indexed_sheet(
        &mut self,
        name: impl Into<String>,
    ) -> Result<CookedSpriteSheet, crate::error::RenderError> {
        self.register_sheet(name.into(), true)
    }

    /// The slot of the first cooked sheet, after the embedded ones and an interface's glyph page.
    pub(in crate::sprite) const fn first_cooked(&self) -> usize {
        self.sheets.len() + self.glyphs as usize
    }

    fn register_sheet(
        &mut self,
        name: String,
        indexed: bool,
    ) -> Result<CookedSpriteSheet, crate::error::RenderError> {
        let slot = self.first_cooked() + self.cooked.len();
        if slot >= SHEET_SLOTS {
            return Err(crate::error::RenderError::SpriteSheetLimit {
                name,
                limit: SHEET_SLOTS,
            });
        }
        let sheet = CookedSpriteSheet::new(
            name,
            u32::try_from(slot).map_err(|_| crate::error::RenderError::SpriteFrameCapacity)?,
            indexed,
        );
        self.cooked.push(sheet.clone());
        Ok(sheet)
    }
}

impl SpriteScene {
    /// Prepare a fixed set of optional world fragment hooks. The scene source
    /// selects one slot per world publication. No hooks is the default.
    pub fn set_shaders(&mut self, shaders: Vec<SpriteShader>) {
        self.shaders = shaders;
    }
}
