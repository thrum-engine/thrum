#[cfg(all(test, not(target_arch = "wasm32")))]
mod budget_tests;
pub(super) mod camera;
mod carried;
#[cfg(test)]
pub(crate) mod frame_tests;
pub(crate) mod grid;
pub(crate) mod hollow_tiles;
mod mesh;
use mesh::WaterDraw;
mod passes;
mod pipeline;
pub use passes::SURFACE_PASS;
use passes::{
    Roster, declaration, film_declaration, overlay_declaration, rain_streaks_declaration,
};
pub(super) use passes::{WaterDrawKey, WaterPassKey};
mod portable;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod resize;
mod river_helpers;
mod spray;
mod surface;
use super::{river_work, underwater::glass::Glass};
use pipeline::{SurfaceDraw, UnderwaterPipelines, create_pipeline};
pub(super) mod support;
pub(super) use carried::Carried;
mod mirror_bindings;
mod shaders;
use mirror_bindings::Bindings;
#[cfg(not(target_arch = "wasm32"))]
use shaders::sampled_textures;
use shaders::{
    BEACH_FILM, RIVER_LENS_CELLS, ShaderOptics, SurfaceWaves, UNUSED_UNDERSIDE, WET_GROUND_BINDING,
    compose_rain_film, compose_shore_support, has_tidal_join, overlay_source, shader_source,
    surface_mesh,
};

use super::{
    Profile,
    caustics::{Caustics, SurfaceWake, shafts},
    falls,
    foam::{self, gpu::Foam},
    interaction::{self, gpu::Interaction},
    map_gpu::{self, MapGpu},
    optics::{self, gather::Gather, mirror::Mirrors},
    overlay::depth::Depth,
    query::{
        QueryMailbox,
        gpu::{self, Readback},
    },
    rain::Rain,
    surf::{SurfGpu, cache::Cache},
    underwater::{cut_gpu::Cut, history::History, storage},
};
use thrum_render::binding;
use thrum_render::{
    atmosphere::EnvironmentProducts,
    contribution::{AfterOpaquePass, EffectGraph, SceneSurface},
    runtime::PipelineDevice,
};

pub(super) struct WaterWorldState {
    view_epoch: std::sync::Arc<()>,
    pub(super) caustics: Option<Caustics>,
    pub(super) shafts: Option<shafts::Shafts>,
    pub(super) ambient: Option<thrum_sea::Ambient>,
    pub(super) roster: Roster,
    pub(super) wave_history: Option<super::wave_history::WaveHistory>,
    pub(super) rain: Option<Rain>,
    pub(super) query: Option<Readback>,
    pub(super) interaction: Option<Interaction>,
    pub(super) foam: Option<Foam>,
    pub(super) impact_spray: Option<foam::gpu::ImpactSpray>,
    pub(super) sheet: Option<falls::sheet::Sheet>,
    pub(super) plunges: Option<falls::plunge::Plunges>,
    pub(super) environment: EnvironmentProducts,
    pub(super) gather: Option<Gather>,
    pub(super) mirrors: Option<Mirrors>,
    pub(super) mirror_visibility: Option<optics::mirror::visibility::Visibility>,
    surface_bindings: Option<Bindings>,
    #[cfg(not(target_arch = "wasm32"))]
    overlay_bindings: Option<Bindings>,
    film_mirror_bindings: Option<Bindings>,
    pub(super) pipeline: thrum_render::runtime::RenderPipeline,
    pub(super) sea_depth: Option<thrum_render::runtime::RenderPipeline>,
    pub(super) river_pipeline: Option<thrum_render::runtime::RenderPipeline>,
    pub(super) film: Option<thrum_render::runtime::RenderPipeline>,
    pub(super) film_group: Option<wgpu::BindGroup>,
    overlay: Option<thrum_render::runtime::RenderPipeline>,
    overlay_inputs: Option<wgpu::BindGroup>,
    pub(super) overlay_depth: Option<Depth>,
    pub(super) query_markers: Option<super::overlay::QueryMarkers>,
    spray: Option<thrum_render::runtime::RenderPipeline>,
    rain_streaks: Option<thrum_render::runtime::RenderPipeline>,
    rain_streaks_group: Option<wgpu::BindGroup>,
    pub(super) surface_sampled_textures: Option<usize>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) river_operations: Option<u64>,
    pub(super) wet_ground: Option<thrum_render::wetness::PreparedWetness>,
    standing_film: bool,
    pub(super) underwater: Option<UnderwaterPipelines>,
    pub(super) parameters: wgpu::Buffer,
    pub(super) group: wgpu::BindGroup,
    pattern: Option<Pattern>,
    pub(super) mesh: wgpu::Buffer,
    pub(super) vertices: u32,
    pub(super) rest_mesh: Option<super::underwater::RestMesh>,
    pub(super) lens_cut: Option<Cut>,
    pub(super) lens_history: Option<History>,
    pub(super) glass: Option<Glass>,
    pub(super) queue: wgpu::Queue,
    pub(super) map: Option<MapGpu>,
    pub(super) surf: Option<SurfGpu>,
    pub(super) surf_cache: Option<Cache>,
    pub(super) bodies: Vec<(String, u32)>,
    pub(super) indices: Option<wgpu::Buffer>,
    pub(super) draws: Vec<WaterDraw>,
    pub(super) surface_indices: [usize; 2],
    pub(super) river_work: Option<wgpu::Buffer>,
    // Encoding borrows the contribution immutably. Only publish this
    // scalar with the matching successful submission.
    pub(super) recorded_indices: std::sync::atomic::AtomicUsize,
    pub(super) hollow_tiles: Option<hollow_tiles::HollowTiles>,
}
struct SurfacePipelines {
    sampled_textures: Option<usize>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    river_operations: Option<u64>,
    sheet: thrum_render::runtime::RenderPipeline,
    sea_depth: Option<thrum_render::runtime::RenderPipeline>,
    river: Option<thrum_render::runtime::RenderPipeline>,
    film: Option<thrum_render::runtime::RenderPipeline>,
    overlay: Option<thrum_render::runtime::RenderPipeline>,
    spray: Option<thrum_render::runtime::RenderPipeline>,
    rain_streaks: Option<thrum_render::runtime::RenderPipeline>,
    underwater: Option<UnderwaterPipelines>,
    lens_shader: Option<thrum_render::runtime::PipelineInput<wgpu::ShaderModule>>,
    caustics: Option<Caustics>,
}

struct Pattern {
    device: PipelineDevice,
    layout: wgpu::BindGroupLayout,
    film_layout: Option<wgpu::BindGroupLayout>,
    samplers: FieldSamplers,
    shaft_image: Option<shafts::Image>,
    bound: Option<BoundPattern>,
    submitted: Option<u64>,
}
struct BoundPattern {
    serial: u64,
    surface: wgpu::BindGroup,
    film: Option<wgpu::BindGroup>,
}
impl WaterWorldState {
    /// Release presentation and keep the tick's state for the next preparation.
    pub(crate) fn into_carried(self) -> Carried {
        Carried {
            map: self.map,
            surf: self.surf,
            ambient: self.ambient,
            parameters: Some(self.parameters),
            interaction: self.interaction,
            query: self.query,
            foam: self.foam,
        }
    }

