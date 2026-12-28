//! Compare each shortcut with the full filter on the same texels, including folds and grazing planes.
use crate::shaders::wgsl;

const COMPARE: &str = r"
@group(0) @binding(0) var<storage, read_write> decisions: array<u32>;

var<private> folded: bool;
var<private> limits: vec2<f32>;

fn lamp_map_of(index: u32) -> vec4<f32> { return vec4(0.0); }

fn lamp_map_block(corner: vec2<f32>, layer: u32) -> vec4<f32> {
    let fraction = fract(vec4(0.0, 0.25, 0.5, 0.75) + dot(corner, vec2(0.125, 0.0625)));
    return limits.x + fraction * limits.y;
}

// The same plane, always tested at all sixteen texels.
fn reference(point: vec3<f32>, normal: vec3<f32>) -> f32 {
    let lifted = point+normal*(0.01+0.004*length(point));
    let distance = length(lifted);
    let height = dot(lifted,normal);
    if distance <= 1e-4 || height >= -1e-5 { return 1.0; }
    let look = lamp_look(lifted,distance,height,normal);
    folded = look.at_a_fold;
    let first = floor(look.texel-0.5)-1.0;
    var blocks: array<LampBlock,4>;
    for (var i = 0u; i < 4u; i++) {
        let corner = first+2.0*vec2<f32>(vec2(i&1u,i>>1u));
        let depths = lamp_map_block(corner,0u);
        if folded {
            blocks[i] = lamp_block_at_a_fold(look,distance/height,normal,corner,depths);
        } else {
            blocks[i] = lamp_block(look,corner,depths);
        }
    }
    return lamp_filtered(fract(look.texel-0.5),blocks[0],blocks[1],blocks[2],blocks[3]);
}

@compute @workgroup_size(64)
fn compare(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let uv = vec2<f32>(f32(i & 255u), f32(i >> 8u)) / 255.0;
    let ray = lamp_map_direction(uv);
    let tangent = normalize(cross(ray, select(vec3(1.0,0.0,0.0), vec3(0.0,1.0,0.0), abs(ray.x) > 0.9)));
    let incidence = 0.001 + f32((i * 13u) % 29u) / 29.0;
    let normal = normalize(tangent * sqrt(1.0 - incidence*incidence) - ray * incidence);
    let distance = 0.25 + 0.0625 * f32(i % 1024u);
    // Hit distances on both sides of the plane, all zero, or all clear.
    let mean = select(f32((i * 17u) % 241u) / 200.0, 0.0, i % 53u == 0u);
    let variation = select(0.05, 0.0, i % 3u == 0u || mean == 0.0);
    limits = distance * vec2(mean, variation);
    let point = ray * distance;
    let bound = lamp_seen(0u, point, normal, vec3(1.0));
    let filtered = reference(point, normal);
    // 0 is partial, 1 dark and 2 clear. Keep a separate count of each at a fold.
    let code = select(select(0u, 1u, filtered == 0.0), 2u, filtered == 1.0);
    decisions[i] = select(code + select(0u, 3u, folded), 6u, bound != filtered);
}
";

#[test]
fn the_bounds_preserve_the_full_lamp_filter_gpu() {
    const TESTS: u32 = 256 * 256;
    let Some(gpu) = thrum_test_support::gpu("lamp filter bounds", None) else {
        return;
    };
    let (device, queue) = gpu.portable(None);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("compare lamp visibility"),
        source: wgpu::ShaderSource::Wgsl(
            [
                wgsl!("synthetic/lamp_shadows/map.wgsl"),
                wgsl!("synthetic/lamp_shadows/seen.wgsl"),
                COMPARE,
            ]
            .join("\n")
            .into(),
        ),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("compare"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(TESTS) * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: output.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(TESTS / 64, 1, 1);
    }
    let readback = thrum_test_support::readback::Readback::buffer(
        &device,
        &mut encoder,
        &output,
        ..output.size(),
    );
    let bytes = readback.wait(&device, queue.submit([encoder.finish()]));
    let mut counts = [0; 6];
    for (i, &word) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let at = u32::from_le_bytes(word);
        assert!(at < 6, "filter disagrees at ({}, {})", i % 256, i / 256);
        counts[at as usize] += 1;
    }
    assert!(counts.iter().all(|count| *count > 0), "{counts:?}");
}
