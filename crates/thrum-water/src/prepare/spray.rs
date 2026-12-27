//! The foam field and still water use the same pass for airborne water.
use super::{Foam, Prepared, foam};

impl Prepared {
    pub(crate) fn draw_spray(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &thrum_render::contribution::ContributionFrame,
        crest: bool,
    ) {
        let impacts = self
            .impact_spray
            .as_ref()
            .map_or(0, foam::ImpactSpray::instances);
        if impacts == 0 && !crest && !self.foam.as_ref().is_some_and(Foam::contact_visible) {
            return;
        }
        let pipeline = self.spray.as_ref().expect("prepared spray pass");
        pass.set_pipeline(pipeline);
        pass.set_bind_group(
            2,
            self.environment
                .group(frame.exposure_side)
                .expect("exposure side"),
            &[],
        );
        pass.set_bind_group(3, self.render_group(), &[]);
        if impacts > 0 {
            pass.draw(0..36, 0..impacts);
            return;
        }
        let Some(foam) = &self.foam else {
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
        foam::ImpactSpray::source()
    };
    medium.to_owned()
        + &launch
        + include_str!("../foam/cavity.wgsl")
        + include_str!("../foam/crown.wgsl")
        + include_str!("../foam/entry.wgsl")
        + include_str!("../crest_spray.wgsl")
}
