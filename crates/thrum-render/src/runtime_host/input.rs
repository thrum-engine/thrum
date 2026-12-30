//! Published-world input shared by the 2D and 3D preparation adapters.

use crate::{
    capabilities::culling::CullMode,
    error::{RenderError, frame::FrameError},
    extract::{ExtractReport, RenderExtractor, SourceTick},
    resources::materials::MaterialRows,
    synthetic::{FrameLighting, PictureRows, SyntheticView},
};

/// Game-owned mapping from committed schema to the prepared renderer.
pub trait SceneSource<P> {
    /// Local cameras sharing one world and display. The first is primary.
    fn local_views(&self) -> u8 {
        1
    }

    /// Start one display sample, before any camera reads its screen.
    fn begin_views(&mut self, _window: [u32; 2]) {}

    /// Sample visible in-world cameras once for this display sample.
    /// # Errors
    /// Refuses a missing mount or a duplicate camera identity.
    fn monitors(
        &self,
        _source: SourceTick,
        _alpha: f32,
        _window: [u32; 2],
    ) -> Result<crate::monitor::Monitors, FrameError> {
        Ok(crate::monitor::Monitors::default())
    }

    /// Reveal this slot only after the new camera's picture is on the queue.
    fn monitor_submitted(&self, _slot: usize) {}

    /// Select a screen before sampling its camera, rows, UI and immediate draws.
    fn select_view(&mut self, _seat: u8) {}

    /// Extract immutable game values into retained renderer columns.
    fn extract(&self, into: &mut RenderExtractor, page: &P) -> ExtractReport;
    /// Sample game camera and lighting policy for a presentation endpoint.
    /// # Errors
    /// Refuses invalid presentation values without changing world authority.
    fn frame(
        &self,
        source: SourceTick,
        alpha: f32,
        extent: [u32; 2],
        lighting: Option<FrameLighting>,
    ) -> Result<SceneFrame, FrameError>;

    /// Supply the camera and lighting for 3D host creation, resize and device replacement.
    /// Sources with picture callbacks can answer without running them.
    /// # Errors
    /// Refuses invalid presentation values without changing world authority.
    fn scene_view(
        &self,
        source: SourceTick,
        alpha: f32,
        extent: [u32; 2],
        lighting: Option<FrameLighting>,
    ) -> Result<SceneFrame, FrameError> {
        self.frame(source, alpha, extent, lighting)
    }

    /// Map the committed publication to world sprite rows.
    fn extract_sprites(&self, _into: &mut crate::sprite::SpriteSink<'_>, _page: &P) {}

    /// Sample the game's unjittered 2D view and frame rows on the physical pixel grid.
    /// # Errors
    /// Refuses a missing or invalid game presentation policy.
    fn sprites(
        &self,
        _source: SourceTick,
        _alpha: f32,
        _extent: [u32; 2],
    ) -> Result<crate::sprite::SpriteFrame<'_>, FrameError> {
        Err(FrameError::Render(RenderError::MissingSpriteSource))
    }

    /// Supply the camera for 2D host creation, resize and device replacement.
    /// Sources with picture callbacks can validate the view without running them.
    /// # Errors
    /// Refuses a missing or invalid 2D view.
    fn sprite_view(
        &self,
        source: SourceTick,
        alpha: f32,
        extent: [u32; 2],
    ) -> Result<crate::sprite::SpriteView, FrameError> {
        Ok(self.sprites(source, alpha, extent)?.view)
    }

