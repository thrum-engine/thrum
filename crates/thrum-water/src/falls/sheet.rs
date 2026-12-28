use super::{Falls, Segment, active};
use crate::{foam::Foam, interaction::Interaction};
use crate::{map_gpu::WaveTracks, optics::BodyBounds};
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3, Vec3, Vec4};
use std::sync::Arc;
use thrum_render::{
    atmosphere::EnvironmentProducts,
    binding,
    contribution::{
        AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, ContributionFrame, EffectCadence,
        SceneSurface,
    },
};
use thrum_water_model::{Map, PathPoint};

mod contact;
mod film;
mod front;
mod pool;
mod transit;
pub(super) use contact::{Bends, route};

pub(in crate::falls) const ROWS: usize = 32;
pub(crate) const PASS: &str = "waterfall sheet";
const TRANSLUCENCY: &str = "waterfall translucency";
const COLUMNS: usize = 12;
const SPLASHES_PER_COLUMN: usize = 8;
const SPLASHES_PER_SEGMENT: usize = COLUMNS * SPLASHES_PER_COLUMN;
const SPLASHES_PER_HIT: u32 = 40;
const PARCELS: u32 = 256;
const FAN_ROWS: u32 = 16;
const FLIGHTS_PER_SEGMENT: usize = COLUMNS * super::runoff::FLIGHTS;
const VERTICES_PER_SEGMENT: usize = 12 * COLUMNS * (ROWS + 3);
const SHEET_WGSL: &str = concat!(
    include_str!("../fresnel.wgsl"),
    include_str!("../underwater/bubbles.wgsl"),
    include_str!("../carriage/points.wgsl"),
    include_str!("../foam/river_appearance.wgsl"),
    include_str!("../foam/reflectance.wgsl"),
    include_str!("../surface/glitter.wgsl"),
    include_str!("pattern.wgsl"),
    "\n",
    include_str!("sheet.wgsl"),
    "\n",
    include_str!("spray.wgsl"),
    "\n",
    include_str!("film.wgsl"),
    "\n",
    include_str!("fan.wgsl"),
    "\n",
    include_str!("flight.wgsl")
);
const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    world_time: [f32; 4],
    velocity_along: [f32; 4],
    discharge: [f32; 4],
    across_fraction: [f32; 4],
    edge_receiver: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Clock {
    phase: [f32; 4],
    carriage: [f32; 4],
    wind: [f32; 4],
    bands: [super::plunge::Band; 2],
}

pub(crate) struct Sheet {
    tracks: Option<Arc<WaveTracks>>,
    mesh: wgpu::Buffer,
    clock: wgpu::Buffer,
    group: wgpu::BindGroup,
    pipelines: [thrum_render::runtime::RenderPipeline; 3],
    hops: u32,
    transit: transit::Transit,
    strikes: u32,
    stone: u32,
    key: Option<([u64; 2], u32)>,
    levels: Vec<u64>,
    next_levels: Vec<u64>,
}

pub(crate) fn declaration(translucent: bool) -> AfterOpaquePass {
    AfterOpaquePass {
        name: if translucent { TRANSLUCENCY } else { PASS }.into(),
        kind: AfterOpaqueKind::Render,
        cadence: EffectCadence::EveryFrame,
        accesses: Vec::new(),
        depth: translucent,
        write_depth: !translucent,
        refraction: false,
        images: AfterOpaqueImages::None,
    }
}

fn mesh_bytes(falls: &Falls, limit: u64) -> Result<u64, String> {
    let capacity = falls
        .records
        .iter()
        .map(|(_, record)| record.segment_capacity())
        .sum::<usize>();
    // Each column may also break up in free flight before its
    // first contact. One instance covers that entire path.
    let per_segment = COLUMNS
        + SPLASHES_PER_SEGMENT
        + if falls.rocks.is_some() {
            VERTICES_PER_SEGMENT + FLIGHTS_PER_SEGMENT + COLUMNS * super::runoff::STEPS
        } else {
            6 * COLUMNS * (ROWS + 3)
        };
    let count = (capacity as u64).saturating_mul(per_segment as u64);
    let size = count.saturating_mul(size_of::<Vertex>() as u64);
    if count > u64::from(u32::MAX) || size > limit {
        return Err("fall paths exceed the device's prepared sheet capacity".into());
    }
    Ok(size)
}

