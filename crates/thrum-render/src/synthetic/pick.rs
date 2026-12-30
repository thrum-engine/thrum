//! A pick in a 3D picture.

use crate::features::effect::access::EffectCadence;
use crate::features::effect::after_opaque::AfterOpaqueKind;
use crate::features::entry::FeatureEntry;
use crate::features::frame::ContributionFrame;
use crate::features::shadow::bounds::ShadowBounds;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::{
    LensPicture, MOTION_FORMAT, OffscreenTarget, PreparedSynthetic, REACTIVE_FORMAT, RenderError,
    SCENE_FORMAT, caster_box,
    forward::{CameraDraw, bindings},
};
use crate::pick::{
    MOST_LAYERS, PickPass, PickView, QUERIES, Thing, across, box_corners, ndc,
    probe::{Probes, attachment},
    screen_box,
    taken::{Place, Solids},
};
use crate::resources::readback::RasterCamera;

/// What a pick needs of the frame that was just submitted.
struct Look {
    view: PickView,
    frame: ContributionFrame,
    group: wgpu::BindGroup,
    offset: u32,
    /// Where the pixel is in the picture's normalized device coordinates.
    clip: [f32; 2],
}

/// The view record that a pick changed, to put back for the next frame, which reads it as the last
/// camera's.
pub(crate) struct Shaken {
    buffer: wgpu::Buffer,
    offset: u64,
    record: crate::records::ViewRecord,
}

impl Shaken {
    /// Put it back, once the pick is submitted.
    pub(crate) fn restore(&self, queue: &wgpu::Queue) {
        queue.write_buffer(&self.buffer, self.offset, bytemuck::bytes_of(&self.record));
    }
}

/// What a 3D pick recorded.
pub(crate) struct SolidPick {
    pub(crate) solids: Solids,
    /// Too many things lie over one another to have looked at each.
    pub(crate) cut: bool,
    pub(crate) view_proj: [[f32; 4]; 4],
}

impl PreparedSynthetic {
    /// Draw the frame's things over one pixel of the picture. The frame has been submitted, and
    /// nothing that it read has changed since.
    pub(crate) fn pick(
        &self,
        queue: &wgpu::Queue,
        target: &OffscreenTarget,
        contribution: Option<&dyn FeatureEntry>,
        (pixel, extent): ([u32; 2], [u32; 2]),
        probes: &mut Probes<'_>,
    ) -> Result<(SolidPick, Shaken), RenderError> {
        self.check_target(target)?;
        let drawn = target.drawn;
        let pixel = LensPicture::pixel_behind(self.display.bend(), pixel, extent);
        let on = across(pixel, extent, drawn);
        probes.on(target.extent(), on);
        let view = self
            .mounted
            .pending_view
            .as_ref()
            .unwrap_or(&self.mounted.view_sample);
        let whole = view.view_proj_columns();
        // The picture's pixel and the scene's are of different sizes when the scene is drawn
        // smaller, and the frame's own was shaken. Its middle goes to the middle of the scene's.
        let [clip, _] = ndc(pixel, extent);
        let [middle, _] = ndc(on, drawn);
        let shift =
            Mat4::from_translation(Vec3::new(middle[0] - clip[0], middle[1] - clip[1], 0.0));
        let shifted = (shift * Mat4::from_cols_array_2d(&whole)).to_cols_array_2d();
        let offset = self.mounted.view_uniform.offset(target.frame_revision);
        let mut record = view.view_record(
            &self.mounted.view_sample,
            f32::from_bits(self.exposure_bits),
        );
        record.audience = u32::from(self.mounted.view_id.audience());
        if drawn != target.extent() {
            record.mip_bias = (drawn[0] as f32 / target.extent()[0] as f32).log2() - 1.0;
        }
        let shaken = Shaken {
            buffer: self.mounted.view_uniform.buffer().clone(),
            offset: u64::from(offset),
            record,
        };
        record.view_proj = shifted;
        self.mounted
            .view_uniform
            .write(queue, target.frame_revision, &record);
        let mut frame = self.contribution_frame(drawn);
        frame.view_proj = shifted;
        let look = Look {
            view: PickView::new(whole, pixel, extent),
            frame,
            group: self.whole_view_group(probes.device, target, None),
            offset,
            clip,
        };
        // The solid things come first, because a layer that writes depth tests against theirs.
        let solids = self.pick_solids(target, contribution, &look, probes)?;
        let cut = match contribution {
            Some(contribution) => self.pick_layers(target, contribution, &look, extent, probes)?,
            None => false,
        };
        let pick = SolidPick {
            solids,
            cut,
            view_proj: whole,
        };
        Ok((pick, shaken))
    }