    /// Sample one encoded 2D picture at the draw's publication and alpha.
    /// The source can refill its frame rows and appearance changes before lending them to the host.
    /// Submission and discard reuse that encoding.
    /// # Errors
    /// Refuses a missing or invalid game presentation policy.
    fn sprite_picture(
        &mut self,
        source: SourceTick,
        alpha: f32,
        extent: [u32; 2],
    ) -> Result<crate::sprite::SpritePicture<'_>, FrameError> {
        Ok(self.sprites(source, alpha, extent)?.into())
    }
    /// Declare embedded sheets and capacity for the post-display interface stage.
    fn interface_config(&self) -> Option<crate::sprite::InterfaceConfig> {
        None
    }

    /// Sample an immutable paint list for this output. Reuse its row allocation while it is unchanged.
    fn paint_list(&mut self, _extent: [u32; 2]) -> Option<crate::sprite::PaintList> {
        None
    }

    /// Active and prepared paint lists, in that order, sampled with the same values.
    fn paint_lists(&mut self, extent: [u32; 2]) -> [Option<crate::sprite::PaintList>; 2] {
        [self.paint_list(extent), None]
    }

    /// Sample positions/intensities into the prepared local-light slice using
    /// the same committed endpoint and alpha as the view. Keep the prepared
    /// capacity and valid photometric values; the source remains their owner.
    fn sample_local_lights(
        &self,
        _source: SourceTick,
        _alpha: f32,
        _lights: &mut [crate::lighting::lamps::SyntheticPointLight],
    ) {
    }

    /// Sample the scene's material table for this picture. The slice is the
    /// prepared table and holds what the last picture left, so write only the
    /// rows that change. Its length is the capacity the scene declared
    /// ([`SyntheticScene::reserve_materials`](crate::synthetic::SyntheticScene::reserve_materials)). A changed row is uploaded with
    /// the picture, and rays that hit it see the same values. A row the renderer
    /// cannot shade goes back to its last valid value and is counted among the
    /// frame's dropped rows. Light can pass through a surface
    /// ([`MaterialRecord::transmission`](crate::abi::MaterialRecord::transmission))
    /// only if some material of the prepared scene lets it.
    fn sample_materials(
        &self,
        _source: SourceTick,
        _alpha: f32,
        _materials: &mut [crate::abi::MaterialRecord],
    ) {
    }

    /// Sample just the material rows this picture touches. A source that
    /// keeps its own changes can override this in place of [`Self::sample_materials`].
    /// The default checks the whole slice after calling that method.
    fn sample_material_rows(&self, source: SourceTick, alpha: f32, rows: MaterialRows<'_>) {
        self.sample_materials(source, alpha, rows.into_slice());
    }

    /// Place rows for this picture alone, after [`Self::frame`] has settled the
    /// camera: things that follow the eye, or that a frame function moves
    /// without waiting for a tick.
    fn sample_rows(&self, _source: SourceTick, _alpha: f32, _rows: &mut PictureRows<'_>) {}

    /// Ask about a pixel in the whole window once, after its first player view is submitted.
    /// The answer comes to [`Self::picked`] a few pictures later.
    fn pick_asked(&mut self) -> Option<crate::pick::PickAsk> {
        None
    }

    /// Note the rows of the view that actually drew the requested pixel. The question and
    /// extent here are local to the selected pane. Return the number of interface rows that
    /// belong to the game, or `None` to include every row. The answer uses window coordinates.
    fn pick_view(&mut self, local: crate::pick::PickAsk, _extent: [u32; 2]) -> Option<u32> {
        local.interface
    }

    /// An answer to [`Self::pick_asked`], or why there is none. One that is not the source's own
    /// is given back, for [`RenderWorld::take_pick`](crate::runtime::RenderWorld::take_pick).
    fn picked(
        &mut self,
        _id: u64,
        answer: Result<crate::pick::Picked, RenderError>,
    ) -> Option<Result<crate::pick::Picked, RenderError>> {
        Some(answer)
    }

    /// The things that somebody has marked, whose place on every picture the source is told.
    fn marked(&mut self) -> Vec<crate::pick::Thing> {
        Vec::new()
    }

    /// The boxes that [`Self::marked`] things fill on the last picture, whose size is `extent`, in
    /// its pixels: left, top, right and bottom.
    fn mark_boxes(&mut self, _extent: [u32; 2], _boxes: Vec<Option<[f32; 4]>>) {}
}

/// Requests shared launch controls may offer when selecting a 2D scene.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpriteSceneRequests {
    /// A request for temporal sampling.
    pub temporal_sampling: bool,
    /// An explicit camera culling selection.
    pub culling: Option<CullMode>,
    /// A requested reconstruction provider or explicitly disabled reconstruction.
    pub reconstruction: crate::render_config::display::Reconstruction,
    /// A requested camera chain stage, refused on 2D scenes.
    pub camera_chain: crate::capabilities::CameraChainRequest,
}

/// One sampled camera/lighting input; resource updates belong to the executor.
pub struct SceneFrame {
    /// Checked camera and display exposure selected by the game.
    pub view: SyntheticView,
    /// Checked renderer lighting handoff.
    pub lighting: FrameLighting,
}
