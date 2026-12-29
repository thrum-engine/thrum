//! Sample a moving breaker, a receding one, and their limiting cases.
//! The projected patches should follow the transported film and air stocks.

#[test]
fn the_breaker_keeps_its_mean_film_and_air_as_the_crest_passes() {
    const COUNT: u32 = 16384;
    let Some(thrum_test_support::Opened { device, queue, .. }) = thrum_test_support::open(
        "breaker patches",
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Portable,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    let source = concat!(
        include_str!("../underwater/bubbles.wgsl"),
        include_str!("noise.wgsl"),
        include_str!("swash.wgsl"),
        include_str!("../surface/section_field.wgsl"),
        r"
const RUNUP_SURF = false;
// A six-cell lip over a flat pool. Its free edge is at x = 48.
// Distance is positive in the air pocket and negative in water.
fn test_distance(x:f32,y:f32)->f32 {
    return min(y-10.,max(x-48.,max(20.-y,y-26.)));
}
fn cavity_read(cell:vec3<u32>)->mat2x4<f32>{
    let x=f32(cell.x);
    let y=f32(cell.y);
    let d=vec4(test_distance(x,y),test_distance(x+1.,y),
        test_distance(x,y+1.),test_distance(x+1.,y+1.));
    return mat2x4(d,d);
}
@group(0) @binding(0) var<storage,read_write> results:array<vec2<f32>>;
@compute @workgroup_size(64) fn probe(@builtin(global_invocation_id) id:vec3<u32>) {
    if all(id.xy==vec2(0u)) {
        var h=Hollow(vec3(24.,10.,32.),1.,vec2(1.,0.),0.,1.);
        let pool=attached_water(h);
        let roof=sky_from_barrel(h,h.point,vec3(0.,1.,0.),0.001);
        let sky=sky_from_barrel(h,vec3(60.,10.,32.),vec3(0.,1.,0.),0.001);
        h.point.y=26.;
        results[7*16384]=vec2(pool,attached_water(h));
        results[7*16384+1]=vec2(roof,sky);
    }
    // Stratify the labels over an area much larger than the largest eddy.
    let cell=vec2<f32>(vec2(id.x%128u,id.x/128u));
    let label=1.28*(cell+vec2(noise_hash(cell+5.),noise_hash(cell+7.)));
    // Air, film, pixel size, and travel in one frame (metres).
    let cases=array(
        vec4(0.28,0.60,0.004,0.),
        vec4(0.28,0.60,0.01,0.18),
        vec4(0.28,0.60,4.,1.),
        vec4(0.08,0.,0.008,0.1),
        vec4(0.,0.75,0.012,0.06),
        vec4(1.,0.12,0.012,0.06),
        vec4(0.,0.,0.012,0.06));
    let c=cases[id.y];
    var grain=vec4(0.);
    var plume=vec2(1.);
    let film=swash_cover(vec4(c.xy,0.,0.),vec4(label,c.zw),1.,&grain,&plume);
    results[id.y*16384u+id.x]=vec2(film,c.x*plume.x*plume.y);
}"
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("breaker patches"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let site = thrum_render::runtime::PipelineDevice::untracked(device.clone());
    let pipeline = site.compute(&wgpu::ComputePipelineDescriptor {
        label: Some("breaker patches"),
        layout: None,
        module: &module,
        entry_point: Some("probe"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let size = (u64::from(COUNT) * 7 + 2) * 8;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("breaker film and integrated air"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("breaker patches"),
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
        pass.dispatch_workgroups(COUNT / 64, 7, 1);
    }
    let readback =
        thrum_test_support::readback::Readback::buffer(&device, &mut encoder, &output, 0..size);
    let mapped = readback.wait(&device, queue.submit([encoder.finish()]));
    let values: &[[f32; 2]] = bytemuck::cast_slice(&mapped);
    let (values, paths) = values.split_at(COUNT as usize * 7);
    assert_eq!(paths[0], [1., 0.], "only the pool carries the stock");
    assert_eq!(paths[1], [0., 1.], "only the open view sees sky");
    let roller = 1. - (-0.60_f32).exp();
    let expected = [
        [roller, 0.28],
        [roller, 0.28],
        [roller, 0.28],
        [0., 0.08],
        [0.75, 0.],
        [1. - (-0.12_f32).exp(), 1.],
        [0., 0.],
    ];
    for (i, samples) in values
        .as_chunks::<{ COUNT as usize }>()
        .0
        .iter()
        .enumerate()
    {
        let mut means = [0.; 2];
        for [film, air] in samples {
            assert!((0.0..=1.).contains(film) && (0.0..=1.).contains(air));
            means[0] += film;
            means[1] += air;
        }
        let means = means.map(|x| x / COUNT as f32);
        let gaps = samples.iter().filter(|s| s[0] < 0.1).count();
        eprintln!("case {i} film and air {means:?}, {gaps} gaps");
        for (mean, target) in means.into_iter().zip(expected[i]) {
            if target == 0. {
                assert_eq!(mean, 0.);
            } else {
                assert!((mean - target).abs() < 0.025, "case {i} {mean} vs {target}");
            }
        }
        match i {
            // Resolved rollers keep open water even in motion.
            0 | 1 => assert!(gaps > samples.len() / 6),
            2 => assert!(gaps < samples.len() / 100),
            _ => {}
        }
    }
}