    pub(super) fn spray(&self) -> spray::Spray<'_> {
        spray::Spray {
            sheet: self.sheet.as_ref(),
            pipeline: self.spray.as_ref(),
            impacts: self.impact_spray.as_ref(),
            foam: self.foam.as_ref(),
            environment: &self.environment,
            field: self.render_group(),
        }
    }

    pub(super) fn draw_rain_streaks(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &thrum_render::contribution::ContributionFrame,
    ) {
        let pipeline = self
            .rain_streaks
            .as_ref()
            .expect("prepared rain streaks pass");
        pass.set_pipeline(pipeline);
        pass.set_bind_group(
            2,
            self.environment
                .group(frame.exposure_side)
                .expect("exposure side"),
            &[],
        );
        pass.set_bind_group(
            3,
            self.rain_streaks_group
                .as_ref()
                .unwrap_or_else(|| self.render_group()),
            &[],
        );
        let instances = self.rain.as_ref().expect("prepared rain").instances();
        pass.draw(0..6, 0..instances);
    }

    pub(super) fn draw_overlay(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &thrum_render::contribution::ContributionFrame,
        reduced: bool,
        displacement: [f32; 2],
    ) {
        let Some((pipeline, indices)) = self.overlay.as_ref().zip(self.indices.as_ref()) else {
            return;
        };
        pass.set_pipeline(pipeline);
        if let Some(inputs) = &self.overlay_inputs {
            pass.set_bind_group(1, inputs, &[]);
        }
        pass.set_bind_group(
            2,
            self.environment
                .group(frame.exposure_side)
                .expect("exposure side"),
            &[],
        );
        pass.set_bind_group(3, self.render_group(), &[]);
        pass.set_vertex_buffer(0, self.mesh.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        for draw in &self.draws {
            let triangles = draw.indices(reduced);
            if !triangles.is_empty() && draw.visible(frame, displacement) {
                pass.draw_indexed(triangles, 0, 0..1);
            }
        }
    }
    pub(super) fn film_reader(&self) -> Option<optics::BodyBounds> {
        self.wet_ground
            .as_ref()
            .filter(|_| self.standing_film)
            .and_then(super::wet_ground::film_bounds)
    }

    pub(super) fn render_group(&self) -> &wgpu::BindGroup {
        self.pattern
            .as_ref()
            .and_then(|pattern| pattern.bound.as_ref())
            .map_or(&self.group, |bound| &bound.surface)
    }

    pub(super) fn standing_group(&self) -> Option<&wgpu::BindGroup> {
        self.pattern
            .as_ref()
            .and_then(|p| p.bound.as_ref())
            .and_then(|bound| bound.film.as_ref())
            .or(self.film_group.as_ref())
    }

    pub(super) fn record_pattern(
        &mut self,
        lease: &thrum_asset_gpu::ProductLease,
        generation: u64,
    ) -> bool {
        let Some(pattern) = &mut self.pattern else {
            return false;
        };
        let offer = lease.offered();
        let product = offer
            .as_ref()
            .and_then(|set| set.products.first())
            .filter(|product| product.device_generation == generation);
        let serial = product.map(|product| product.serial);
        if pattern.bound.as_ref().map(|bound| bound.serial) != serial {
            pattern.bound = product.map(|product| {
                let view = self.map.as_ref().map(MapGpu::view);
                let mut entries = field_entries(
                    &self.parameters,
                    self.ambient.as_ref().map(thrum_sea::Ambient::surface_views),
                    Some(&pattern.samplers),
                    self.map.as_ref().zip(view.as_ref()),
                    self.interaction.as_ref(),
                );
                if let Some(rain) = &self.rain {
                    entries.extend(rain.entries());
                }
                entries.extend(self.foam.as_ref().expect("foam pattern").sample_entries());
                entries.push(pattern_entry(&product.view));
                if let Some(cache) = &self.surf_cache {
                    entries.push(cache.surface_entry());
                }
                if let Some(gather) = &self.gather {
                    entries.push(optics::entry(&gather.buffer));
                }
                if let Some(wet) = self.wet_ground.as_ref().filter(|_| !self.standing_film) {
                    entries.push(wet.entry(WET_GROUND_BINDING));
                }
                if let Some(cut) = &self.lens_cut {
                    entries.extend(cut.render_entries(&self.mesh));
                }
                if let Some(image) = &pattern.shaft_image {
                    entries.push(image.read_entry());
                }
                if let Some(interaction) = &self.interaction {
                    entries.extend(interaction.history_entries());
                }
                if let Some(history) = &self.wave_history {
                    entries.extend(history.entries());
                }
                if let Some(history) = &self.lens_history {
                    entries.extend(history.entries());
                }
                if let Some(work) = &self.river_work {
                    entries.push(river_work::entry(work));
                }
                if let Some(mirrors) = &self.mirrors {
                    entries.extend(mirrors.entries());
                }
                let surface = pattern
                    .device
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("water field with foam pattern"),
                        layout: &pattern.layout,
                        entries: &entries,
                    });
                let film = pattern
                    .film_layout
                    .as_ref()
                    .zip(self.wet_ground.as_ref())
                    .map(|(layout, wet)| {
                        entries.retain(|entry| portable::film_uses(entry.binding, true));
                        entries.push(wet.entry(WET_GROUND_BINDING));
                        pattern
                            .device
                            .create_bind_group(&wgpu::BindGroupDescriptor {
                                label: Some("standing film with foam pattern"),
                                layout,
                                entries: &entries,
                            })
                    });
                BoundPattern {
                    serial: product.serial,
                    surface,
                    film,
                }
            });
        }
        serial != pattern.submitted
    }

    pub(super) fn submit_pattern(&mut self) -> (Option<u64>, bool) {
        self.pattern.as_mut().map_or((None, false), |pattern| {
            let serial = pattern.bound.as_ref().map(|bound| bound.serial);
            let changed = serial != pattern.submitted;
            pattern.submitted = serial;
            (serial, changed)
        })
    }

    pub(super) fn graph(&self) -> EffectGraph {
        self.roster.graph.clone()
    }

    pub(super) fn target(
        &self,
        index: usize,
    ) -> Option<&thrum_render::contribution::EffectDrawTarget> {
        let local = self.roster.caustic(index)?;
        self.caustics.as_ref()?.target(local)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn draw_targets(
        &self,
    ) -> Vec<(usize, thrum_render::contribution::EffectDrawTarget)> {
        (0..self.roster.effects.len())
            .filter_map(|index| self.target(index).cloned().map(|view| (index, view)))
            .collect()
    }

    fn declare_cut(
        &self,
        keys: &mut Roster,
        graph: &mut EffectGraph,
        surface: &mut AfterOpaquePass,
        gather_index: usize,
    ) -> Option<thrum_render::contribution::EffectAccess> {
        use thrum_render::{
            contribution::EffectAccess,
            graph::{AccessKind, ResourceDescriptor, ResourceScope},
        };
        let cut = self.lens_cut.as_ref()?;
        let buffer = cut.output();
        let resource = graph.resources.len();
        graph.resources.push((
            ResourceDescriptor::Buffer {
                bytes: buffer.size(),
                usage: buffer.usage(),
            },
            ResourceScope::Persistent {
                owner: 0x6c65_6e73,
                epoch: 0,
                initialized: true,
            },
        ));
        let read = EffectAccess {
            resource,
            range: 0..buffer.size(),
            kind: AccessKind::StorageRead,
            view: None,
            history: None,
        };
        let mut pass = Cut::declaration(gather_index);
        pass.accesses.clone_from(&surface.accesses);
        pass.accesses.push(EffectAccess {
            kind: AccessKind::StorageWrite,
            ..read.clone()
        });
        // Its roster index follows the gather, before either water draw.
        keys.after.push(WaterDrawKey::LensCut);
        graph.after_opaque.push(pass);
        surface.accesses.push(read.clone());
        Some(read)
    }

    fn declare(&self) -> Roster {
        let mut keys = Roster::default();
        let mut graph = self
            .ambient
            .as_ref()
            .map_or_else(EffectGraph::default, thrum_sea::Ambient::graph);
        let flow = self
            .ambient
            .as_ref()
            .and_then(thrum_sea::Ambient::flow_pass_start);
        keys.extend(graph.passes.len(), |i| {
            if flow.is_some_and(|first| i >= first) {
                WaterPassKey::Flow(i)
            } else {
                WaterPassKey::Ambient(i)
            }
        });
        graph.late_sun_visibility = self
            .map
            .as_ref()
            .is_some_and(|map| map.hollows_entry().is_some() || map.has_rivers());
        let wake = self.interaction.as_ref().map(|interaction| {
            keys.effects.push(WaterPassKey::Interaction);
            interaction.declare(&mut graph)
        });
        if self.query.is_some() {
            Readback::declare(self.ambient.as_ref(), &mut graph, wake.clone());
        }
        let surface_gather = self.gather.as_ref().is_some_and(|gather| gather.surface);
        let mut surface = declaration(surface_gather);
        surface.accesses = self
            .ambient
            .as_ref()
            .map_or_else(Vec::new, thrum_sea::Ambient::filtered_accesses);
        surface.accesses.extend(wake.clone());
        let mut caustic_reads = self.caustics.as_ref().map(|_| surface.accesses.clone());
        let surf_cache = self.surf_cache.as_ref().map(|cache| {
            keys.effects.push(WaterPassKey::SurfCache);
            cache.declare(&mut graph)
        });
        let foam_read = self.foam.as_ref().map(|foam| {
            keys.effects.push(WaterPassKey::Foam);
            foam.declare(&mut graph, surface.accesses.clone())
        });
        surface.accesses.extend(foam_read.clone());
        if let Some(rain) = &self.rain {
            let bands = rain.bands.declare(&mut graph);
            keys.extend(graph.passes.len(), WaterPassKey::Rain);
            if let Some(reads) = &mut caustic_reads {
                reads.extend_from_slice(&bands);
            }
            surface.accesses.extend(bands);
        }
        graph.opaque_reads.clear();
        let caustic_field =
            self.caustics
                .as_ref()
                .zip(caustic_reads.as_ref())
                .and_then(|(caustics, reads)| {
                    let field = caustics.declare(&mut graph, reads);
                    keys.extend(graph.passes.len(), WaterPassKey::Caustics);
                    field
                });
        if let Some(mirrors) = &self.mirrors {
            keys.after.push(WaterDrawKey::Mirror);
            surface.accesses.extend(mirrors.declare(&mut graph));
        }
        // The mirror filter only reads secondary views. Sample main opaque
        // depth before the sheet or the water surface can write to it.
        if let Some(visibility) = &self.mirror_visibility {
            keys.after.push(WaterDrawKey::Visibility);
            visibility.declare(&mut graph);
        }
        if self.sheet.is_some() {
            let mut sheet = falls::sheet::declaration(false);
            sheet.accesses.extend(wake);
            sheet.accesses.extend(foam_read);
            let mut translucent = falls::sheet::declaration(true);
            translucent.accesses.clone_from(&sheet.accesses);
            keys.after
                .extend([WaterDrawKey::Sheet, WaterDrawKey::TranslucentSheet]);
            graph.after_opaque.extend([sheet, translucent]);
        }
        let gather_index = graph.after_opaque.len();
        if surface_gather {
            surface.images = optics::sampled(gather_index);
        }
        if self.gather.is_some() {
            keys.after.push(WaterDrawKey::Gather);
            graph.after_opaque.push(optics::declaration());
        }
        let film = self.film.as_ref().map(|_| {
            let mut film = film_declaration(self.standing_film);
            if self.standing_film {
                film.images = optics::sampled(gather_index);
            }
            film.accesses.clone_from(&surface.accesses);
            if let Some((cache, access)) = self.surf_cache.as_ref().zip(surf_cache.as_ref()) {
                film.accesses.extend(cache.coating_read(access));
            }
            film
        });
        surface.accesses.extend(surf_cache);
        let cut_input = self.declare_cut(&mut keys, &mut graph, &mut surface, gather_index);
        if let Some(film) = film {
            keys.after.push(WaterDrawKey::Film);
            graph.after_opaque.push(film);
        }
        let lens_coverage = self.lens_history.as_ref().map(|history| {
            keys.after.push(WaterDrawKey::LensResolve);
            history.declare(&mut graph, &surface.accesses)
        });
        if let Some((shafts, field)) = self.shafts.as_ref().zip(caustic_field) {
            keys.after.push(WaterDrawKey::Shafts);
            let read = shafts.declare(&mut graph, field, &surface.accesses, gather_index);
            surface.accesses.push(read);
        }
        if let Some(read) = lens_coverage.clone() {
            let mut reject = History::compare_pass();
            reject.accesses.push(read.clone());
            keys.after.push(WaterDrawKey::LensCompare);
            graph.after_opaque.push(reject);
            surface.accesses.push(read);
        }
        let surface_accesses = surface.accesses.clone();
        if let Some(work) = &self.river_work {
            surface.accesses.push(river_work::declare(work, &mut graph));
        }
        keys.after.push(WaterDrawKey::Surface);
        graph.after_opaque.push(surface);
        if self.spray().airborne() {
            let mut spray = passes::spray_declaration();
            spray.accesses.clone_from(&surface_accesses);
            keys.after.push(WaterDrawKey::Spray);
            graph.after_opaque.push(spray);
        }
        if self.rain_streaks.is_some() {
            let mut streaks = rain_streaks_declaration();
            streaks.accesses.clone_from(&surface_accesses);
            keys.after.push(WaterDrawKey::Streaks);
            graph.after_opaque.push(streaks);
        }
        if let Some(glass) = &self.glass {
            keys.after
                .extend([WaterDrawKey::WetGlass, WaterDrawKey::DrawGlass]);
            glass.declare(
                &mut graph,
                cut_input.expect("lens cut"),
                lens_coverage.expect("lens coverage"),
            );
        }
        if self.overlay.is_some() {
            let mut overlay = overlay_declaration();
            overlay.accesses = surface_accesses;
            if let Some(depth) = &self.overlay_depth {
                keys.after.push(WaterDrawKey::OverlayDepth);
                overlay.accesses.push(depth.declare(&mut graph));
            }
            keys.after.push(WaterDrawKey::Overlay);
            graph.after_opaque.push(overlay);
        }
        assert_eq!(
            keys.effects.len(),
            graph.passes.len(),
            "water effect declarations"
        );
        assert_eq!(
            keys.after.len(),
            graph.after_opaque.len(),
            "water draw declarations"
        );
        keys.graph = graph;
        keys
    }
}
#[expect(
    clippy::too_many_lines,
    reason = "one preparation transaction for shared water resources and pipelines"
)]
pub(super) fn new(
    surface: &SceneSurface<'_>,
    (profile, caustic_projection): (Profile, super::CausticProjection),
    map: &thrum_water_model::Map,
    mapped: bool,
    long_components: usize,
    (live_waves, static_crests, chart_reach): (bool, bool, Option<f32>),
    field_overlay: Option<&super::OverlaySelection>,
    spatial_rain: Option<&super::SpatialRain>,
    mailbox: Option<QueryMailbox>,
    interaction: Option<interaction::Mailbox>,
    previous_interaction: Option<interaction::Report>,
    whitewater: Option<(foam::Whitewater, foam::Report)>,
    (measure_surf_work, lens_tap, measure_river_work): (bool, Option<&super::LensTap>, bool),
    (falls, gather_tap): (Option<&falls::Falls>, Option<&optics::GatherTap>),
    (thrown_water, impact_wind, carried, lent_pattern): (
        bool,
        Option<[f32; 2]>,
        Option<Carried>,
        bool,
    ),
) -> Result<WaterWorldState, String> {
    let device = surface.device;
    let carried = carried.unwrap_or_default();
    let map_gpu = carried::map(carried.map, surface, mapped.then_some(map))?;
    let surf = carried::surf(carried.surf, surface, map, mapped && !profile.omit_waves)?;
    let tidal_grid = mapped && map.surf_profile().is_none() && has_tidal_join(map);
    let overlay_depth = field_overlay.and_then(|_| Depth::new(surface));
    let overlay_surf = surf.as_ref().filter(|_| field_overlay.is_some());
    #[cfg(not(target_arch = "wasm32"))]
    let mut overlay_bindings = None;
    let overlay_inputs = (overlay_surf.is_some() || overlay_depth.is_some()).then(|| {
        let mut bindings = Vec::new();
        let mut entries = Vec::new();
        if let Some(surf) = overlay_surf {
            bindings.extend_from_slice(&SurfGpu::layout(0, wgpu::ShaderStages::FRAGMENT)[..3]);
            entries.extend_from_slice(&surf.entries(0)[..3]);
        }
        if let Some(depth) = &overlay_depth {
            bindings.push(Depth::layout());
            entries.push(depth.entry());
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water overlay inputs"),
            entries: &bindings,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water overlay inputs"),
            layout: &layout,
            entries: &entries,
        });
        #[cfg(not(target_arch = "wasm32"))]
        if overlay_depth.is_some() {
            overlay_bindings = Some(Bindings::new(device, &layout, &entries));
        }
        (layout, group)
    });
    let mut geometry = surface_mesh(
        mapped.then_some(map),
        tidal_grid,
        surf.is_some(),
        profile.underwater,
        profile.ripple_focus,
        chart_reach.filter(|_| surf.is_none() && !live_waves && !static_crests),
    );
    geometry.prepare_spans();
    let count = u32::try_from(geometry.vertices.len()).map_err(|e| e.to_string())?;
    let (mesh, indices) = geometry.upload(device, surf.is_some() || profile.underwater)?;
    let surf_cache = surf
        .as_ref()
        .map(|surf| {
            let section = profile
                .optics
                .and_then(|_| map.surf_profile()?.section.breaker());
            Cache::new(
                (device, surface.queue),
                map_gpu.as_ref().expect("mapped surf"),
                (surf, section),
                (&mesh, geometry.plunge_centre.map(|n| n as f32 * 0.25)),
                count,
                (whitewater.is_some() || field_overlay.is_some())
                    .then(|| (map.bed().lattice().2, whitewater.is_some())),
                measure_surf_work,
            )
        })
        .transpose()
        .map_err(|error| error.to_string())?;
    let flow_profile = (mapped && !profile.omit_waves)
        .then(|| map.flow_bands())
        .flatten();
    let ambient = if profile.omit_waves {
        None
    } else if let Some(ambient) = carried.ambient {
        Some(ambient)
    } else {
        Some(
            if let Some(flow) = flow_profile {
                thrum_sea::Ambient::with_flow_bands(
                    device,
                    surface.queue,
                    profile.waves,
                    map.rain().is_some(),
                    flow,
                )
            } else if map.rain().is_some() {
                thrum_sea::Ambient::with_rain(device, profile.waves)
            } else if live_waves {
                thrum_sea::Ambient::with_live_forcing(device, profile.waves)
            } else {
                thrum_sea::Ambient::new(device, profile.waves)
            }
            .map_err(|error| error.to_string())?,
        )
    };
    let flow = flow_profile
        .zip(
            ambient
                .as_ref()
                .and_then(thrum_sea::Ambient::flow_first_layer),
        )
        .map(|(flow, first)| (flow.profile(), first));
    let wind_samplers = (ambient.is_some() || whitewater.is_some())
        .then(|| field_samplers(surface, 0.0, ambient.is_some()));
    let rain = map
        .rain()
        .zip(ambient.as_ref())
        .map(|(model, ambient)| {
            Rain::new(
                device,
                surface.queue,
                model,
                spatial_rain,
                ambient.filtered_texture(0).expect("cascade array"),
                wind_samplers
                    .as_ref()
                    .expect("wind samplers")
                    .periodic
                    .clone(),
            )
        })
        .transpose()?;
    let interaction = carried.interaction.or_else(|| {
        interaction.map(|mailbox| {
            Interaction::new(
                device,
                mailbox,
                previous_interaction.unwrap_or_default(),
                map_gpu.as_ref().is_some_and(MapGpu::has_rivers)
                    && map_gpu::varying_river_current(map),
                profile.underwater,
            )
        })
    });
    let marker_capacity = mailbox
        .as_ref()
        .filter(|_| field_overlay.is_some())
        .map(QueryMailbox::marker_capacity)
        .filter(|&count| count > 0);
    let query = if let Some(query) = carried.query {
        Some(query)
    } else if let Some(mailbox) = mailbox {
        let rivers = map_gpu.as_ref().is_some_and(MapGpu::has_rivers);
        gpu::validate(
            profile.query.expect("enabled query limits"),
            &surface.limits,
            surf.is_some(),
            interaction.is_some(),
            rivers,
            flow,
        )?;
        let query_map = surf
            .as_ref()
            .map(|surf| MapGpu::new(device, surface.queue, map).map(|map| (map, surf)))
            .transpose()
            .map_err(|error| error.to_string())?;
        Some(Readback::new(
            device,
            ambient.as_ref(),
            mailbox,
            interaction.as_ref(),
            query_map,
            long_components,
            map.body(1).is_none(),
            rivers,
            flow,
        ))
    } else {
        None
    };
    let plunge_capacity = falls.map(falls::plunge::Plunges::capacity);
    let projection = surface
        .wetness
        .filter(|wet| wet.uses(super::wet_ground::SOURCE));
    let standing_film = !profile.omit_standing_film
        && mapped
        && projection.is_some()
        && map_gpu
            .as_ref()
            .is_some_and(|map| map.hollows_entry().is_some());
    let wet_ground = projection.filter(|_| standing_film || mapped && whitewater.is_some());
    let gathers = profile.optics.is_some() || standing_film;
    let parameters = carried::parameters(carried.parameters, device);
    let mut entries: Vec<_> = (0..5)
        .filter(|&binding| {
            binding == 0 || ambient.is_some() || binding == 3 && whitewater.is_some()
        })
        .map(|binding| {
            let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT;
            if binding == 0 {
                binding::uniform(binding, visibility, 0)
            } else if binding <= 2 {
                binding::texture(
                    binding,
                    visibility,
                    wgpu::TextureSampleType::Float { filterable: true },
                    wgpu::TextureViewDimension::D2Array,
                )
            } else {
                binding::sampler(binding, visibility, wgpu::SamplerBindingType::Filtering)
            }
        })
        .collect();
    if mapped {
        let stages = wgpu::ShaderStages::VERTEX_FRAGMENT;
        entries.extend(map_gpu.as_ref().expect("mapped water").bindings(stages));
        entries.extend(
            map_gpu
                .as_ref()
                .and_then(|map| map.hollows_bindings(stages)),
        );
    }
    if interaction.is_some() {
        entries.extend(Interaction::sample_layout(
            7,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
        ));
    }
    let map_view = map_gpu.as_ref().filter(|_| mapped).map(MapGpu::view);
    let mut bindings = field_entries(
        &parameters,
        ambient.as_ref().map(thrum_sea::Ambient::filtered_views),
        wind_samplers.as_ref(),
        map_gpu.as_ref().zip(map_view.as_ref()),
        interaction.as_ref(),
    );
    let spray = thrown_water;
    let mut carried_foam = carried.foam;
    let foam = if carried_foam
        .as_ref()
        .is_some_and(|foam| foam.has_spray() == spray)
    {
        carried_foam
    } else {
        whitewater.map(|(settings, report)| {
            if flow.is_some() {
                bindings[1].resource = wgpu::BindingResource::TextureView(
                    ambient.as_ref().expect("flow bands").query_view(),
                );
            }
            let mut foam = Foam::new(
                device,
                settings,
                report,
                &entries,
                &bindings,
                interaction.is_some(),
                surf.as_ref(),
                map_gpu.as_ref(),
                flow,
                plunge_capacity,
                ambient.is_some(),
                spray,
                carried_foam.as_ref(),
            );
            if let Some(previous) = carried_foam.take() {
                foam.inherit_stocks(previous);
            }
            foam
        })
    };
    let shared_samplers = rain
        .as_ref()
        .map(|_| field_samplers(surface, f32::from(thrum_sea::rain::WIND_BASE_MIP), true));
    let samplers = shared_samplers.as_ref().or(wind_samplers.as_ref());
    if rain.is_some() || flow.is_some() {
        bindings[1].resource = wgpu::BindingResource::TextureView(
            &ambient.as_ref().expect("wave arrays").surface_views()[0],
        );
        bindings[3].resource =
            wgpu::BindingResource::Sampler(&samplers.expect("wave samplers").periodic);
    }
    let impact_spray = impact_wind
        .filter(|_| spray && foam.is_none())
        .map(|wind| foam::gpu::ImpactSpray::new(device, wind));
    if let Some(bursts) = &impact_spray {
        entries.push(foam::gpu::ImpactSpray::layout());
        bindings.push(bursts.entry());
    }
    let fallback = foam.as_ref().map(|_| fallback_pattern(device));
    if let (Some(foam), Some(fallback)) = (&foam, &fallback) {
        entries.extend(Foam::sample_layout().map(|mut entry| {
            if live_waves || static_crests || spray {
                entry.visibility |= wgpu::ShaderStages::VERTEX;
            }
            entry
        }));
        entries.push(binding::texture(
            12,
            wgpu::ShaderStages::FRAGMENT,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2,
        ));
        bindings.extend(foam.sample_entries());
        bindings.push(pattern_entry(fallback));
    }
    if let Some(cache) = &surf_cache {
        entries.push(cache.surface_binding());
        bindings.push(cache.surface_entry());
    }
    if gathers {
        entries.push(optics::uniform(wgpu::ShaderStages::FRAGMENT));
    }
    let separate_film = standing_film;
    if let Some(wet) = wet_ground.filter(|_| !separate_film) {
        entries.push(thrum_render::wetness::PreparedWetness::layout(
            WET_GROUND_BINDING,
        ));
        bindings.push(wet.entry(WET_GROUND_BINDING));
    }
    if let Some(rain) = &rain {
        entries.extend(Rain::bindings());
        bindings.extend(rain.entries());
    }
    let lens_buffers = geometry
        .rest_mesh
        .as_ref()
        .map(|rest| storage::Buffers::new(device, rest, mesh.size()))
        .transpose()?;
    if let Some(buffers) = &lens_buffers {
        entries.extend(storage::Buffers::render_bindings());
        bindings.extend(buffers.render_entries(&mesh));
    }
    let lens_history = lens_buffers
        .as_ref()
        .map(|cut| History::new(surface, lens_tap, cut));
    let glass = lens_history
        .as_ref()
        .filter(|_| profile.wet_lens)
        .map(|h| Glass::new(surface, h));
    if let Some(history) = &lens_history {
        entries.extend(History::layout());
        bindings.extend(history.entries());
    }
    let shaft_image = (profile.shafts
        && profile.caustics
        && profile.underwater
        && surface.sun_path.is_some()
        && gathers)
        .then(|| shafts::Image::new(device));
    if let Some(image) = &shaft_image {
        entries.push(shafts::Image::read_layout());
        bindings.push(image.read_entry());
    }
    if let Some(interaction) = &interaction {
        entries.extend(Interaction::history_layout());
        bindings.extend(interaction.history_entries());
    }
    let wave_history = ambient
        .as_ref()
        .map(|ambient| super::wave_history::WaveHistory::new(device, ambient, rain.is_some()));
    if let Some(history) = &wave_history {
        entries.extend(super::wave_history::WaveHistory::layout());
        bindings.extend(history.entries());
    }
    if profile.scene_mirror {
        entries.extend(Mirrors::layout());
    }
    // The surface reads the Ground band unless its own bindings with the band's exceed a
    // per-stage limit, as the mapped surface's do on WebGPU's portable limits.
    let environment = surface
        .environment_products_for_receiver(&[&[&declaration(gathers).input_entries(), &entries]])
        .ok_or("water needs the scene's physical environment")?;
    // A mapped river with local disturbances, caustics and both mirror planes can
    // use one more sampled texture than WebGPU provides. Store the same f32 depth
    // samples after the existing mirror records. The colour array gives the layer stride.
    let inputs = declaration(gathers).input_entries();
    let groups = [surface.view_entries, environment.layout_entries(), &inputs];
    let buffered = profile.scene_mirror
        && binding::StageBindings::count(
            groups.into_iter().chain([entries.as_slice()]),
            wgpu::ShaderStages::FRAGMENT,
        )
        .sampled_textures
            > surface.limits.max_sampled_textures_per_shader_stage;
    if buffered {
        Mirrors::pack_depth(&mut entries);
    }
    // Even when Low disables scene mirrors, a cloud-lit surface and shore
    // film can still exceed the fragment uniform budget.
    let can_repack = mapped || rain.is_some();
    let fallback_only = !lent_pattern && foam.is_some();
    let lens_entries = portable::fit_receiver(
        &mut entries,
        groups,
        &surface.limits,
        can_repack,
        fallback_only,
    )?;
    if lens_entries.is_some() && fallback_only {
        bindings.retain(|entry| entry.binding != 12);
    }
    let mirrors = profile
        .scene_mirror
        .then(|| Mirrors::new(surface, buffered))
        .transpose()?;
    if let Some(mirrors) = &mirrors {
        bindings.extend(mirrors.entries());
    }
    // A mandatory layout change can leave exactly a texture and
    // uniform free for Ground. Ask the same receiver policy about
    // the final layout before assembling the surface and lens code.
    let environment = if lens_entries.is_some() && environment.reads_ground_band() == Some(false) {
        surface
            .environment_products_for_receiver(&[&[
                &declaration(gathers).input_entries(),
                &entries,
            ]])
            .ok_or("water needs the scene's physical environment")?
    } else {
        environment
    };
    let query_markers = marker_capacity
        .map(|count| super::overlay::QueryMarkers::new(surface, &environment, count));
    let library = crate::records::receiver_environment(&environment);
    let gather = gathers.then(|| {
        Gather::new(
            surface,
            &environment,
            profile.optics.unwrap_or_default(),
            &library,
            profile.underwater,
            (profile.optics.is_some(), falls.is_some()),
            gather_tap,
        )
    });
    if let Some(gather) = &gather {
        bindings.push(optics::entry(&gather.buffer));
    }
    let sheet = falls
        .map(|config| {
            falls::sheet::Sheet::new(
                surface,
                &environment,
                &library,
                config,
                map_gpu.as_ref().map(MapGpu::wave_tracks),
                interaction.as_ref(),
                foam.as_ref(),
            )
        })
        .transpose()?;
    let river_work = measure_river_work
        .then(|| river_work::make(surface))
        .transpose()?;
    if let Some(buffer) = &river_work {
        entries.push(river_work::layout(buffer));
        bindings.push(river_work::entry(buffer));
        if !binding::StageBindings::fit_every_stage(
            &[
                surface.view_entries,
                environment.layout_entries(),
                &declaration(gathers).input_entries(),
                &entries,
            ],
            &surface.limits,
        ) {
            return Err("river work needs one spare fragment storage binding".into());
        }
    }
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("water field"),
        entries: &entries,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("water field"),
        layout: &layout,
        entries: &bindings,
    });
    // The standing film reads the shared rain slopes, its ground field and
    // reflection. Omitting surface-only textures keeps both draws portable.
    let film_resources = wet_ground
        .filter(|_| separate_film)
        .map(|wet| {
            let used = |binding| portable::film_uses(binding, foam.is_some());
            let mut layout_entries: Vec<_> = entries
                .iter()
                .filter(|entry| used(entry.binding))
                .copied()
                .collect();
            layout_entries.push(thrum_render::wetness::PreparedWetness::layout(
                WET_GROUND_BINDING,
            ));
            if !binding::StageBindings::fit_every_stage(
                &[
                    surface.view_entries,
                    environment.layout_entries(),
                    &film_declaration(true).input_entries(),
                    &layout_entries,
                ],
                &surface.limits,
            ) {
                return Err("standing film exceeds the device's binding budget".to_owned());
            }
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("standing film field"),
                entries: &layout_entries,
            });
            let mut bindings: Vec<_> = bindings
                .iter()
                .filter(|entry| used(entry.binding))
                .cloned()
                .collect();
            bindings.push(wet.entry(WET_GROUND_BINDING));
            Ok((layout.into_raw(), bindings))
        })
        .transpose()?;
    let film_group = film_resources.as_ref().map(|(layout, entries)| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("standing film field"),
            layout,
            entries,
        })
    });
    let rain_streaks_resources = rain
        .as_ref()
        .filter(|_| profile.rain_streaks)
        .map(|field| field.streak_resources(device));
    let pipelines = surface_pipelines(
        surface,
        (&layout, &entries, &bindings),
        &environment,
        &library,
        map_gpu.as_ref(),
        interaction.as_ref(),
        foam.as_ref(),
        gather.as_ref(),
        surf_cache.as_ref(),
        map.surf_profile().and_then(|s| s.section.breaker()),
        has_shore(map),
        (tidal_grid, river_helpers::has_river_receiver_join(map)),
        match (ambient.is_some(), rain.is_some()) {
            (_, true) => SurfaceWaves::RainAndWind,
            (true, false) => SurfaceWaves::Wind,
            (false, false) => SurfaceWaves::Still,
        },
        flow,
        falls,
        (
            wet_ground,
            standing_film,
            film_resources.as_ref().map(|(layout, _)| layout),
        ),
        profile.caustics,
        (
            profile.optics,
            shaft_image.is_some(),
            match caustic_projection {
                // In the fine interaction window the narrow radial focus of
                // an impact falls between raster samples. Conserve its flux
                // across adjacent cells, with the usual portable fallback.
                super::CausticProjection::Automatic if profile.ripple_focus.is_some() => {
                    super::CausticProjection::Cells
                }
                requested => requested,
            },
        ),
        (
            field_overlay.is_some(),
            overlay_inputs.as_ref().map(|(layout, _)| &**layout),
            overlay_surf.is_some(),
            overlay_depth.is_some(),
            impact_spray.is_some() || foam.as_ref().is_some_and(Foam::has_spray),
            rain_streaks_resources.as_ref().map(|(layout, _)| layout),
        ),
    )?;
    let lens_entries = lens_entries.as_deref().unwrap_or(&entries);
    let lens_cut = lens_buffers
        .as_ref()
        .zip(pipelines.lens_shader.as_ref())
        .zip(lens_history.as_ref())
        .map(|((buffers, shader), history)| {
            Cut::new(
                surface,
                shader,
                buffers.clone(),
                lens_entries,
                &bindings,
                history,
            )
        });
    let shafts = shaft_image
        .as_ref()
        .zip(pipelines.lens_shader.as_ref())
        .zip(surface.sun_path)
        .map(|((image, shader), field)| {
            shafts::Shafts::new(
                surface,
                shader,
                image,
                &environment,
                (lens_entries, &bindings),
                field,
            )
        })
        .transpose()?;
    let surface_bindings = (mirrors.is_some() || lens_history.is_some())
        .then(|| Bindings::new(device, &layout, &bindings));
    let film_mirror_bindings = film_resources
        .as_ref()
        .map(|(layout, entries)| Bindings::new(device, layout, entries));
    let film_layout = film_resources.map(|(layout, _)| layout);
    let pattern = foam
        .as_ref()
        .filter(|_| entries.iter().any(|e| e.binding == 12))
        .map(|_| Pattern {
            device: device.clone(),
            layout: layout.into_raw(),
            film_layout,
            samplers: samplers.expect("foam sampler").clone(),
            shaft_image,
            bound: None,
            submitted: None,
        });
    let surface_indices = [false, true].map(|reduced| {
        geometry
            .draws
            .iter()
            .map(|draw| draw.indices(reduced).len())
            .sum()
    });
    let mut prepared = WaterWorldState {
        view_epoch: std::sync::Arc::new(()),
        caustics: pipelines.caustics,
        shafts,
        ambient,
        roster: Roster::default(),
        wave_history,
        rain,
        query,
        plunges: (falls.is_some() && (foam.is_some() || interaction.is_some()))
            .then(Default::default),
        sheet,
        interaction,
        foam,
        impact_spray,
        environment,
        gather,
        mirror_visibility: mirrors
            .as_ref()
            .map(|_| optics::mirror::visibility::Visibility::new(surface)),
        mirrors,
        surface_bindings,
        #[cfg(not(target_arch = "wasm32"))]
        overlay_bindings,
        film_mirror_bindings,
        film_group,
        pipeline: pipelines.sheet,
        sea_depth: pipelines.sea_depth,
        river_pipeline: pipelines.river,
        film: pipelines.film,
        overlay: pipelines.overlay,
        overlay_inputs: overlay_inputs.map(|(_, group)| group),
        overlay_depth,
        query_markers,
        spray: pipelines.spray,
        rain_streaks: pipelines.rain_streaks,
        rain_streaks_group: rain_streaks_resources.map(|(_, group)| group),
        surface_sampled_textures: pipelines.sampled_textures,
        #[cfg(all(test, not(target_arch = "wasm32")))]
        river_operations: pipelines.river_operations,
        wet_ground: wet_ground.cloned(),
        standing_film,
        underwater: pipelines.underwater,
        parameters,
        group,
        pattern,
        mesh,
        vertices: count,
        rest_mesh: geometry.rest_mesh,
        lens_cut,
        lens_history,
        glass,
        queue: surface.queue.clone(),
        map: map_gpu,
        surf,
        surf_cache,
        bodies: geometry.bodies,
        draws: geometry.draws,
        surface_indices,
        river_work,
        recorded_indices: std::sync::atomic::AtomicUsize::new(0),
        hollow_tiles: hollow_tiles::HollowTiles::new(device, geometry.hollow_tiles)?,
        indices,
    };
    prepared.roster = prepared.declare();
    Ok(prepared)
}

