//! Foam, still water and waterfalls share a pass after the surface.
//! Only then can airborne drops test against both the pool and the land.
use crate::{
    falls::sheet::Sheet,
    foam::gpu::{Foam, ImpactSpray},
};
use thrum_render::{atmosphere::EnvironmentProducts, runtime::RenderPipeline};

/// The optional spray sources and bindings of one surface draw.
pub(crate) struct Spray<'a> {
    pub(super) sheet: Option<&'a Sheet>,
    pub(super) pipeline: Option<&'a RenderPipeline>,
    pub(super) impacts: Option<&'a ImpactSpray>,
    pub(super) foam: Option<&'a Foam>,
    pub(super) environment: &'a EnvironmentProducts,
    pub(super) field: &'a wgpu::BindGroup,
}

impl Spray<'_> {
    pub(super) fn airborne(&self) -> bool {
        self.pipeline.is_some() || self.sheet.is_some()
    }

    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &thrum_render::contribution::ContributionFrame,
        crest: bool,
    ) {
        if let Some(sheet) = self.sheet {
            sheet.draw_pool(pass, frame, self.environment);
        }
        let Some(pipeline) = self.pipeline else {
            return;
        };
        let impacts = self.impacts.map_or(0, ImpactSpray::instances);
        if impacts == 0 && !crest && !self.foam.is_some_and(Foam::contact_visible) {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(
            2,
            self.environment
                .group(frame.exposure_side)
                .expect("exposure side"),
            &[],
        );
        pass.set_bind_group(3, self.field, &[]);
        if impacts > 0 {
            pass.draw(0..36, 0..impacts);
            return;
        }
        let Some(foam) = self.foam else {
            return;
        };
        if crest {
            let (vertices, instances) = foam.spray_draw();
            pass.draw(0..vertices, 0..instances);
        }
        foam.draw_contact(pass);
    }
}

pub(super) fn source(under: bool, transported: bool) -> String {
    let medium = if under {
        include_str!("../underwater/lens_input.wgsl")
    } else {
        "fn water_at_lens(_pixel: vec2<i32>) -> bool {return false;}"
    };
    let launch = if transported {
        include_str!("../foam/section.wgsl").to_owned()
            + include_str!("../foam/bow.wgsl")
            + include_str!("../foam/crest_vertex.wgsl")
    } else {
        ImpactSpray::source()
    };
    medium.to_owned()
        + &launch
        + include_str!("../foam/cavity.wgsl")
        + include_str!("../foam/crown.wgsl")
        + include_str!("../foam/entry.wgsl")
        + include_str!("../crest_spray.wgsl")
}
