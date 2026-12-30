use super::{
    Layer,
    parameters::Uniform,
    pass::{COMPOSE, FIELD, TRACE, compose_pipeline, declaration, transport_textures},
    profile::{SkyProfile, Stops},
};
use crate::{Error, WeatherMap};
use crate::{
    ground::{
        GroundField,
        band::Band,
        lighting::{FIRST, LightTable},
    },
    noise::{DETAIL_SIZE, Noise},
};
use thrum_render::contribution::{AfterOpaqueKind, SceneSurface};
use thrum_render::{binding, runtime::PipelineInput};

fn validate_profile(profile: SkyProfile, max_extent: u32) -> Result<(), Error> {
    if profile.extent.contains(&0)
        || !profile.step.is_finite()
        || profile.step <= 0.0
        || profile.light_samples > 3
        || ![1, 2, 4].contains(&profile.refresh_stride)
    {
        return Err(Error::Unsupported("cloud layer extent or march controls"));
    }
    if profile.extent.into_iter().any(|side| side > max_extent) {
        return Err(Error::DeviceLimit("cloud layer texture extent"));
    }
    Ok(())
}

fn prepare_detail_noise(
    device: &thrum_render::runtime::PipelineDevice,
    seed: u32,
    accepted: Option<&Layer>,
) -> (Noise, Option<wgpu::CommandBuffer>) {
    if let Some(layer) = accepted {
        (layer.detail_noise.clone(), None)
    } else {
        let noise = Noise::new(device, DETAIL_SIZE, "cloud detail noise");
        let command = noise.prepare(device, seed, "detail");
        (noise, Some(command))
    }
}