impl Sheet {
    pub(crate) fn new(
        surface: &SceneSurface<'_>,
        environment: &EnvironmentProducts,
        library: &str,
        falls: &Falls,
        tracks: Option<Arc<WaveTracks>>,
        interaction: Option<&Interaction>,
        foam: Option<&Foam>,
    ) -> Result<Self, String> {
        let device = surface.device;
        let size = mesh_bytes(falls, surface.limits.max_buffer_size)?;
        let mesh = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(PASS),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let clock = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("waterfall sheet clock"),
            size: size_of::<Clock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let drawing = declaration(false).input_layout(device);
        let mut layout_entries = vec![binding::uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT, 0)];
        let mut group_entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: clock.as_entire_binding(),
        }];
        if let Some(waves) = interaction {
            layout_entries.extend(Interaction::sample_layout(1, wgpu::ShaderStages::VERTEX));
            group_entries.extend(waves.sample_entries(1));
        }
        if let Some(stocks) = foam {
            layout_entries.extend(Foam::sample_layout().map(|mut entry| {
                entry.visibility = wgpu::ShaderStages::VERTEX;
                entry
            }));
            group_entries.extend(stocks.sample_entries());
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(PASS),
            entries: &layout_entries,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(PASS),
            layout: &layout,
            entries: &group_entries,
        });
        let make_layout = |drawing: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(PASS),
                bind_group_layouts: &[
                    Some(surface.view_layout),
                    Some(drawing),
                    Some(&environment.layout),
                    Some(&layout),
                ],
                immediate_size: 0,
            })
        };
        let pipeline_layout = make_layout(&drawing);
        let visibility = surface.point_sun_visibility_shader(true);
        let cloud = if surface.sun_optical_depth {
            "cloud_factor(point)"
        } else {
            "1.0"
        };
        let stocks = foam.map_or_else(
            || "fn fall_foam(_point: vec2<f32>) -> vec2<f32> { return vec2(0.0); }".into(),
            |foam| foam.stock_source()
                + "fn fall_foam(point: vec2<f32>) -> vec2<f32> { return foam_at(point, vec2(0.0)).xy; }",
        );
        let source = format!(
            "{library}\n{}\nconst FALL_LOOP: f32 = {:?};\nconst FALL_CONTACT_DROPS: f32 = {}.0;\nconst FALL_TEAR: f32 = {:?};\nconst FALL_BLEND: f32 = {:?};\nconst PARCELS: u32 = {}u;\nconst FAN_ROWS: u32 = {}u;\nconst FALL_CAPILLARY: f32 = {:?};\n{visibility}\nfn fall_beam(point: vec3<f32>) -> vec3f {{ return sun_irradiance(point) * ({cloud} * point_sun_visibility(point)); }}\n{}\n{stocks}\n{}\n{}",
            crate::VIEW_RECORDS,
            thrum_sea_model::LOOP_SECONDS,
            COLUMNS,
            falls.profile.sheet.tear,
            transit::BLEND,
            PARCELS,
            FAN_ROWS,
            thrum_water_model::CAPILLARY_COEFFICIENT,
            Interaction::sample_source(3, 1, 2, interaction.is_some()),
            include_str!("../foam/noise.wgsl"),
            SHEET_WGSL
        );
        let make_shader = |source: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(PASS),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let shader = make_shader(source.clone() + include_str!("unclipped.wgsl"));
        let translucent_drawing = declaration(true).input_layout(device);
        let translucent_layout = make_layout(&translucent_drawing);
        let translucent_shader = make_shader(source + include_str!("receiving_depth.wgsl"));
        let targets = surface.color_formats.map(|format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        });
        let pipelines = [
            ("sheet_solid", true, false),
            ("sheet_thin", false, false),
            ("sheet_thin", false, true),
        ]
        .map(|(entry, depth, spray)| {
            let (pipeline_layout, shader) = if depth {
                (&pipeline_layout, &shader)
            } else {
                (&translucent_layout, &translucent_shader)
            };
            let mut targets = targets.clone();
            // One colour composite for the whole sheet, including its
            // depth-writing core. The gather reads alpha as source confidence.
            if depth {
                for target in targets.iter_mut().flatten() {
                    target.write_mask = wgpu::ColorWrites::empty();
                }
                // Only a core with its own depth is a distinct reflection
                // source. The thin film still changes the gathered land RGB.
                targets[0].as_mut().expect("colour").write_mask = wgpu::ColorWrites::ALPHA;
            }
            targets[0].as_mut().expect("colour").blend = Some(wgpu::BlendState {
                color: wgpu::BlendState::ALPHA_BLENDING.color,
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: if depth {
                        wgpu::BlendFactor::OneMinusSrcAlpha
                    } else {
                        wgpu::BlendFactor::One
                    },
                    operation: wgpu::BlendOperation::Add,
                },
            });
            let maximum = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            };
            targets[2].as_mut().expect("reactive").blend = Some(wgpu::BlendState {
                color: maximum,
                alpha: maximum,
            });
            device.render(&wgpu::RenderPipelineDescriptor {
                label: Some(PASS),
                layout: Some(pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(if spray {
                        "flight_vertex"
                    } else {
                        "sheet_vertex"
                    }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as u64,
                        step_mode: if spray {
                            wgpu::VertexStepMode::Instance
                        } else {
                            wgpu::VertexStepMode::Vertex
                        },
                        attributes: &ATTRIBUTES,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth.then_some(wgpu::DepthStencilState {
                    format: surface.depth_format,
                    depth_write_enabled: Some(depth),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        Ok(Self {
            mesh,
            clock,
            group,
            pipelines,
            hops: 0,
            tracks,
            transit: transit::Transit::default(),
            strikes: 0,
            stone: 0,
            key: None,
            levels: Vec::new(),
            next_levels: Vec::new(),
        })
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "wrapped seconds and frame delta fit shader floats"
    )]
    pub(crate) fn record(
        &mut self,
        queue: &wgpu::Queue,
        falls: &Falls,
        map: &Map,
        (now, previous, carriage): (f64, f64, [f32; 4]),
        (wind, solar_radius): ([f32; 2], f32),
        (restart, reset): (bool, bool),
    ) -> Option<Vec<Vec<Segment>>> {
        let mut rebuilt = None;
        let mut survey = None;
        let spacing = falls.quality.knobs()[0].value;
        let key = (map.query_revision(), spacing);
        self.next_levels.clear();
        self.next_levels.extend(falls.levels(map));
        let changed = self.key != Some(key) || self.levels != self.next_levels;
        if self.key.is_none()
            || self.transit.unsubmitted()
            || (restart && self.transit.moving())
            || (changed && (restart || self.transit.due(now)))
        {
            self.key = Some(key);
            std::mem::swap(&mut self.levels, &mut self.next_levels);
            let paths = rebuilt.insert(Vec::new());
            let survey = survey.insert(transit::Survey::default());
            for segments in active(falls, map) {
                let period = segments
                    .iter()
                    .find_map(|s| s.tongue)
                    .and_then(|p| map.sample(p.place))
                    .and_then(|water| self.tracks.as_ref().map(|t| t.period_limit(water.body)))
                    .unwrap_or_default()
                    .min(carriage[1]);
                mesh(
                    survey,
                    paths.len(),
                    &segments,
                    f64::from(spacing) * 0.001,
                    falls.profile.sheet,
                    falls.rocks.as_deref(),
                    period,
                );
                paths.push(segments);
            }
        }
        if rebuilt.is_some() || self.transit.moving() {
            let capacity = usize::try_from(self.mesh.size() / size_of::<Vertex>() as u64)
                .expect("bounded fall buffer");
            self.transit.record(now, restart, survey, capacity);
            (self.strikes, self.stone) = film::partition(&mut self.transit.film);
            self.transit.flights.sort_by_key(|v| !transit::short(v));
            self.hops = u32::try_from(self.transit.flights.partition_point(transit::short))
                .expect("bounded flights");
            if !self.transit.vertices.is_empty()
                || !self.transit.flights.is_empty()
                || !self.transit.film.is_empty()
            {
                let mesh = bytemuck::cast_slice(&self.transit.vertices);
                if !mesh.is_empty() {
                    queue.write_buffer(&self.mesh, 0, mesh);
                }
                if !self.transit.flights.is_empty() {
                    queue.write_buffer(
                        &self.mesh,
                        mesh.len() as u64,
                        bytemuck::cast_slice(&self.transit.flights),
                    );
                }
                if !self.transit.film.is_empty() {
                    let offset = mesh.len() + self.transit.flights.len() * size_of::<Vertex>();
                    queue.write_buffer(
                        &self.mesh,
                        offset as u64,
                        bytemuck::cast_slice(&self.transit.film),
                    );
                }
            }
        }
        queue.write_buffer(
            &self.clock,
            0,
            bytemuck::bytes_of(&Clock {
                carriage,
                phase: [
                    now.rem_euclid(thrum_sea_model::LOOP_SECONDS) as f32,
                    if reset {
                        0.0
                    } else {
                        (now - previous).max(0.0) as f32
                    },
                    f32::from(reset),
                    solar_radius,
                ],
                wind: [wind[0], 0.0, wind[1], 0.0],
                bands: super::plunge::BANDS,
            }),
        );
        rebuilt
    }

    pub(crate) fn submitted(&mut self, advance: bool) {
        if !advance && self.transit.unsubmitted() {
            self.key = None;
        }
        self.transit.submitted(advance);
    }

    pub(crate) fn reflectors(&self) -> &[BodyBounds] {
        &self.transit.reflectors
    }

    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
        environment: &EnvironmentProducts,
        translucent: bool,
    ) {
        if self.transit.vertices.is_empty()
            && (!translucent || (self.transit.flights.is_empty() && self.stone == 0))
        {
            return;
        }
        let count =
            u32::try_from(self.transit.vertices.len()).expect("prepared waterfall vertex count");
        pass.set_bind_group(
            2,
            environment
                .group(frame.exposure_side)
                .expect("exposure side"),
            &[],
        );
        pass.set_bind_group(3, &self.group, &[]);
        pass.set_vertex_buffer(0, self.mesh.slice(..));
        pass.set_pipeline(&self.pipelines[usize::from(translucent)]);
        pass.draw(0..count, 0..1);
        if translucent && self.stone > 0 {
            let first =
                (u64::from(count) + self.transit.flights.len() as u64) * size_of::<Vertex>() as u64;
            pass.set_vertex_buffer(0, self.mesh.slice(first..));
            pass.set_pipeline(&self.pipelines[2]);
            if self.strikes > 0 {
                pass.draw(0..6 * (1 + SPLASHES_PER_HIT), 0..self.strikes);
            }
            if self.strikes < self.stone {
                pass.draw(0..6, self.strikes..self.stone);
            }
        }
        if translucent && !self.transit.flights.is_empty() {
            let first = u64::from(count) * size_of::<Vertex>() as u64;
            pass.set_vertex_buffer(0, self.mesh.slice(first..));
            pass.set_pipeline(&self.pipelines[2]);
            let legs = u32::try_from(self.transit.flights.len()).expect("bounded detached flow");
            let first = 6 * PARCELS;
            pass.draw(first..first + 6 * 4 * FAN_ROWS, 0..legs);
            if self.hops > 0 {
                pass.draw(0..first / 4, 0..self.hops);
            }
            if self.hops < legs {
                pass.draw(0..6 * PARCELS, self.hops..legs);
            }
        }
    }

    // The pool can occlude the splash or lie behind it. Resolve it
    // against the final surface depth with the other airborne water.
    pub(crate) fn draw_pool(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
        environment: &EnvironmentProducts,
    ) {
        let contacts = u32::try_from(self.transit.film.len()).expect("bounded film contacts");
        if self.stone == contacts {
            return;
        }
        let first =
            (self.transit.vertices.len() + self.transit.flights.len()) * size_of::<Vertex>();
        pass.set_pipeline(&self.pipelines[2]);
        pass.set_bind_group(
            2,
            environment
                .group(frame.exposure_side)
                .expect("exposure side"),
            &[],
        );
        pass.set_bind_group(3, &self.group, &[]);
        pass.set_vertex_buffer(0, self.mesh.slice(first as u64..));
        pass.draw(0..6 * 4, self.stone..contacts);
    }

    pub(crate) fn resource_bytes(&self) -> [(String, u64); 2] {
        [
            (PASS.into(), self.mesh.size()),
            ("waterfall sheet clock".into(), self.clock.size()),
        ]
    }
}

fn point_at(segment: &Segment, fraction: f64) -> (DVec3, DVec3, f64, f64) {
    let distance = fraction * segment.bottom.distance;
    let path = &segment.data.path;
    let index = path
        .partition_point(|point| point.distance <= distance)
        .clamp(1, path.len() - 1);
    let a = path[index - 1];
    let stored = path[index];
    let b = if stored.distance > segment.bottom.distance && a.distance < segment.bottom.distance {
        segment.bottom
    } else {
        stored
    };
    let world = |p: PathPoint| DVec3::new(p.place[0], p.height, p.place[1]);
    let alpha = (distance - a.distance) / (b.distance - a.distance).max(1e-9);
    let position = world(a).lerp(world(b), alpha);
    let velocity = (world(b) - world(a)) / (b.time - a.time).max(1e-9);
    (
        position,
        velocity,
        (b.time - a.time).mul_add(alpha, a.time),
        distance,
    )
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "world metres become shader floats"
)]
fn strip(
    segments: &[Segment],
    index: usize,
    sheet: thrum_water_model::SheetProfile,
    fraction: f64,
) -> [Vertex; 3] {
    let segment = &segments[index];
    let lip = segment.data.lip.map(DVec2::from_array);
    let centre = (lip[0] + lip[1]) * 0.5;
    let across = (lip[1] - lip[0]).normalize_or_zero();
    let level = segment
        .plunge
        .map_or(segment.bottom.height, |hit| hit.level);
    // A path entering at the bank is already below the pool's level,
    // so its foot stays on the rock as the surface moves.
    let contact = match segment.plunge {
        None => 0.0,
        Some(hit) if segment.bottom.height < hit.level - 0.01 => 1.0,
        Some(_) => 2.0,
    };
    let at = |side: usize| {
        let sample = |segment: &Segment| {
            if fraction >= 0.0 {
                return point_at(segment, fraction);
            }
            let lip = segment.data.path[0];
            let Some(tongue) = segment.tongue else {
                let (point, velocity, time, distance) = point_at(segment, 0.0);
                return (
                    point + DVec3::Y * segment.data.launch_depth,
                    velocity,
                    time,
                    distance,
                );
            };
            let world = |point: PathPoint| DVec3::new(point.place[0], point.height, point.place[1]);
            let z = world(lip) + DVec3::Y * segment.data.launch_depth;
            let a = world(tongue);
            (
                z.lerp(a, -fraction),
                (z - a) / -tongue.time,
                -fraction * tongue.time,
                -fraction * tongue.distance,
            )
        };
        let (mut world, mut velocity, mut time, mut distance) = sample(segment);
        let edge = side != 1;
        let outer = side / 2;
        let neighbour = if outer == 0 {
            index.checked_sub(1)
        } else {
            index.checked_add(1)
        };
        let joined = neighbour.and_then(|i| segments.get(i)).filter(|other| {
            edge && DVec2::from_array(other.data.lip[1 - outer]).distance_squared(lip[outer])
                < 1e-10
        });
        let mut discharge = segment.data.discharge;
        let mut launch = segment.data.launch_speed;
        let mut launch_depth = segment.data.launch_depth;
        let mut top = segment.data.path[0].height;
        let lip_place = if edge { lip[outer] } else { centre };
        if let Some(neighbour) = joined {
            let (p, v, t, d) = sample(neighbour);
            world = (world + p) * 0.5;
            velocity = (velocity + v) * 0.5;
            time = f64::midpoint(time, t);
            distance = f64::midpoint(distance, d);
            discharge = f64::midpoint(discharge, neighbour.data.discharge);
            launch = f64::midpoint(launch, neighbour.data.launch_speed);
            launch_depth = f64::midpoint(launch_depth, neighbour.data.launch_depth);
            top = f64::midpoint(top, neighbour.data.path[0].height);
        } else {
            let offset = lip_place - centre;
            world += DVec3::new(offset.x, 0.0, offset.y);
        }
        let physical = sheet.sample(discharge, launch, top - world.y, distance.max(0.0));
        if fraction >= 0.0 {
            let join = (1.0 - distance / (0.25 + 3.0 * launch_depth)).clamp(0.0, 1.0);
            world.y += launch_depth * join * join;
            let normal = DVec3::new(across.x, 0.0, across.y)
                .cross(velocity)
                .normalize_or_zero();
            let forward = DVec3::new(velocity.x, 0.12, velocity.z);
            let outward = if normal.dot(forward) >= 0.0 {
                normal
            } else {
                -normal
            };
            if !edge {
                let bulb = (4.0 * fraction * (1.0 - fraction)).max(0.0);
                world += outward * bulb * 0.65 * physical.thickness;
            }
        }
        Vertex {
            world_time: world.as_vec3().extend(time as f32).to_array(),
            velocity_along: velocity
                .as_vec3()
                .extend(lip_place.dot(across) as f32)
                .to_array(),
            discharge: [
                launch as f32,
                physical.white as f32,
                0.0, // distance since detaching from a support
                physical.thickness as f32,
            ],
            across_fraction: [
                across.x as f32,
                segment.bottom.distance as f32,
                across.y as f32,
                fraction as f32,
            ],
            edge_receiver: [
                f32::from(edge),
                level as f32,
                contact,
                f32::from(joined.is_some()),
            ],
        }
    };
    [at(0), at(1), at(2)]
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "row counts are clamped to the prepared vertex capacity and output uses shader metres"
)]
fn mesh(
    survey: &mut transit::Survey,
    group: usize,
    segments: &[Segment],
    spacing: f64,
    sheet: thrum_water_model::SheetProfile,
    rocks: Option<&super::rocks::Rocks>,
    period: f32,
) {
    let rows = segments
        .iter()
        .map(|segment| (segment.bottom.distance / spacing).ceil())
        .fold(1.0, f64::max)
        .min(ROWS as f64) as usize;
    // A passing fold moves the end of every edge, so a shared edge
    // needs identical stations even where only one side hits a rock.
    let rows = if segments.iter().any(|s| s.bends.is_some()) {
        ROWS
    } else {
        rows
    };
    for (index, segment) in segments.iter().enumerate() {
        let section = |t| {
            let mut row = segment.turn(curtain(strip(segments, index, sheet, t)));
            // There is no entrainment from free flight before launch.
            // Carry the chart's period limit in its place until the vertex shader.
            if t <= 0.0 {
                for v in &mut row {
                    v.discharge[1] = -period;
                }
            }
            row
        };
        let stations = || {
            [-0.65, -0.33, 0.0]
                .into_iter()
                .chain((1..=rows).map(|row| row as f64 / rows as f64))
        };
        // Keep every segment connected as it thins, even when its
        // neighbour is already a trickle. Only local coverage changes.
        let mut stations_in_flight = Vec::with_capacity(rows + 4);
        stations_in_flight.push(section(-1.0));
        for fraction in stations() {
            let mut bottom = section(fraction);
            if fraction > 0.0
                && fraction < 1.0
                && let Some(rocks) = rocks
            {
                for vertex in &mut bottom {
                    vertex.shelter(rocks);
                }
            }
            stations_in_flight.push(bottom);
        }
        let top = *stations_in_flight.last().expect("at least the lip");
        survey.curtains.push(front::Curtain {
            id: segment.data.id,
            group,
            rows: stations_in_flight,
        });
        if segment.plunge.is_some() {
            pool::record(&mut survey.contacts, top, segment);
        }
        let lip = curtain(strip(segments, index, sheet, 0.0));
        let width = (lip[1].velocity_along[3] - lip[0].velocity_along[3]).abs();
        for column in 0..COLUMNS {
            let vertex = lip[column];
            let path = segment
                .bends
                .as_ref()
                .and_then(|bends| bends[column].as_ref());
            let end = path.map_or_else(|| top[column].knot(1.0), |runoff| runoff.spray);
            let flux = vertex.discharge[0] * vertex.discharge[3];
            if width <= 0.0 || flux <= 0.0 {
                continue;
            }
            // Flight time and the first swept contact are shared with
            // the sheet. Skip columns still thick at their fastest point.
            let drop = (vertex.world_time[1] - end.place.y).max(0.0);
            let speed = vertex.discharge[0].hypot((19.62 * drop).sqrt());
            if end.time > 0.0 && flux < 0.42 * sheet.tear as f32 * speed {
                let flight = super::runoff::Flight {
                    start: vertex.knot(0.0),
                    end,
                    splay: 0.,
                    normal: Vec3::new(vertex.across_fraction[0], 0.0, vertex.across_fraction[2]),
                };
                let mut free = detached(vertex, width, &flight, rocks);
                free.across_fraction[3] = 0.0;
                survey.flights.push(free);
            }
            if let Some(runoff) = path {
                film::record(&mut survey.contacts, vertex, width, runoff);
                for flight in &runoff.flights {
                    survey.flights.push(detached(vertex, width, flight, rocks));
                }
            }
        }
    }
}