fn has_shore(map: &thrum_water_model::Map) -> bool {
    map.body(1).is_some()
        || map.body(0).is_some_and(|body| {
            !matches!(body.kind, thrum_water_model::BodyKind::Sea)
                || map
                    .bed()
                    .heights()
                    .iter()
                    .any(|bed| *bed >= body.level + body.stage.min - map.profile().margin_height)
        })
}

#[derive(Clone)]
struct FieldSamplers {
    periodic: wgpu::Sampler,
    bounded: Option<wgpu::Sampler>,
}

fn field_samplers(surface: &SceneSurface<'_>, wind_min_mip: f32, waves: bool) -> FieldSamplers {
    let device = surface.device;
    let sampler = |mode, lod_min_clamp| {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water anisotropic field"),
            address_mode_u: mode,
            address_mode_v: mode,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            lod_min_clamp,
            anisotropy_clamp: if surface
                .downlevel
                .is_some_and(|flags| flags.contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING))
            {
                16
            } else {
                1
            },
            ..Default::default()
        })
    };
    FieldSamplers {
        periodic: sampler(wgpu::AddressMode::Repeat, wind_min_mip),
        bounded: waves.then(|| sampler(wgpu::AddressMode::ClampToEdge, 0.0)),
    }
}

fn field_entries<'a>(
    parameters: &'a wgpu::Buffer,
    views: Option<&'a [wgpu::TextureView; 2]>,
    samplers: Option<&'a FieldSamplers>,
    map: Option<(&'a MapGpu, &'a wgpu::TextureView)>,
    interaction: Option<&'a Interaction>,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    use wgpu::BindingResource::{Sampler, TextureView};
    let mut bindings = vec![wgpu::BindGroupEntry {
        binding: 0,
        resource: parameters.as_entire_binding(),
    }];
    if let Some(views) = views {
        bindings.extend(
            (1..=2)
                .zip(views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: TextureView(view),
                }),
        );
    }
    if let Some(samplers) = samplers {
        bindings.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: Sampler(&samplers.periodic),
        });
        if let Some(bounded) = &samplers.bounded {
            bindings.push(wgpu::BindGroupEntry {
                binding: 4,
                resource: Sampler(bounded),
            });
        }
    }
    if let Some((map, view)) = map {
        bindings.extend(map.entries(view));
        bindings.extend(map.hollows_entry());
    }
    if let Some(interaction) = interaction {
        bindings.extend(interaction.sample_entries(7));
    }
    bindings
}