impl Layer {
    #[expect(
        clippy::too_many_lines,
        reason = "prepare the layer's texture bindings and fixed pipelines together"
    )]
    pub(crate) fn new(
        surface: &SceneSurface<'_>,
        weather: &WeatherMap,
        sun: &crate::SunPath,
        target: (&wgpu::Texture, &wgpu::Buffer),
        placed_map: Option<&wgpu::Texture>,
        profile: SkyProfile,
        follows_extent: bool,
        deck_light: super::DeckLight,
        shapes: Option<&crate::shapes::Shapes>,
        accepted: Option<&Self>,
        ground: Option<(&GroundField, &LightTable, &Band, &wgpu::Buffer)>,
    ) -> Result<(Self, Option<wgpu::CommandBuffer>), Error> {
        validate_profile(profile, surface.limits.max_texture_dimension_2d)?;
        let device = surface.device;
        let (detail_noise, initialization) = prepare_detail_noise(device, weather.seed(), accepted);
        let environment = if ground.is_some() && shapes.is_some() {
            surface.environment_transport_products()
        } else {
            surface.environment_products()
        }
        .ok_or(Error::Unsupported(
            "cloud Sky requires the physical environment",
        ))?;
        let params = ground.map_or_else(
            || super::parameters::parameter_buffer(device),
            |(_, _, _, params)| params.clone(),
        );
        let lighting =
            super::light::Lighting::new(surface, weather, &environment, ground.is_some())?;
        let ground_stops = ground.is_some();
        let stops = if ground_stops {
            Stops::SparseGround
        } else if weather.volume.local_volumes() && shapes.is_none() {
            Stops::SparseSky
        } else {
            Stops::Centre
        };
        let render_capacity = surface.render_capacity.unwrap_or(profile.extent);
        let capacity = if ground_stops || follows_extent {
            std::array::from_fn(|i| profile.extent[i].max(render_capacity[i]))
        } else {
            profile.extent
        };
        let retained = accepted.filter(|layer| {
            let texture = &layer.textures[0];
            [texture.width(), texture.height()] == capacity.map(|side| side.div_ceil(2))
        });
        let textures = retained.map_or_else(
            || transport_textures(device, capacity, stops.per_pixel()),
            |layer| layer.textures.clone(),
        );
        let uniform_entry = binding::uniform(
            0,
            wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::FRAGMENT,
            size_of::<Uniform>() as u64,
        );
        let texture_entry = |binding, storage, filterable| {
            let visibility = wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::FRAGMENT;
            if storage {
                binding::storage_texture(
                    binding,
                    visibility,
                    wgpu::StorageTextureAccess::WriteOnly,
                    wgpu::TextureFormat::Rgba16Float,
                    wgpu::TextureViewDimension::D2Array,
                )
            } else {
                binding::texture(
                    binding,
                    visibility,
                    wgpu::TextureSampleType::Float { filterable },
                    wgpu::TextureViewDimension::D2Array,
                )
            }
        };
        let mut trace_entries = vec![
            uniform_entry,
            texture_entry(1, false, false),
            texture_entry(2, false, false),
            texture_entry(3, true, false),
            texture_entry(4, true, false),
            texture_entry(5, false, true),
            texture_entry(6, false, true),
            texture_entry(7, false, true),
            binding::storage(9, wgpu::ShaderStages::COMPUTE, true, 0),
            binding::uniform(10, wgpu::ShaderStages::COMPUTE, lighting.ambient.size()),
            binding::texture(
                11,
                wgpu::ShaderStages::COMPUTE,
                wgpu::TextureSampleType::Float { filterable: true },
                wgpu::TextureViewDimension::D3,
            ),
            binding::texture(
                12,
                wgpu::ShaderStages::COMPUTE,
                wgpu::TextureSampleType::Float { filterable: true },
                wgpu::TextureViewDimension::D3,
            ),
            binding::sampler(
                13,
                wgpu::ShaderStages::COMPUTE,
                wgpu::SamplerBindingType::Filtering,
            ),
            binding::uniform(8, wgpu::ShaderStages::COMPUTE, 96),
        ];
        let use_textures = weather.volume.use_textures();
        trace_entries.extend(crate::WeatherVolume::read_layout(20, 21, 22, use_textures));
        let light_cache = {
            let (fine, coarse) = weather.volume.light_levels();
            super::light_cache::LightCache::new(
                device,
                &fine,
                coarse
                    .map(|bricks| bricks.slots)
                    .filter(|_| stops != Stops::Centre),
                ground_stops,
            )
        };
        // Ground skies have no local light cache, and need its storage slot for the list of land.
        if !ground_stops {
            trace_entries.push(binding::storage(23, wgpu::ShaderStages::COMPUTE, false, 0));
        }
        if ground.is_some() {
            trace_entries.extend(GroundField::layout(FIRST));
            trace_entries.extend(LightTable::layout());
        }
        if stops.per_pixel() {
            trace_entries.push(super::temporal::rejected_entry());
        }
        let trace_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(TRACE),
            entries: &trace_entries,
        });
        let input = declaration(TRACE, AfterOpaqueKind::Compute, Vec::new()).input_layout(device);
        // The pass that keeps or lists land marches nothing. With a layout of its own, the stops
        // it reads take none of the textures that the trace may have on a portable device.
        let surface_entries = trace_entries
            .iter()
            .filter(|entry| super::trace_group::SURFACE.contains(&entry.binding))
            .copied()
            .collect::<Vec<_>>();
        let surface_shares = surface_entries.iter().map(|entry| entry.binding).collect();
        let surface_layout = stops.per_pixel().then(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("cloud trace surface"),
                entries: &[&surface_entries[..], &super::temporal::kept_entries()].concat(),
            })
        });
        let views: Vec<_> = weather.textures()[..2]
            .iter()
            .map(|t| {
                t.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                })
            })
            .chain(sun.products().iter().map(|t| {
                t.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..wgpu::TextureViewDescriptor::default()
                })
            }))
            .collect();
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: params.as_entire_binding(),
        }];
        entries.extend(views.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry {
            binding: [1, 2, 5, 6, 7][i],
            resource: wgpu::BindingResource::TextureView(v),
        }));
        entries.push(wgpu::BindGroupEntry {
            binding: 8,
            resource: target.1.as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 9,
            resource: lighting.phase.as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 10,
            resource: lighting.ambient.as_entire_binding(),
        });
        entries.extend([
            sun.shape_noise.bind(11),
            detail_noise.bind(12),
            wgpu::BindGroupEntry {
                binding: 13,
                resource: wgpu::BindingResource::Sampler(&sun.shape_noise.sampler),
            },
        ]);
        entries.extend(weather.volume.read_entries(20, 21, 22));
        if !ground_stops {
            entries.push(wgpu::BindGroupEntry {
                binding: 23,
                resource: light_cache.buffer.as_entire_binding(),
            });
        }
        if let Some((field, phases, band, _)) = ground {
            entries.extend(field.entries(FIRST));
            entries.extend(phases.entries(band));
        }
        let trace_bindings = super::trace_group::TraceBindings::new(
            &trace_layout,
            surface_layout
                .as_deref()
                .map(|layout| (layout, surface_shares)),
            &entries,
        );
        let mut layouts = vec![Some(&environment.layout), Some(&input), Some(&trace_layout)];
        if let Some(shapes) = shapes {
            layouts.push(Some(&shapes.layout));
        }
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(TRACE),
            bind_group_layouts: &layouts,
            immediate_size: 0,
        });
        let surface_pipeline = surface_layout.as_ref().map(|layout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cloud trace surface"),
                bind_group_layouts: &[Some(&environment.layout), Some(&input), Some(layout)],
                immediate_size: 0,
            })
        });
        let quality = accepted.map_or(
            super::Quality {
                stride: profile.refresh_stride,
                light_samples: profile.light_samples,
                layer_percent: 100,
                step: profile.step,
                cap: super::MAX_TRACE_SAMPLES,
                lengthen: 0,
                sunlight: 100,
            },
            |layer| layer.quality,
        );
        let local_volumes = weather.volume.local_volumes();
        let has_coarse = weather.volume.has_coarse();
        let overlay = surface.sky_overlay_target().map(|target| {
            super::overlay::Overlay::new(
                surface,
                target,
                &environment,
                &trace_layout,
                shapes,
                ground.is_some(),
                local_volumes,
                has_coarse,
                use_textures,
                deck_light,
            )
        });
        let recipe = super::programs::Recipe {
            device: device.clone(),
            layout: pipeline_layout,
            surface: surface_pipeline,
            shader: super::programs::Shader {
                environment: environment.shader_source.clone(),
                shapes: shapes.is_some(),
                stops,
                use_textures,
                light_requests: light_cache.enabled().then_some(light_cache.requests),
                local_volumes,
                has_coarse,
                deck_light,
            },
        };
        let choices = accepted.is_some_and(|layer| layer.programs.choices);
        #[cfg_attr(
            target_arch = "wasm32",
            expect(
                clippy::arc_with_non_send_sync,
                reason = "a browser prepares and draws on one thread"
            )
        )]
        let programs = std::sync::Arc::new(recipe).make(choices);
        let (field_layout, field_bindings) = field_bindings(
            device,
            weather,
            target.0,
            placed_map,
            environment.exposure_buffers(),
            ground.map(|(field, _, band, _)| (field, band)),
        );
        let field_group = field_bindings.field_groups(device, environment.exposure_buffers());
        let (compose, compose_group, compose_layout) = compose(
            surface,
            &params,
            &textures,
            uniform_entry,
            |binding, storage| texture_entry(binding, storage, false),
            &input,
            ground_stops && local_volumes && shapes.is_none(),
        );
        let field_pipeline =
            field_pipeline(surface, &compose_layout, &field_layout, ground.is_some());
        let temporal = super::temporal::Temporal::new(
            surface,
            &params,
            &textures,
            &compose_layout,
            environment.exposure_buffers(),
            retained.map(|layer| &layer.temporal),
            stops.per_pixel(),
        );
        let trace_groups = trace_bindings.bind(device, &textures, &temporal.targets);
        let resize_bindings = super::trace_group::ResizeBindings {
            trace: trace_bindings,
            compose_layout,
        };
        Ok((
            Self {
                quality,
                environment,
                lighting,
                temporal,
                refresh: retained.map_or_else(super::refresh::RefreshCycle::default, |layer| {
                    layer.refresh.clone()
                }),
                committed: retained.and_then(|layer| layer.committed),
                pending: None,
                ordinal: accepted.map_or(0, |layer| layer.ordinal),
                trace_stride: accepted.map_or(1, |layer| layer.trace_stride),
                params,
                queue: surface.queue.clone(),
                textures,
                detail_noise,
                programs,
                light_cache: {
                    let mut cache = light_cache;
                    if let Some(layer) = accepted {
                        cache.set_selection(layer.local_light);
                    }
                    cache
                },
                local_light: accepted.map_or_else(Default::default, |layer| layer.local_light),
                local_light_age: accepted.map_or(4.0, |layer| layer.local_light_age),
                light_record: super::light_cache::LightRecord::default(),
                compose,
                field_pipeline,
                field_overlay: crate::FieldOverlay::Off,
                trace_groups,
                cost_arm: (crate::shade::CostArm::Production, false),
                march_arm: crate::shade::MarchArm::Production,
                billow_detail: super::BillowDetail::Enabled,
                resize_bindings,
                compose_group,
                field_bindings,
                field_group,
                has_placed_map: placed_map.is_some(),
                stops,
                profile_extent: profile.extent,
                follows_extent,
                deck_light,
                high_ice: 0.0,
                local_volumes,
                render_extent: render_capacity,
                overlay,
            },
            initialization,
        ))
    }
}