// One instance per free flight. Individual parcels are born on the
// GPU, so the mesh stays resident while the water supply is steady.
fn detached(
    lip: Vertex,
    width: f32,
    path: &super::runoff::Flight,
    rocks: Option<&super::rocks::Rocks>,
) -> Vertex {
    let source = path.start;
    let unit_rate = lip.discharge[0] * lip.discharge[3];
    let rate = unit_rate * width;
    let duration = path.end.time - source.time;
    let spreading = super::runoff::air_growth(unit_rate, source.velocity.length());
    // The trajectory already gives velocity. Reuse its three floats
    // and the spare distance and level for five local contact planes.
    let [a, b, c, d, e] = [0.1, 0.3, 0.5, 0.7, 0.9].map(|t| {
        let p = source.place.lerp(path.end.place, t)
            + Vec3::Y * (4.905 * duration * duration * t * (1.0 - t));
        rocks
            .and_then(|r| r.clearance(p, 0.36))
            .map_or(0.0, clearance_plane)
    });
    Vertex {
        world_time: source.place.extend(source.time).to_array(),
        velocity_along: [a, b, c, lip.velocity_along[3]],
        // Negative span marks a landing in the moving pool, as
        // distinct from another solid hit on the way down.
        discharge: [
            rate,
            duration,
            if lip.edge_receiver[2] > 0. && (path.end.place.y - lip.edge_receiver[1]).abs() < 0.001
            {
                -width
            } else {
                width
            },
            d,
        ],
        // Direction gives the support normal, excess length the
        // transverse speed. W is positive on runoff, zero at the
        // original brink, negative for the film on a wet contact.
        across_fraction: (path.normal * (1.0 + path.splay))
            .extend(spreading.max(1.0e-8))
            .to_array(),
        edge_receiver: path.end.place.extend(e).to_array(),
    }
}

