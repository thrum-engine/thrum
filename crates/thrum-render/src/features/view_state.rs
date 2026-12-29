//! A typed camera state belongs to one feature in one view. The table stores
//! heterogeneous states without having to understand their contents.
use super::{capabilities::FeatureCapabilities, surface::SceneSurface};
use std::any::Any;

/// State that belongs to a single view of a feature. Moving a camera into
/// the encoder swaps this value with that camera's saved state.
pub trait RenderFeature: wgpu::WasmNotSend + Any {
    /// Histories, attachments and visibility for one camera. Use () only
    /// when camera changes need no retained state.
    type ViewState: Default + wgpu::WasmNotSend + Any;
    /// Describe the complete contract before any GPU work.
    fn capabilities(&self) -> FeatureCapabilities;
    /// Can this camera stop resampling its current endpoint? Stateless features
    /// have no history to converge. Count only pictures actually submitted.
    fn settled(&self, _still_frames: u32) -> bool {
        true
    }
    /// Allocate the resources retained by this eye while its own scene
    /// bindings are mounted. Stateless features have nothing to allocate.
    /// # Errors
    /// Refuses a view whose bindings disagree with the prepared scene.
    fn create_view(
        &self,
        _surface: &SceneSurface<'_>,
    ) -> Result<Self::ViewState, crate::error::frame::FrameError> {
        Ok(Self::ViewState::default())
    }
    /// Exchange the active view and its stored state without recreating the world.
    fn exchange_view(&mut self, state: &mut Self::ViewState);
}

/// Typed at the slot, erased once for heterogeneous storage.
#[derive(Default)]
pub struct FeatureView {
    state: Option<Box<dyn StoredView>>,
}

trait StoredView: wgpu::WasmNotSend + Any {}
impl<T: wgpu::WasmNotSend + Any> StoredView for T {}

/// Object-safe side of the typed feature contract.
pub trait FeatureViews: wgpu::WasmNotSend + Any {
    /// Inspect capabilities without a downcast.
    fn declared(&self) -> FeatureCapabilities;
    /// Whether this camera's feature histories have converged.
    fn view_settled(&self, still_frames: u32) -> bool;
    /// Prepare a camera before its first draw, without mutating the active one.
    /// # Errors
    /// Returns any failure to create the camera's feature resources.
    fn camera_storage(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<FeatureView, crate::error::frame::FrameError>;
    /// Activate a camera's retained resources on this feature.
    fn swap_view(&mut self, state: &mut FeatureView);
}

impl<F: RenderFeature> FeatureViews for F {
    fn view_settled(&self, still_frames: u32) -> bool {
        self.settled(still_frames)
    }
    fn declared(&self) -> FeatureCapabilities {
        self.capabilities()
    }
    fn camera_storage(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<FeatureView, crate::error::frame::FrameError> {
        Ok(FeatureView {
            state: Some(Box::new(self.create_view(surface)?)),
        })
    }
    fn swap_view(&mut self, state: &mut FeatureView) {
        let view = state
            .state
            .get_or_insert_with(|| Box::<F::ViewState>::default());
        let Some(view) = (view.as_mut() as &mut dyn Any).downcast_mut::<F::ViewState>() else {
            // A replacement may have a different view representation.
            state.state = None;
            self.swap_view(state);
            return;
        };
        self.exchange_view(view);
    }
}