fn fallback_pattern(device: &PipelineDevice) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("absent foam pattern"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn pattern_entry(view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: 12,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

// The sampled river grid moves at most this many cells towards the lens.
// Keep the boundary, span support and rest-cell admission conservative.
#[expect(
    clippy::too_many_lines,
    reason = "draw variants share shader assembly and layout"
)]
fn surface_pipelines(
    surface: &SceneSurface<'_>,
    (layout, entries, bindings): (
        &wgpu::BindGroupLayout,
        &[wgpu::BindGroupLayoutEntry],
        &[wgpu::BindGroupEntry<'_>],
    ),
    environment: &EnvironmentProducts,
    library: &str,
    map: Option<&MapGpu>,
    interaction: Option<&Interaction>,
    foam: Option<&Foam>,
    gather: Option<&Gather>,
    cache: Option<&Cache>,
    breaker: Option<&thrum_water_model::BreakerRun>,
    shore: bool,
    (tidal_grid, river_receiver_join): (bool, bool),
    waves: SurfaceWaves,
    flow: Option<(thrum_water_model::FlowBandsProfile, u32)>,
    falls: Option<&falls::Falls>,
    (wet_ground, standing_film, film_layout): (
        Option<&thrum_render::wetness::PreparedWetness>,
        bool,
        Option<&wgpu::BindGroupLayout>,
    ),
    has_caustics: bool,
    (caustic_optics, shafts, projection): (Option<optics::Optics>, bool, super::CausticProjection),
    (field_overlay, overlay_inputs, overlay_shore, overlay_depth, spray, rain_streaks_layout): (
        bool,
        Option<&wgpu::BindGroupLayout>,
        bool,
        bool,
        bool,
        Option<&wgpu::BindGroupLayout>,
    ),
) -> Result<SurfacePipelines, String> {
    use std::fmt::Write;

    let under = gather.is_some_and(|gather| gather.underwater);
    let plunging = breaker.is_some();
    let runup = breaker.is_some_and(|r| r.runup().is_some());
    let surface_gather = gather.filter(|gather| gather.surface);
    let mirror = entries
        .iter()
        .any(|entry| entry.binding == optics::mirror::FIRST_BINDING);
    let pattern = entries.iter().any(|e| e.binding == 12);
    // The depth replay also pays for its second geometry draw with
    // stored targets on integrated Metal. The measured range starts
    // at 960 x 540. Decide once at preparation, never on a scale change.
    let large_metal = surface.adapter.backend == wgpu::Backend::Metal
        && surface.adapter.device_type == wgpu::DeviceType::IntegratedGpu
        && surface
            .render_capacity
            .is_some_and(|[w, h]| w.saturating_mul(h) >= 960 * 540);
    let depth_first = (surface.recipe == thrum_render::capabilities::Recipe::AppleTile
        || large_metal)
        && map.is_some_and(|m| m.sea_only() && !m.has_rivers())
        && cache.is_some()
        && surface_gather.is_some()
        && falls.is_none()
        && plunging
        && !tidal_grid
        && !matches!(waves, SurfaceWaves::Still);
    let bed_caustics = has_caustics && surface.sun_path.is_some();
    let assemble = |optics, track_history| {
        let mut source = format!(
            "const PLUNGING_SURF: bool = {plunging};\nconst RUNUP_SURF: bool = {runup};\nconst HOLLOW_MIRROR_ENABLED: bool = {mirror};\nconst BED_CAUSTICS: bool = {bed_caustics};\n"
        );
        source.push_str(&shader_source(
            surface,
            library,
            map,
            interaction.is_some(),
            foam,
            optics,
            (
                waves,
                track_history,
                depth_first,
                surface::Sheet {
                    pattern,
                    plunging,
                    cached: cache.is_some(),
                },
            ),
            flow.is_some(),
            falls,
        ));
        if mirror {
            Mirrors::shader(source, Mirrors::buffered(entries))
        } else {
            source
                + "\nfn mirror_slot(_level: f32, _hollows: bool) -> i32 { return -1; }\n\
                fn mirror_band_weight(_slot: i32, _level: f32) -> f32 { return 0.0; }\n\
                fn mirror_surface_weight(_slot: i32, _level: f32, _hollows: bool, _range:f32) -> f32 { return 0.0; }\n\
                fn mirror_reactivity(_slot: i32, _pixel: vec2<f32>, _height: f32, _slope: f32, _foam: f32, fallback: f32) -> f32 { return fallback; }\n\
                fn mirror_light(_slot: i32, _world: vec3<f32>, _n: vec3<f32>, _covariance: vec3<f32>, _depth: f32, _minimum_band_lod: f32) -> vec4<f32> { return vec4(0.0); }\n"
        }
    };
    let mut suffix = Cache::source(cache, tidal_grid);
    suffix.push_str(
        &surface_gather
            .map_or(optics::OpticsPaths::default(), Gather::paths)
            .shader(),
    );
    suffix.push_str(&waves.shader_settings(flow.is_some()));
    let rain = matches!(waves, SurfaceWaves::RainAndWind);
    let has_rivers = map.is_some_and(MapGpu::has_rivers);
    if has_rivers {
        let sea_receives_river = map.is_some_and(MapGpu::sea_receives_river);
        writeln!(
            &mut suffix,
            "\nconst SEA_RECEIVES_RIVER: bool = {sea_receives_river};\nconst RIVER_LENS_CELLS = {RIVER_LENS_CELLS}.0;\nconst RIVER_LENS_CORE = 3.0;"
        )
        .expect("write shader source");
        suffix.push_str(include_str!("map_gpu/river_carriage.wgsl"));
        suffix.push_str(if map.is_some_and(MapGpu::unjoined_river) {
            include_str!("map_gpu/isolated_waves.wgsl")
        } else {
            include_str!("map_gpu/river_surface_waves.wgsl")
        });
        suffix.push_str(include_str!("map_gpu/river_surface_depth.wgsl"));
        suffix.push_str(if matches!(waves, SurfaceWaves::Still) {
            "fn river_swell(_point: vec2<f32>, _spacing: f32, _row: SurfaceRow) -> f32 { return 0.0; }\n"
        } else {
            include_str!("map_gpu/river_swell.wgsl")
        });
        suffix.push_str(if flow.is_some() {
            include_str!("flow/river_column.wgsl")
        } else {
            include_str!("map_gpu/river_column.wgsl")
        });
        river_work::source(
            &mut suffix,
            flow.is_some(),
            falls.is_some() && surface_gather.is_some(),
            entries
                .iter()
                .any(|entry| entry.binding == river_work::BINDING),
        );
        suffix.push_str(if rain {
            "\nfn river_rain_height(point: vec2<f32>, spacing: f32, row: SurfaceRow, motion: CascadeMotion) -> f32 {
                return rain_geometry(point, spacing, row, motion).x;
            }"
        } else {
            "\nfn river_rain_height(_point: vec2<f32>, _spacing: f32, _row: SurfaceRow, _motion: CascadeMotion) -> f32 {
                return 0.0;
            }"
        });
    }
    if let Some((profile, first)) = flow {
        suffix.push_str(&crate::flow::constants(profile, first));
        suffix.push_str(include_str!("flow/surface.wgsl"));
    }
    let optics = if surface_gather.is_some() {
        ShaderOptics::Surface
    } else {
        ShaderOptics::Disabled
    };
    // A folded wind sheet on Metal can get a different neighbour's fragment
    // values in its derivative quad. A plunging sheet supplies its own
    // oriented material tangents. Use those on both backends so adjacent
    // triangles do not give foam and capillary waves different footprints.
    let projected_footprint = plunging
        || (surface.device.adapter_info().backend == wgpu::Backend::Metal
            && !matches!(waves, SurfaceWaves::Still)
            && cache.is_none());
    writeln!(
        &mut suffix,
        "\nconst PROJECTED_WATER_FOOTPRINT: bool = {projected_footprint};"
    )
    .expect("write footprint variant");
    suffix.push_str(river_helpers::river_bed_helpers(
        has_rivers,
        river_receiver_join,
    ));
    suffix.push_str(if mirror && map.is_some_and(MapGpu::has_sea_mouth) {
        include_str!("optics/mouth.wgsl")
    } else {
        "\nfn mouth_reflection_weight(_slot: u32, _point: vec2<f32>) -> f32 { return 0.0; }"
    });
    let source = portable::draw_shader(assemble(optics, true) + &suffix, entries);
    let module = |source: String| {
        surface
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(SURFACE_PASS),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
    };
    let sheet = SurfaceDraw::Sheet {
        mapped: map.is_some(),
        gather: surface_gather.is_some(),
    };
    let river = SurfaceDraw::River {
        gather: surface_gather.is_some(),
    };
    let mut ordinary_source = source.clone() + UNUSED_UNDERSIDE;
    if foam.is_some() && shore && wet_ground.is_none() {
        ordinary_source.push_str(BEACH_FILM);
        ordinary_source.push_str(include_str!("foam/dry_shore.wgsl"));
    }
    if depth_first {
        ordinary_source.push_str(include_str!("surface/sea_depth.wgsl"));
    }
    let caustics = has_caustics
        .then(|| {
            Caustics::new(
                surface,
                &ordinary_source,
                (layout, entries, bindings),
                map.and_then(MapGpu::isolated_flow).is_some(),
                if interaction.is_some() {
                    SurfaceWake::Present
                } else {
                    SurfaceWake::Absent
                },
                (caustic_optics, projection),
            )
        })
        .transpose()?;
    #[cfg(not(target_arch = "wasm32"))]
    let sampled_textures = rain.then(|| sampled_textures(&ordinary_source, "water_fragment"));
    #[cfg(target_arch = "wasm32")]
    let sampled_textures = None;
    let ordinary = module(ordinary_source);
    let pipeline = create_pipeline(surface, layout, environment, &ordinary, sheet);
    let sea_depth = depth_first.then(|| {
        create_pipeline(
            surface,
            layout,
            environment,
            &ordinary,
            SurfaceDraw::SeaDepth,
        )
    });
    let river_pipeline =
        has_rivers.then(|| create_pipeline(surface, layout, environment, &ordinary, river));
    let diagnostic = |suffix: &str, draw| {
        let shader = module(source.clone() + UNUSED_UNDERSIDE + suffix);
        create_pipeline(surface, layout, environment, &shader, draw)
    };
    let overlay = field_overlay.then(|| {
        let visibility = if overlay_depth {
            include_str!("overlay/visibility.wgsl")
        } else {
            "fn overlay_visibility(_world: vec3<f32>) -> f32 { return 1.0; }"
        };
        diagnostic(
            &overlay_source(waves, foam.is_some(), has_rivers, overlay_shore, visibility),
            SurfaceDraw::Overlay {
                inputs: overlay_inputs,
            },
        )
    });
    let spray =
        spray.then(|| diagnostic(&spray::source(under, foam.is_some()), SurfaceDraw::Spray));
    let rain_streaks = rain_streaks_layout.map(|streak_layout| {
        let shader = module(source.clone() + UNUSED_UNDERSIDE + include_str!("rain_streaks.wgsl"));
        create_pipeline(
            surface,
            streak_layout,
            environment,
            &shader,
            SurfaceDraw::RainStreaks,
        )
    });
    let film = if let Some(wet) = wet_ground.filter(|_| standing_film || foam.is_some() && shore) {
        let shader = if standing_film {
            let film_source = if surface_gather.is_some() {
                source.clone()
            } else {
                portable::draw_shader(assemble(ShaderOptics::Film, false) + &suffix, entries)
            };
            compose_rain_film(film_source, wet, foam.is_some(), rain)
        } else {
            compose_shore_support(&source, wet)
        };
        let shader = module(shader + UNUSED_UNDERSIDE);
        Some(create_pipeline(
            surface,
            film_layout.unwrap_or(layout),
            environment,
            &shader,
            SurfaceDraw::Film {
                standing_water: standing_film,
            },
        ))
    } else {
        (foam.is_some() && shore).then(|| {
            create_pipeline(
                surface,
                layout,
                environment,
                &ordinary,
                SurfaceDraw::Film {
                    standing_water: false,
                },
            )
        })
    };
    let lens_source = || {
        let sheet = if has_rivers {
            include_str!("underwater/river_sheet.wgsl")
        } else {
            include_str!("underwater/rest_sheet.wgsl")
        };
        let lens = if shafts {
            shafts::shader()
        } else {
            include_str!("caustics/no_shafts.wgsl")
        };
        // The cut checks both displaced vertices and the analytic river column.
        let ceiling = format!(
            "const RIVER_LENS = {has_rivers};\nconst LENS_PLUNGING = {plunging};\n\
             const USE_LENS_CEILING: bool = true;\nconst FACE_LIMIT: u32 = {}u;\n\
             const LENS_GROUP = {}u;\nconst BED_COLUMNS = {}u;\n",
            storage::FACES,
            storage::COVER,
            storage::BED_COLUMNS,
        );
        let plume = if plunging && foam.is_some() {
            include_str!("underwater/aeration.wgsl")
        } else {
            "fn entrained_path(clear:vec3<f32>, _i:vec3<f32>, _ray:vec3<f32>, _d:f32, _eye:LensPoint, _b:f32)->vec3<f32>{return clear;}\n"
        };
        ceiling
            + plume
            + include_str!("underwater/cut_gpu.wgsl")
            + include_str!("underwater/bed.wgsl")
            + sheet
            + include_str!("underwater.wgsl")
            + if interaction.is_some() {
                include_str!("underwater/impact.wgsl")
            } else {
                ""
            }
            + include_str!("underwater/lens_input.wgsl")
            + include_str!("underwater/history.wgsl")
            + lens
    };
    let lens_source = under.then(lens_source);
    let lens_shader = lens_source
        .as_ref()
        .map(|lens| module(assemble(optics, false) + &suffix + lens));
    let lens_surface = lens_source.map(|lens| source + &lens);
    #[cfg(all(test, not(target_arch = "wasm32")))]
    let river_operations = lens_surface
        .as_deref()
        .filter(|_| has_rivers)
        .map(|text| thrum_shader_check::weight::weigh(text)["river_fragment"].total);
    let shader = lens_surface.map(module);
    let underwater = shader.as_ref().map(|shader| UnderwaterPipelines {
        surface: create_pipeline(surface, layout, environment, shader, sheet),
        river: has_rivers.then(|| create_pipeline(surface, layout, environment, shader, river)),
        through_lens: create_pipeline(surface, layout, environment, shader, SurfaceDraw::Lens),
        plumes: interaction
            .is_some()
            .then(|| create_pipeline(surface, layout, environment, shader, SurfaceDraw::Entrained)),
        lens_medium: create_pipeline(
            surface,
            layout,
            environment,
            shader,
            SurfaceDraw::LensMedium,
        ),
    });
    Ok(SurfacePipelines {
        sampled_textures,
        #[cfg(all(test, not(target_arch = "wasm32")))]
        river_operations,
        sheet: pipeline,
        sea_depth,
        river: river_pipeline,
        film,
        overlay,
        spray,
        rain_streaks,
        underwater,
        lens_shader,
        caustics,
    })
}
