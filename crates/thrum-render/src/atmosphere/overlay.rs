//! Physical sky radiance for the optional world-light producers.

pub(crate) use super::charts::{
    CHART_LIGHTING_BINDING, CHART_LIGHTING_BYTES, ChartBindings, ChartLighting, LENT, Lighting,
    REFLECTION_TAGS_BINDING, REFLECTION_TAGS_BYTES, ReflectionTags,
};
use crate::lighting::programs::Shader;
use crate::shaders::CloudVariant;

const EDGE: u32 = 48;
#[derive(Clone)]
pub(super) struct Target {
    pub(super) texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    pub(super) lighting: Lighting,
    pub(super) chart_lighting: wgpu::Buffer,
    pub(super) reflection_tags: wgpu::Buffer,
}

impl Target {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, view_volume: bool) -> Self {
        let size = wgpu::Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 6,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky overlay"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // Until the contribution publishes its first valid weather frame the
        // overlay is transparent, including after a device replacement.
        queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(&vec![[0_u16, 0, 0, 0x3c00]; (6 * EDGE * EDGE) as usize]),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(EDGE * 8),
                rows_per_image: Some(EDGE),
            },
            size,
        );
        let overlay = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let chart_lighting = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("atmosphere chart lighting"),
            size: CHART_LIGHTING_BYTES,
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let reflection_tags = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("atmosphere reflection tags"),
            size: REFLECTION_TAGS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Self {
            texture,
            view: overlay,
            chart_lighting,
            reflection_tags,
            lighting: if view_volume {
                Lighting::Overlay
            } else {
                Lighting::OverlayAndHaze
            },
        }
    }
}

pub(super) fn prepare_diffuse(
    device: &crate::device::PipelineDevice,
    uniform: &wgpu::Buffer,
    chart: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    environment: &wgpu::Buffer,
    target: &Target,
    (directional, cloud): (&wgpu::Buffer, Option<&super::cloud::CloudPrepared>),
) -> (crate::device::ComputePipeline, wgpu::BindGroup) {
    let haze = target.lighting == Lighting::OverlayAndHaze;
    let variant = cloud.map_or(CloudVariant::Absent, super::cloud::CloudPrepared::variant);
    let diffuse = pipeline(
        device,
        "atmosphere overlay diffuse irradiance",
        "diffuse_main",
        Shader::AtmosphereOverlayDiffuse(haze, variant),
    );
    let mut entries = vec![
        buffer(0, uniform),
        view(1, chart),
        sampler_entry(2, sampler),
        buffer(3, environment),
        view(5, &target.view),
        buffer(6, directional),
    ];
    entries.push(buffer(8, &target.chart_lighting));
    if haze && let Some(cloud) = cloud {
        entries.extend([view(13, &cloud.view), buffer(14, &cloud.uniform)]);
        if let Some(band) = &cloud.band {
            entries.extend(band.entries());
        }
    }
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("atmosphere overlay diffuse inputs"),
        layout: &diffuse.get_bind_group_layout(0),
        entries: &entries,
    });
    (diffuse, group)
}

#[derive(Clone)]
pub(super) struct ChartLightingPass {
    classify: (crate::device::ComputePipeline, wgpu::BindGroup),
    changed_haze: Option<(crate::device::ComputePipeline, wgpu::BindGroup)>,
    cached_haze: Option<(crate::device::ComputePipeline, wgpu::BindGroup)>,
}

impl ChartLightingPass {
    pub(super) fn select(
        &self,
        classify: bool,
        haze: bool,
    ) -> Option<(&crate::device::ComputePipeline, &wgpu::BindGroup)> {
        let pair = match (classify, haze) {
            (true, true) => self.changed_haze.as_ref(),
            (true, false) => Some(&self.classify),
            (false, true) => self.cached_haze.as_ref(),
            (false, false) => None,
        };
        pair.map(|(pipeline, group)| (pipeline, group))
    }
}

pub(super) fn prepare_chart_lighting(
    device: &crate::device::PipelineDevice,
    [snapshot, live]: [&wgpu::Buffer; 2],
    chart: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    target: &Target,
    (directional, cloud): (&wgpu::Buffer, Option<&super::cloud::CloudPrepared>),
) -> ChartLightingPass {
    let haze = target.lighting == Lighting::OverlayAndHaze;
    let variant = cloud.map_or(CloudVariant::Absent, super::cloud::CloudPrepared::variant);
    let faces = target.texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let mut entries = vec![buffer(8, &target.chart_lighting)];
    if haze {
        entries.extend([
            buffer(0, snapshot),
            view(1, chart),
            sampler_entry(2, sampler),
            buffer(4, live),
            view(5, &target.view),
            buffer(6, directional),
        ]);
        if let Some(cloud) = cloud {
            entries.extend([view(13, &cloud.view), buffer(14, &cloud.uniform)]);
            if let Some(band) = &cloud.band {
                entries.extend(band.entries());
            }
        }
    }
    let prepare = |entry, entries: &[wgpu::BindGroupEntry<'_>]| {
        let pipeline = pipeline(
            device,
            "atmosphere chart overlay",
            entry,
            Shader::AtmosphereChartOverlay(haze, variant),
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atmosphere chart overlay inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries,
        });
        (pipeline, group)
    };
    let cached_haze = haze.then(|| prepare("haze_main", &entries));
    entries.push(view(7, &faces));
    let changed_haze = haze.then(|| prepare("changed_haze_main", &entries));
    let classify = prepare(
        "classify_main",
        &[buffer(8, &target.chart_lighting), view(7, &faces)],
    );
    ChartLightingPass {
        classify,
        changed_haze,
        cached_haze,
    }
}

fn pipeline(
    device: &crate::device::PipelineDevice,
    name: &str,
    entry: &str,
    shader: Shader,
) -> crate::device::ComputePipeline {
    let module = shader.compile(device, name);
    device.compute(&wgpu::ComputePipelineDescriptor {
        label: Some(name),
        layout: None,
        module: &module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

fn buffer(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn view(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn sampler_entry(binding: u32, sampler: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::Sampler(sampler),
    }
}
