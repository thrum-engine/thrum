//! Scene-owned features declare their role and the resources that follow a view.
//! The table erases only the view storage type. Draw protocols stay typed.
use std::any::Any;

/// A single replaceable role in the scene. The order of first installation
/// determines draw order. Test and game extensions may have repeated roles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FeatureSlot {
    /// Cooked rigid and skinned models.
    Models,
    /// Procedural solids with an authored material pass.
    Surfaces,
    /// The level's cut ground.
    Terrain,
    /// The level's planted terrain.
    Woods,
    /// The sky hemisphere and volumetric clouds.
    Clouds,
    /// The height-independent sea of clouds.
    CloudSea,
    /// A complete water system, including mirrors and wet receivers.
    Water,
    /// Airborne rain.
    Rain,
    /// Shape batches drawn by the game for this screen.
    Draw3d,
    /// An independent tool, diagnostic or extension.
    #[default]
    Additional,
}

/// How a caster participates in a local lamp's shadow face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LampShadow {
    /// Draw the same geometry from the lamp.
    Draw,
    /// Purposeful omission with a diagnostic reason.
    Exempt(&'static str),
}

/// Drawn shadow capabilities. Choosing a caster requires a lamp decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowCapability {
    /// This feature casts no drawn shadows.
    None,
    /// A caster that can receive an independent Sun and local lamp request.
    Cast {
        /// Whether Sun cascades draw this feature.
        sun: bool,
        /// How the feature participates in lamp faces.
        lamp: LampShadow,
    },
}

impl ShadowCapability {
    /// Does this feature draw into a Sun cascade?
    pub const fn sun(self) -> bool {
        matches!(self, Self::Cast { sun: true, .. })
    }
    /// Does this feature draw into a lamp face?
    pub const fn lamp(self) -> bool {
        matches!(
            self,
            Self::Cast {
                lamp: LampShadow::Draw,
                ..
            }
        )
    }
}

/// A feature can draw in another view, request its own, or do both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewSupport {
    /// Only a main camera uses the feature.
    Primary,
    /// Also draws in mirrors and monitors.
    Secondary,
    /// Requests its own secondary images.
    Producer,
    /// Both draws and requests images.
    Both,
}

/// A full declaration. There is deliberately no default for a renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureCapabilities {
    /// Role occupied in the flat table.
    pub slot: FeatureSlot,
    /// The authored shadow paths.
    pub shadows: ShadowCapability,
    /// How this feature participates in secondary cameras.
    pub views: ViewSupport,
    /// Whether this feature can publish geometry for ray traversal.
    pub ray_instances: bool,
}

/// State that belongs to a single view of a feature. Moving a camera into
/// the encoder swaps this value with that camera's saved state.
pub trait RenderFeature: wgpu::WasmNotSend + Any {
    /// Histories, attachments and visibility for one camera. Use () only
    /// when camera changes need no retained state.
    type ViewState: Default + wgpu::WasmNotSend + Any;
    /// Describe the complete contract before any GPU work.
    fn capabilities(&self) -> FeatureCapabilities;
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
    /// Activate a camera's retained resources on this feature.
    fn swap_view(&mut self, state: &mut FeatureView);
}

impl<F: RenderFeature> FeatureViews for F {
    fn declared(&self) -> FeatureCapabilities {
        self.capabilities()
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