// Six bits per component and clearance give a 5.7 mm step. Keep the
// integer exactly representable in a float on both native and WebGPU.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "four clamped six-bit fields occupy at most 24 bits"
)]
fn clearance_plane(delta: Vec3) -> f32 {
    let n = delta.normalize_or(Vec3::Y);
    let [x, y, z] = (n * 31.5 + 31.5)
        .clamp(Vec3::ZERO, Vec3::splat(63.0))
        .round()
        .as_uvec3()
        .to_array();
    let d = (delta.length() * (63.0 / 0.36)).min(63.0) as u32;
    (x | (y << 6) | (z << 12) | (d << 18)) as f32
}

fn section_vertex(section: [Vertex; 3], distance: f32) -> Vertex {
    if distance >= 1.0 {
        return section[2];
    }
    let (a, b, t) = if distance <= 0.5 {
        (section[0], section[1], 2.0 * distance)
    } else {
        (section[1], section[2], 2.0 * distance - 1.0)
    };
    let interpolate = |a, b| Vec4::from_array(a).lerp(Vec4::from_array(b), t).to_array();
    Vertex {
        world_time: interpolate(a.world_time, b.world_time),
        velocity_along: interpolate(a.velocity_along, b.velocity_along),
        discharge: interpolate(a.discharge, b.discharge),
        across_fraction: interpolate(a.across_fraction, b.across_fraction),
        edge_receiver: interpolate(a.edge_receiver, b.edge_receiver),
    }
}