fn field_bindings(
    device: &thrum_render::runtime::PipelineDevice,
    weather: &WeatherMap,
    sun: &wgpu::Texture,
    placed_map: Option<&wgpu::Texture>,
    exposure: &[wgpu::Buffer; 2],
    ground: Option<(&GroundField, &Band)>,
) -> (
    PipelineInput<wgpu::BindGroupLayout>,
    super::trace_group::TraceBindings,
) {
    use wgpu::TextureViewDimension::{D2, D2Array};
    let fields = [
        (&weather.textures()[0], D2Array),
        (&weather.textures()[1], D2Array),
        (placed_map.unwrap_or(&weather.textures()[0]), D2Array),
        (sun, D2),
    ];
    let mut entries: Vec<_> = fields
        .map(|(_, dimension)| dimension)
        .into_iter()
        .zip(0..)
        .map(|(dimension, binding)| {
            binding::texture(
                binding,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: false },
                dimension,
            )
        })
        .collect();
    entries.push(binding::uniform(4, wgpu::ShaderStages::FRAGMENT, 16));
    if let Some((_, band)) = ground {
        let fragment = wgpu::ShaderStages::FRAGMENT;
        entries.extend(GroundField::layout(5).map(|mut entry| {
            entry.visibility = fragment;
            entry
        }));
        entries.extend([
            binding::texture(
                8,
                fragment,
                wgpu::TextureSampleType::Float { filterable: false },
                wgpu::TextureViewDimension::D3,
            ),
            binding::uniform(9, fragment, band.mapping.size()),
        ]);
    }
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("cloud internal fields"),
        entries: &entries,
    });
    let views = fields.map(|(texture, dimension)| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(dimension),
            ..Default::default()
        })
    });
    let mut entries: Vec<_> = views
        .iter()
        .zip(0..)
        .map(|(view, binding)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        })
        .collect();
    entries.push(wgpu::BindGroupEntry {
        binding: 4,
        resource: exposure[0].as_entire_binding(),
    });
    if let Some((field, band)) = ground {
        entries.extend(field.entries(5));
        entries.extend([
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(&band.view),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: band.mapping.as_entire_binding(),
            },
        ]);
    }
    let fixed = super::trace_group::TraceBindings::new(&layout, None, &entries);
    (layout, fixed)
}