    /// The scene's view group over every row, whatever the frame's own culling left out. `view` stands for
    /// the frame's own.
    pub(super) fn whole_view_group(
        &self,
        device: &wgpu::Device,
        target: &OffscreenTarget,
        view: Option<&wgpu::Buffer>,
    ) -> wgpu::BindGroup {
        let every: wgpu::Buffer;
        let visible = if let Some(route) = &self.bucket_route {
            Some(route.members_entry(bindings::VISIBLE_BINDING))
        } else if self.mounted.visibility.is_some() {
            let rows: Vec<u32> = (0..self.instance_count).collect();
            every = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pick rows"),
                contents: bytemuck::cast_slice(&rows),
                usage: wgpu::BufferUsages::STORAGE,
            });
            Some(wgpu::BindGroupEntry {
                binding: bindings::VISIBLE_BINDING,
                resource: every.as_entire_binding(),
            })
        } else {
            None
        };
        let entries = bindings::entries(
            view.unwrap_or(self.mounted.view_uniform.buffer()),
            &target.aux_buffer,
            visible,
            self.shadow.as_ref().map(bindings::Sun::from),
            self.air_shadow.as_ref(),
        );
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pick view"),
            layout: &self.view_layout,
            entries: &entries,
        })
    }

    fn pick_solids(
        &self,
        target: &OffscreenTarget,
        contribution: Option<&dyn FeatureEntry>,
        look: &Look,
        probes: &mut Probes<'_>,
    ) -> Result<Solids, RenderError> {
        let textures = [SCENE_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT].map(|format| {
            let texture = probes.colour(format);
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        });
        let depth = probes.depth(false);
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let queries = probes.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pick"),
            ty: wgpu::QueryType::Occlusion,
            count: u32::try_from(QUERIES).unwrap_or(u32::MAX),
        });
        let mut things = Vec::new();
        loop {
            let first = things.is_empty();
            let load = |clear| {
                if first {
                    wgpu::LoadOp::Clear(clear)
                } else {
                    wgpu::LoadOp::Load
                }
            };
            let backgrounds = [
                self.background,
                wgpu::Color::TRANSPARENT,
                wgpu::Color::TRANSPARENT,
            ];
            let colours: [_; 3] = std::array::from_fn(|index| {
                let mut colour = attachment(&textures[index].1, wgpu::Color::BLACK, true);
                colour.ops.load = load(backgrounds[index]);
                Some(colour)
            });
            let mut pass = probes
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("pick solids"),
                    color_attachments: &colours,
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: if first {
                                wgpu::LoadOp::Clear(0.0)
                            } else {
                                wgpu::LoadOp::Load
                            },
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    occlusion_query_set: Some(&queries),
                    ..wgpu::RenderPassDescriptor::default()
                });
            target.set_drawn_viewport(&mut pass);
            pass.set_scissor_rect(probes.pixel[0], probes.pixel[1], 1, 1);
            if let Some(atmosphere) = self.mounted.atmosphere.as_ref().filter(|_| first) {
                atmosphere.draw(&mut pass, look.frame.exposure_side, &target.draws);
            }
            self.bind_forward(
                &mut pass,
                target,
                &look.group,
                look.frame.exposure_side,
                CameraDraw::Forward,
            )?;
            let mut picked = PickPass {
                pass: &mut pass,
                view: look.view,
                things: Vec::new(),
                seen: 0,
                from: things.len(),
                only: None,
            };
            let group = (&look.group, look.offset);
            self.draw_rows(&mut picked, group, &|slot| {
                self.row_box(slot)
                    .is_none_or(|filled| look.view.reaches(filled))
            })?;
            if let Some(contribution) = contribution {
                self.bind_forward(
                    picked.pass,
                    target,
                    &look.group,
                    look.frame.exposure_side,
                    CameraDraw::Forward,
                )?;
                contribution.draw_picked(&mut picked);
                if first && contribution.shades() {
                    let side = look.frame.exposure_side;
                    self.light_shaded(picked.pass, target, &look.group, side, true)?;
                }
            }
            let (seen, window) = (picked.seen, picked.things);
            drop(pass);
            probes.resolve(&queries, u32::try_from(window.len()).unwrap_or(0));
            things.extend(window);
            if things.len() >= seen {
                break;
            }
        }
        let colour = probes.copy(&textures[0].0);
        let depth = self.hold_depth(&depth_view, probes);
        let camera = RasterCamera::looking(
            look.frame.camera,
            Mat4::from_cols_array_2d(&look.view.view_proj),
        );
        Ok(Solids {
            things,
            colour,
            place: depth.map(|depth| Place {
                depth,
                clip: look.clip.map(f64::from),
                camera,
            }),
        })
    }

    /// Draw every row of the scene's own table, by its slot, that `admits`.
    pub(super) fn draw_rows(
        &self,
        picked: &mut PickPass<'_, '_>,
        group: (&wgpu::BindGroup, u32),
        admits: &dyn Fn(u32) -> bool,
    ) -> Result<(), RenderError> {
        let view = self
            .mounted
            .pending_view
            .as_ref()
            .unwrap_or(&self.mounted.view_sample);
        let pick_slot = |row| {
            self.instance_upload
                .visible_part(row, self.mounted.view_id.audience())
                .filter(|&slot| admits(slot))
        };
        if let Some(route) = &self.bucket_route {
            let orthographic = matches!(view.projection(), super::Projection::OrthographicFixture);
            return route.draw_picked(
                picked,
                group,
                &self.mesh_arena,
                (orthographic, self.draws_dry_material()),
                self.row_materials
                    .as_ref()
                    .map(|rows| (rows, &self.materials)),
                pick_slot,
            );
        }
        let indices = 0..self.cube_draw.0.end - self.cube_draw.0.start;
        for row in self.instance_upload.draw_ranges().flatten() {
            if let Some(slot) = pick_slot(row) {
                picked.thing(Thing::Instance(slot), |pass| {
                    pass.draw_indexed(indices.clone(), self.cube_draw.1, row..row + 1);
                });
            }
        }
        Ok(())
    }

    /// The box in the world that one row of the scene's table fills, all tick.
    pub(super) fn row_box(&self, slot: u32) -> Option<ShadowBounds> {
        let (rows, places) = self.instance_upload.placed_rows();
        let row = rows.get(*places.get(slot as usize)? as usize)?;
        let bounds = caster_box(self.caster_boxes.as_deref(), slot as usize).filled(row)?;
        let reach = self
            .surfaces
            .as_ref()
            .and_then(|surface| surface.stage().shaders.reach(row.material() as usize));
        match reach {
            Some(by) => bounds.expanded([by; 3]),
            None => Some(bounds),
        }
    }

    /// Read the solid things' depth at the pixel.
    fn hold_depth(&self, depth: &wgpu::TextureView, probes: &mut Probes<'_>) -> Option<u64> {
        let site = self.capabilities.site();
        let shader = crate::features::programs::Shader::PickDepth.compile(site, "pick depth");
        let pipeline = site.compute(&wgpu::ComputePipelineDescriptor {
            label: Some("pick depth"),
            layout: None,
            module: &shader,
            entry_point: Some("hold"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let [x, y] = probes.pixel;
        let pixel = site.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("pick pixel"),
            contents: bytemuck::bytes_of(&[x, y, 0, 0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let held = site.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pick depth"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let group = site.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pick depth"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: pixel.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: held.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = probes
                .encoder
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("pick depth"),
                    timestamp_writes: None,
                });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        probes.copy_buffer(&held)
    }

    /// Draw what lies over the solid things, each alone, the front one first.
    fn pick_layers(
        &self,
        target: &OffscreenTarget,
        contribution: &dyn FeatureEntry,
        look: &Look,
        extent: [u32; 2],
        probes: &mut Probes<'_>,
    ) -> Result<bool, RenderError> {
        let mut left = MOST_LAYERS;
        for (index, declaration) in self.effect_graph.after_opaque.iter().enumerate().rev() {
            if !matches!(
                declaration.kind,
                AfterOpaqueKind::Render | AfterOpaqueKind::LitRender
            ) || (declaration.cadence == EffectCadence::Skippable
                && !contribution.after_opaque_runs(index, &look.frame))
            {
                continue;
            }
            let things = contribution.late_things(index, &look.view, &look.frame);
            for thing in things.into_iter().rev() {
                if left == 0 {
                    return Ok(true);
                }
                left -= 1;
                let mut places = [None; 2];
                for (place, clear) in places
                    .iter_mut()
                    .zip([wgpu::Color::TRANSPARENT, wgpu::Color::WHITE])
                {
                    *place = self.draw_layer(
                        target,
                        contribution,
                        look,
                        (index, &thing, clear),
                        probes,
                    )?;
                }
                let bounds = contribution.thing_bounds(&thing).and_then(|filled| {
                    let flat = screen_box(look.view.view_proj, box_corners(filled), extent)?;
                    Some(LensPicture::box_before(self.display.bend(), flat, extent))
                });
                if let [Some(black), Some(white)] = places {
                    probes.layer(thing, bounds, [black, white]);
                }
            }
        }
        Ok(false)
    }

    /// Draw one of a late pass's things over a plain colour, as the frame draws the pass.
    fn draw_layer(
        &self,
        target: &OffscreenTarget,
        contribution: &dyn FeatureEntry,
        look: &Look,
        (index, thing, clear): (usize, &Thing, wgpu::Color),
        probes: &mut Probes<'_>,
    ) -> Result<Option<u64>, RenderError> {
        let declaration = &self.effect_graph.after_opaque[index];
        let textures = [SCENE_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT].map(|format| {
            let texture = probes.colour(format);
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        });
        // A displaced surface tests and writes its own depth, over the solid things'.
        let depth = declaration.write_depth.then(|| {
            let (solid, own) = (probes.depth(false), probes.depth(true));
            probes.encoder.copy_texture_to_texture(
                solid.as_image_copy(),
                own.as_image_copy(),
                own.size(),
            );
            own.create_view(&wgpu::TextureViewDescriptor::default())
        });
        let colours: [_; 3] = std::array::from_fn(|place| {
            let clear = if place == 0 {
                clear
            } else {
                wgpu::Color::TRANSPARENT
            };
            Some(attachment(&textures[place].1, clear, place == 0))
        });
        {
            let mut pass = probes
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("pick layer"),
                    color_attachments: &colours,
                    depth_stencil_attachment: depth.as_ref().map(|view| {
                        wgpu::RenderPassDepthStencilAttachment {
                            view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Discard,
                            }),
                            stencil_ops: None,
                        }
                    }),
                    ..wgpu::RenderPassDescriptor::default()
                });
            target.set_drawn_viewport(&mut pass);
            pass.set_scissor_rect(probes.pixel[0], probes.pixel[1], 1, 1);
            super::view_uniform::ViewBinding::new(
                &look.group,
                look.offset,
                self.bucket_route.is_some(),
            )
            .render(&mut pass, 0);
            if declaration.kind == AfterOpaqueKind::LitRender {
                self.bind_forward_lighting(&mut pass, target, look.frame.exposure_side)?;
                if declaration.depth {
                    pass.set_bind_group(2, target.effects.inputs(index)?, &[]);
                }
            } else {
                pass.set_bind_group(1, target.effects.inputs(index)?, &[]);
            }
            contribution.draw_late_thing(index, thing, &mut pass, &look.frame);
        }
        Ok(probes.copy(&textures[0].0))
    }

    /// The box a thing fills on the last picture drawn, in its pixels.
    pub(crate) fn thing_box(
        &self,
        contribution: Option<&dyn FeatureEntry>,
        thing: &Thing,
        extent: [u32; 2],
        projection: Option<[[f32; 4]; 4]>,
    ) -> Option<[f32; 4]> {
        let filled = match thing {
            Thing::Instance(slot) => self.row_box(*slot),
            _ => contribution?.thing_bounds(thing),
        }?;
        let view = self
            .mounted
            .pending_view
            .as_ref()
            .unwrap_or(&self.mounted.view_sample);
        let flat = screen_box(
            projection.unwrap_or_else(|| view.view_proj_columns()),
            box_corners(filled),
            extent,
        )?;
        Some(LensPicture::box_before(self.display.bend(), flat, extent))
    }
}