// Adjacent faces of the same lip share the exact same edge. Feather
// only at a bank. A column boundary is never a gap in the current.
#[expect(clippy::cast_precision_loss, reason = "fixed column count")]
fn curtain(section: [Vertex; 3]) -> [Vertex; COLUMNS + 1] {
    std::array::from_fn(|column| {
        let part = column as f32 / COLUMNS as f32;
        let mut vertex = section_vertex(section, part);
        let edge = |end: Vertex, distance: f32| {
            (1.0 - end.edge_receiver[3]) * (1.0 - 6.0 * distance).max(0.0)
        };
        vertex.edge_receiver[0] = edge(section[0], part) + edge(section[2], 1.0 - part);
        vertex.edge_receiver[3] = 0.0;
        vertex
    })
}

fn stitch(vertices: &mut Vec<Vertex>, top: &[Vertex; COLUMNS + 1], bottom: &[Vertex; COLUMNS + 1]) {
    for i in 0..COLUMNS {
        let [a, b, c, d] = [top[i], top[i + 1], bottom[i], bottom[i + 1]];
        if [a, b, c, d].iter().all(|v| v.edge_receiver[3] >= 1.0) {
            continue;
        }
        let upper = contact::split(a, b);
        let lower = contact::split(c, d);
        if upper.is_none() && lower.is_none() {
            vertices.extend([a, b, c, b, d, c]);
            continue;
        }
        let middle = |u, v| [section_vertex([u, u, v], 0.75); 2];
        let [e, f] = upper.unwrap_or_else(|| middle(a, b));
        let [g, h] = lower.unwrap_or_else(|| middle(c, d));
        vertices.extend([a, e, c, e, g, c, f, b, h, b, d, h]);
    }
}

#[cfg(test)]
mod tests {
    use super::{super::plunge::Band, Clock};
    use thrum_test_support::{record, records};

    impl records::Kind for Band {
        const KIND: Option<records::RecordScalar> = None;
    }

    #[test]
    fn the_sheet_and_reach_share_the_carriage_clock() {
        let source = records::declarations(include_str!("sheet.wgsl"));
        records::named(
            "waterfall sheet clock",
            &source,
            &[record!(Clock as "FallFrame", phase as "clock", carriage, wind, bands)],
        );
    }
}