pub(super) fn compose(
    surface: &SceneSurface<'_>,
    params: &wgpu::Buffer,
    textures: &[wgpu::Texture; 2],
    uniform_entry: wgpu::BindGroupLayoutEntry,
    texture_entry: impl Fn(u32, bool) -> wgpu::BindGroupLayoutEntry,
    input: &wgpu::BindGroupLayout,
    filter_ground_plume_metadata: bool,
) -> (
    thrum_render::runtime::RenderPipeline,
    wgpu::BindGroup,
    wgpu::BindGroupLayout,
) {
    let device = surface.device;
    let mut sampled = [texture_entry(1, false), texture_entry(2, false)];
    for entry in &mut sampled {
        entry.ty = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
    }
    let compose_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(COMPOSE),
        entries: &[uniform_entry, sampled[0], sampled[1]],
    });
    let compose_group = super::temporal::compose_group(device, params, textures, &compose_layout);
    let compose_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(COMPOSE),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "const FILTER_GROUND_PLUME_METADATA: bool = {filter_ground_plume_metadata};\n{}\n{}\n{}\n{}",
                include_str!("params.wgsl"),
                thrum_render::abi::VIEW_BINDINGS_WGSL,
                include_str!("stop_pixels.wgsl"),
                include_str!("compose.wgsl")
            )
            .into(),
        ),
    });
    let compose = compose_pipeline(surface, input, &compose_layout, &compose_shader, true);
    (compose, compose_group, compose_layout.into_raw())
}

fn field_pipeline(
    surface: &SceneSurface<'_>,
    layer_layout: &wgpu::BindGroupLayout,
    field_layout: &wgpu::BindGroupLayout,
    ground: bool,
) -> thrum_render::runtime::RenderPipeline {
    let device = surface.device;
    let input = declaration(FIELD, AfterOpaqueKind::PreTone, Vec::new()).input_layout(device);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(FIELD),
        bind_group_layouts: &[
            Some(surface.view_layout),
            Some(&input),
            Some(layer_layout),
            Some(field_layout),
        ],
        immediate_size: 0,
    });
    let ground_source = if ground {
        GroundField::source(3, 5) + include_str!("field_ground.wgsl")
    } else {
        "fn ground_field_value(field:u32, uv:vec2<f32>)->f32 { return 0.0; }".into()
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(FIELD),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{}\n{ground_source}\n{}",
                include_str!("params.wgsl"),
                include_str!("field_overlay.wgsl"),
            )
            .into(),
        ),
    });
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(FIELD),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface.color_formats[0],
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
