use thrum_render::{abi, record_layouts};
use thrum_test_support::records;
use wgpu::util::DeviceExt;

fn headers() -> String {
    [
        abi::VIEW_BINDINGS_WGSL,
        abi::ENVIRONMENT_LIGHT_WGSL,
        abi::MATERIAL_RECORD_WGSL,
        abi::INSTANCE_RECORD_WGSL,
    ]
    .join("\n")
}

const ROWS: [&str; 5] = [
    "ViewRecord",
    "ViewAuxRecord",
    "EnvironmentLight",
    "MaterialRecord",
    "InstanceRecord",
];

#[test]
fn the_canonical_declarations_match_all_host_offsets() {
    let source = headers();
    let layouts = record_layouts()
        .into_iter()
        .filter(|layout| ROWS.contains(&layout.name) || layout.name == "WeatherFrame")
        .collect::<Vec<_>>();
    assert_eq!(layouts.len(), 6);
    records::named("shared scene declarations", &source, &layouts);
    for declaration in [abi::VIEW_RECORD_WGSL, abi::VIEW_AUX_RECORD_WGSL] {
        assert_eq!(source.matches(declaration).count(), 1);
    }
}

#[test]
fn each_scene_word_survives_its_real_gpu_binding() {
    let Some(gpu) = thrum_test_support::gpu("each_scene_word_survives_its_real_gpu_binding", None)
    else {
        return;
    };
    let (device, queue) = gpu.portable(Some(wgpu::Features::empty()));
    let source = headers()
        + r"
@group(0) @binding(2) var<uniform> sky: EnvironmentLight;
@group(0) @binding(3) var<storage, read> surface: MaterialRecord;
@group(0) @binding(4) var<storage, read> entity: InstanceRecord;
@group(0) @binding(5) var<storage, read_write> words: array<vec4<u32>>;
var<private> at: u32;
fn vector(v: vec4f) {
    words[at] = bitcast<vec4u>(v);
    at += 1u;
}
fn matrix(m: mat4x4f) {
    for(var i=0u;i<4u;i++) {vector(m[i]);}
}
@compute @workgroup_size(1)
fn observe() {
    matrix(view.view_proj);
    matrix(view.previous_view_proj);
    vector(view.camera_xyz_time);
    vector(view.pre_exposure_inv_exposure_jitter);
    matrix(view.unjittered_view_proj);
    vector(vec4f(view.mip_bias,bitcast<f32>(view.jitter_phase),view.hand,bitcast<f32>(view.audience)));
    matrix(view_aux.inverse_view_proj);
    vector(view_aux.viewport_inv_viewport);
    vector(view_aux.near_far);
    vector(view_aux.time);
    vector(bitcast<vec4f>(view_aux.flags));
    vector(view_aux.subrectangle);
    vector(sky.horizontal_irradiance);
    for(var i=0u;i<9u;i++){vector(sky.sky_diffuse[i]);}
    matrix(sky.weather.rain_view_proj);
    vector(sky.weather.rain_metrics);
    vector(sky.weather.rain_from);
    vector(sky.weather.rain_state);
    vector(sky.weather.weather_surface);
    vector(sky.weather.weather_wind);
    vector(sky.weather.weather_flash);
    vector(surface.base);
    vector(surface.emissive_cutoff);
    vector(surface.surface);
    vector(bitcast<vec4f>(surface.flags));
    vector(bitcast<vec4f>(surface.texture_layers));
    vector(surface.transmission);
    matrix(entity.current);
    matrix(entity.previous);
    for(var i=0u;i<3u;i++){vector(entity.normal[i]);}
    vector(bitcast<vec4f>(entity.ids));
    vector(vec4f(
        flash_day_share(vec4f(0), vec3f(1000)),
        flash_day_share(vec4f(1000,1000,1000,0), vec3f(0)),
        flash_day_share(vec4f(0,0,0,1), vec3f(1000)),
        flash_day_share(vec4f(1000,1000,1000,1), vec3f(0))));

}
";
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("observe"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let layouts = record_layouts();
    let mut expected = Vec::new();
    let mut buffers = Vec::new();
    for (index, name) in ROWS.into_iter().enumerate() {
        let layout = layouts.iter().find(|row| row.name == name).unwrap();
        let start = expected.len();
        let first = 0x3f00_0000u32 + u32::try_from(start).unwrap();
        expected.extend(first..first + u32::try_from(layout.size / 4).unwrap());
        buffers.push(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(name),
                contents: bytemuck::cast_slice(&expected[start..]),
                usage: if index < 3 {
                    wgpu::BufferUsages::UNIFORM
                } else {
                    wgpu::BufferUsages::STORAGE
                },
            }),
        );
    }
    expected.extend([1.0_f32, 0.0, 0.0, 1.0].map(f32::to_bits));
    buffers.push(device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::try_from(expected.len() * 4).unwrap(),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    }));
    let entries = (0..)
        .zip(&buffers)
        .map(|(binding, buffer)| wgpu::BindGroupEntry {
            binding,
            resource: buffer.as_entire_binding(),
        })
        .collect::<Vec<_>>();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    queue.submit([encoder.finish()]);
    let read = thrum_test_support::readback::buffer(&device, &queue, buffers.last().unwrap(), ..);
    assert_eq!(read, bytemuck::cast_slice::<u32, u8>(&expected));
}
