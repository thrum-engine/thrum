//! Explicit environment qualification contribution, installed only on request.
use super::BrowserGame;
use std::{cell::RefCell, rc::Rc};
use thrum_render::{
    atmosphere::EnvironmentProducts,
    contribution::{ContributionFrame, ContributionPasses, FeatureEntry, SceneSurface},
};
use wasm_bindgen::prelude::*;

struct EnvironmentContribution {
    library: Rc<RefCell<String>>,
    products: Option<EnvironmentProducts>,
}

impl thrum_render::contribution::RenderFeature for EnvironmentContribution {
    type ViewState = ();
    fn capabilities(&self) -> thrum_render::contribution::FeatureCapabilities {
        use thrum_render::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Additional,
            shadows: ShadowCapability::None,
            views: ViewSupport::Primary,
            ray_instances: false,
        }
    }
    fn exchange_view(&mut self, (): &mut Self::ViewState) {}
}

impl thrum_render::contribution::FeatureDraw for EnvironmentContribution {}
impl thrum_render::contribution::FeatureLate for EnvironmentContribution {}
impl thrum_render::contribution::FeaturePicking for EnvironmentContribution {}
impl thrum_render::contribution::FeatureShadows for EnvironmentContribution {}
impl thrum_render::contribution::FeatureCameras for EnvironmentContribution {}
impl thrum_render::contribution::FeatureEffects for EnvironmentContribution {}
impl thrum_render::contribution::FeatureQuality for EnvironmentContribution {}
impl FeatureEntry for EnvironmentContribution {
    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: false,
            compute: false,
        }
    }
    fn rebuild(
        &mut self,
        surface: &SceneSurface<'_>,
    ) -> Result<(), thrum_render::runtime::FrameError> {
        let products = surface.environment_products().ok_or(
            thrum_render::runtime::FrameError::InvalidState("scene has no atmosphere"),
        )?;
        self.library
            .borrow_mut()
            .clone_from(&products.shader_source);
        self.products = Some(products);
        Ok(())
    }
    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
}

#[wasm_bindgen]
impl BrowserGame {
    /// Install a read-only qualification contribution and return its lent WGSL.
    /// The browser referee observes the public WebGPU layout/group creation.
    /// # Errors
    /// Refuses loss or a scene without atmosphere products.
    pub fn environment_library(&mut self) -> Result<String, JsValue> {
        self.page.shell.poll_completed().map_err(super::js_error)?;
        let library = Rc::new(RefCell::new(String::new()));
        self.page
            .shell
            .set_scene_contribution(Box::new(EnvironmentContribution {
                library: Rc::clone(&library),
                products: None,
            }))
            .map_err(super::js_error)?;
        let source = library.borrow().clone();
        Ok(source)
    }
}
