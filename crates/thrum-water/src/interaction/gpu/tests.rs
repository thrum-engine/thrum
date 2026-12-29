use super::{Cell, CellCarriage, Interaction, Patch, SampleSettings, Step, step_source};
use thrum_test_support::{record, records};

#[test]
fn the_spray_tag_transmits_bearing_and_partitions_the_same_momentum() {
    use crate::interaction::{Limits, Mailbox};
    let mailbox = Mailbox::new(Limits::default(), false, None);
    let impulse = thrum_water_model::Impulse {
        id: 0,
        tick: 1,
        place: [0.; 2],
        vertical: 0.8,
        radius: 0.04,
    };
    let sphere = crate::interaction::Collision::Sphere(impulse.radius);
    for fraction in [-0.01, 1.01, f64::NAN] {
        mailbox.post_collision(impulse, 100., fraction, sphere);
    }
    mailbox.post_oblique_impact(impulse, 2., [0., f64::NAN]);
    mailbox.post_oblique_impact(impulse, 2., [0., -0.6]);
    let hits = mailbox.pages.lock().unwrap();
    let kicks = &hits.impulses[&1].impulses;
    assert_eq!(kicks.len(), 1);
    let (strength, encoded) = kicks[0].spray();
    assert!((strength - 1.).abs() < 1e-6);
    assert_eq!(kicks[0].work_j, 2.);
    let tag = encoded + 192.;
    let across = (tag.floor() - 192.) / 63.;
    assert!((across - 0.6).abs() <= 0.5 / 63.);
    assert_eq!(tag.fract(), 0.75);
    assert_eq!(kicks[0].impulse.vertical, 0.8);
}

#[test]
fn interaction_records_match_the_shader_layout() {
    let step = step_source(false);
    let ladder = step_source(true);
    let sample = Interaction::sample_source(0, 0, 1, true);
    let validate = |source: &str| {
        let shader = wgpu::naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&shader)
        .expect("portable interaction shader");
    };
    // Each shader also validates as a portable module, beyond the record check.
    validate(&step);
    validate(&ladder);
    records::named("current ladder", &ladder, &[record!(CellCarriage, weights)]);
    validate(&sample);
    for enabled in [false, true] {
        validate(
            &(Interaction::sample_source(0, 0, 1, enabled) + Interaction::lens_source(enabled)),
        );
    }
    records::named(
        "interaction step",
        &step,
        &[
            record!(
                Step,
                shift,
                current,
                old_base,
                new_base,
                cell_base,
                region,
                source_first,
                source_count,
                depth_index,
                level,
                metres,
                depth,
                seconds,
                ticks,
                forcing,
            ),
            record!(Cell, region, low, high, blend, shore_loss),
            record!(Patch, place, axis, footprint, impulse, spread, age, detail),
        ],
    );
    records::named(
        "interaction sample",
        &sample,
        &[record!(
            SampleSettings as "WakeSettings",
            origins,
            clocks,
            bases,
            fine_origins,
            fine_clock,
            fine_bases
        )],
    );
}

#[test]
fn curvature_crosses_cells_and_tracks_the_display_clock() {
    let Some(thrum_test_support::Opened { device, queue, .. }) = thrum_test_support::open(
        "wake curvature",
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Portable,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    // Two snapshots of a cubic surface, with one a scaled copy of
    // the other. The analytic Laplacian is affine, so both spatial
    // and temporal interpolation are exact even across a cell edge.
    let source = concat!(
        "const WAKE_SIDE = 8u;\n",
        include_str!("../sample.wgsl"),
        r"
var<private> wake_endpoints: array<vec2<f32>,128>;
var<private> wake_settings: WakeSettings;
@group(0) @binding(0) var<storage, read_write> samples: array<f32>;
@compute @workgroup_size(1) fn probe(@builtin(global_invocation_id) id: vec3<u32>) {
    for (var i = 0u; i < 64u; i++) {
        let x = 0.25 * f32(i % 8u);
        let z = 0.25 * f32(i / 8u);
        let h = x*x*x + 2.*z*z + 0.5*x*z;
        wake_endpoints[i] = vec2(h, 0.);
        wake_endpoints[64u+i] = vec2(2.*h, 0.);
    }
    wake_settings.origins[0] = vec4(0.,0.,0.25,0.);
    wake_settings.origins[1] = vec4(30.,30.,2.,0.);
    wake_settings.origins[2] = wake_settings.origins[0];
    wake_settings.origins[3] = wake_settings.origins[1];
    wake_settings.bases = vec4(0u,0u,64u,64u);
    wake_settings.clocks = vec4(0.25,1./60.,1.,0.);
    let x = 0.75 + f32(id.x) / 32.;
    var lap = 0.;
    _ = wake_surface(vec2(x, 1.5 - x*0.5), &lap);
    samples[id.x] = lap;
}"
    );
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("wake curvature"),
        size: 68,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("wake curvature"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let site = thrum_render::runtime::PipelineDevice::untracked(device.clone());
    let pipeline = site.compute(&wgpu::ComputePipelineDescriptor {
        label: Some("wake curvature"),
        layout: None,
        module: &module,
        entry_point: Some("probe"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("wake curvature"),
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
        pass.dispatch_workgroups(17, 1, 1);
    }
    let staging =
        thrum_test_support::readback::Readback::buffer(&device, &mut encoder, &output, 0..68);
    let bytes = staging.wait(&device, queue.submit([encoder.finish()]));
    for (i, &lap) in (0u16..17).zip(bytemuck::cast_slice::<_, f32>(&bytes)) {
        let x = 0.75 + f32::from(i) / 32.;
        assert!((lap - 1.25 * (6. * x + 4.)).abs() < 1e-4, "{x}: {lap}");
    }
}
