//! Copy the two completed colours only after the scene has stopped reading the sheet.
use super::{OffscreenTarget, PreparedSynthetic, RenderError, monitor_sheet::LAYERS};
use crate::monitor::{Monitor, TemporalMode};
impl PreparedSynthetic {
    pub(crate) fn has_monitors(&self) -> bool {
        self.monitors.is_some()
    }

    pub(crate) fn publish_monitor(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        slot: u32,
        request: Monitor,
    ) -> Result<(), RenderError> {
        let (sheet, finish) = self.monitors.as_ref().ok_or(RenderError::InvalidView)?;
        if slot >= LAYERS / 2 || request.render_extent().is_none() {
            return Err(RenderError::InvalidView);
        }
        let label = Some("display and linear light for an in-world camera");
        let layer = |index| {
            sheet.texture.create_view(&wgpu::TextureViewDescriptor {
                label,
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: slot * 2 + index,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let attachments = [layer(0), layer(1)];
        let colours = attachments.each_ref().map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let group = target.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label,
            layout: &finish.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(target.output_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&target.display.colour),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.pending_exposure_sample().as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label,
            color_attachments: &colours,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [w, h] = request.extent;
        pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, w, h);
        pass.set_pipeline(finish);
        pass.set_bind_group(0, &group, &[]);
        let mode = u32::from(request.temporal() == TemporalMode::ThrottledSupersampled)
            + 2 * u32::from(request.mirrored);
        pass.draw(0..3, mode..mode + 1);
        Ok(())
    }
}
