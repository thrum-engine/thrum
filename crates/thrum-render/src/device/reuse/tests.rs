//! Borrow through the same descriptor constructors as a scene, with new inputs on every visit.
use crate::device::{DevicePool, PipelineDevice};

const SHADER: &str = "
override gain: f32 = 1.0;
@vertex fn corner() -> @builtin(position) vec4f { return vec4f(0., 0., 0., 1.); }
@fragment fn colour() -> @location(0) vec4f { return vec4f(gain); }
@fragment fn other() -> @location(0) vec4f { return vec4f(0.25); }
";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Change {
    None,
    Source,
    Entry,
    Constant,
    Format,
    Raster,
    Layout,
    RawLayout,
    RawShader,
    Implicit,
}

fn render(site: &PipelineDevice, change: Change) -> wgpu::RenderPipeline {
    wgpu::RenderPipeline::clone(&draw(site, change))
}

fn draw(site: &PipelineDevice, change: Change) -> crate::device::RenderPipeline {
    let source = if change == Change::Source {
        SHADER.replace("vec4f(gain)", "vec4f(gain * 0.5)")
    } else {
        SHADER.to_owned()
    };
    let module = site.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("prepared colours"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let extra = [crate::binding::uniform(0, wgpu::ShaderStages::FRAGMENT, 16)];
    let group = site.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: if change == Change::Layout {
            &extra
        } else {
            &[]
        },
    });
    let raw = group.clone().into_raw();
    let layout = site.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(if change == Change::RawLayout {
            &raw
        } else {
            &group
        })],
        immediate_size: 0,
    });
    let external = module.clone().into_raw();
    let fragment = if change == Change::Entry {
        "other"
    } else {
        "colour"
    };
    let format = if change == Change::Format {
        wgpu::TextureFormat::Rgba16Float
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    site.render(&wgpu::RenderPipelineDescriptor {
        label: Some("scene reuse"),
        layout: (change != Change::Implicit).then_some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("corner"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: (change == Change::Raster).then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: if change == Change::RawShader {
                &external
            } else {
                &module
            },
            entry_point: Some(fragment),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[(
                    "gain",
                    if change == Change::Constant {
                        0.25
                    } else {
                        1.0
                    },
                )],
                ..Default::default()
            },
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn check(site: &PipelineDevice, pool: &DevicePool) {
    let visit = |change, submit| {
        let (next, mut residency) = site.prepare_pipelines(pool);
        let pipeline = render(&next, change);
        if submit {
            residency.submitted();
        }
        pipeline
    };
    assert!(site.can_share_baked_products(pool));
    let refused = visit(Change::None, false);
    assert_eq!(pool.retained_bytes(), 0);
    let first = visit(Change::None, true);
    assert_ne!(refused, first);
    let bytes = pool.retained_bytes();
    assert!(bytes > 0);
    assert_eq!(first, visit(Change::None, true));
    assert_eq!(
        pool.retained_bytes(),
        bytes,
        "a hit cannot publish a duplicate"
    );
    for change in [
        Change::Source,
        Change::Entry,
        Change::Constant,
        Change::Format,
        Change::Raster,
        Change::Layout,
    ] {
        let changed = visit(change, true);
        assert_ne!(first, changed, "{change:?}");
        assert_eq!(changed, visit(change, true), "{change:?}");
    }
    for change in [Change::RawLayout, Change::RawShader, Change::Implicit] {
        let unknown = visit(change, true);
        assert_ne!(first, unknown, "{change:?}");
        assert_ne!(unknown, visit(change, true), "{change:?}");
    }
    assert_eq!(first, visit(Change::None, true));
    let foreign = DevicePool::new(1 << 20);
    assert!(!site.can_share_baked_products(&foreign));
    let (other, mut refused) = site.prepare_pipelines(&foreign);
    assert_ne!(first, render(&other, Change::None));
    refused.submitted();
    assert_eq!(foreign.retained_bytes(), 0);

    let (next, mut active) = site.prepare_pipelines(pool);
    assert_eq!(first, render(&next, Change::None));
    active.submitted();
    let serial = active.leases[0].serial();
    let (waiting, mut awaiting_draw) = site.prepare_pipelines(pool);
    pool.trim(0);
    assert_ne!(first, render(&waiting, Change::None));
    awaiting_draw.submitted();
    assert_eq!(awaiting_draw.leases.len(), 1);
    assert_ne!(awaiting_draw.leases[0].serial(), serial);
    assert_eq!(active.leases[0].serial(), serial);
    assert!(active.leases[0].get(pool.generation()).is_some());
    assert_ne!(
        first,
        render(&next, Change::None),
        "recording ends on submission"
    );
    assert_ne!(first, visit(Change::None, true));

    let (late, mut deferred) = site.prepare_pipelines(pool);
    let before_loss = render(&late, Change::Format);
    assert_eq!(before_loss, render(&late, Change::Format));
    let key = pool.generation().clone();
    pool.retire();
    assert!(!site.can_share_baked_products(pool));
    assert_ne!(
        before_loss,
        render(&late, Change::Format),
        "an open preparation cannot reuse its own retired pipeline"
    );
    deferred.submitted();
    assert!(active.leases[0].get(&key).is_none());
    assert!(deferred.leases[0].get(&key).is_none());
    assert_eq!(pool.retained_bytes(), 0);
    assert_ne!(before_loss, visit(Change::Format, true));
    assert_eq!(pool.retained_bytes(), 0);
}

#[test]
fn the_complete_descriptor_and_device_govern_reuse() {
    let device = thrum_test_support::device_without_gpu().0;
    let pool = DevicePool::new(1 << 20);
    let site = PipelineDevice::mint(&device, 1).for_pool(&pool);
    check(&site, &pool);
}

#[test]
fn gpu_only_identical_submitted_programs_survive_scene_changes() {
    let Some(opened) = crate::test_device::open(
        "pipeline residency",
        None,
        crate::capabilities::DeviceProfile::Portable,
        &crate::capabilities::DeviceRestriction::default(),
    ) else {
        return;
    };
    #[cfg(live_shaders)]
    check_saved_source(&opened.device);
    let device = &opened.capabilities;
    check(device.site(), device.pool());
}

#[cfg(live_shaders)]
#[test]
fn a_file_save_keys_by_accepted_source_and_a_refusal_keeps_the_last_version() {
    check_saved_source(&thrum_test_support::device_without_gpu().0);
}

#[cfg(live_shaders)]
fn check_saved_source(device: &wgpu::Device) {
    let pool = DevicePool::new(1 << 20);
    let site = PipelineDevice::mint(device, 1).for_pool(&pool);
    let shaders = site.shaders();
    let checkout = thrum_test_support::Scratch::new("program-sources");
    let path = checkout.as_ref().join("crates/sample/src/run.wgsl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, SHADER).unwrap();
    assert_eq!(
        shaders.watch_checkout(checkout.as_ref(), &[]),
        std::slice::from_ref(&path)
    );

    let visit = || {
        let (next, mut residency) = site.prepare_pipelines(&pool);
        let pipeline = draw(&next, Change::None);
        residency.submitted();
        pipeline
    };
    assert!(!site.can_share_baked_products(&pool));
    let title = visit();
    let first = wgpu::RenderPipeline::clone(&title);
    assert_eq!(first, *visit());

    std::fs::write(&path, SHADER.replace("vec4f(gain)", "vec4f(gain * 0.5)")).unwrap();
    let saved = shaders.reload().unwrap().unwrap();
    assert!(saved.pipelines > 0);
    assert!(shaders.install());
    assert_ne!(first, *title);
    let changed = wgpu::RenderPipeline::clone(&visit());
    assert_ne!(first, changed);
    assert_eq!(changed, *visit());

    std::fs::write(&path, "broken").unwrap();
    assert!(shaders.reload().unwrap().is_err());
    assert_eq!(changed, *visit());

    std::fs::write(&path, SHADER).unwrap();
    shaders.reload().unwrap().unwrap();
    assert!(shaders.install());
    assert_eq!(first, *visit());
}

#[cfg(live_shaders)]
#[test]
fn trial_edits_bypass_even_an_open_preparation() {
    let device = thrum_test_support::device_without_gpu().0;
    let pool = DevicePool::new(1 << 20);
    let site = PipelineDevice::mint(&device, 1).for_pool(&pool);
    let (cold, mut ready) = site.prepare_pipelines(&pool);
    let first = render(&cold, Change::None);
    ready.submitted();
    let (before, mut pending) = site.prepare_pipelines(&pool);
    // The empty trial is the reference arm of a shader measurement.
    site.shaders().try_edits("").unwrap();
    assert!(!site.can_share_baked_products(&pool));
    assert_ne!(first, render(&before, Change::None));
    site.shaders()
        .try_edits("vec4f(gain)\0vec4f(gain * 0.5)")
        .unwrap();
    let changed = render(&before, Change::None);
    assert_ne!(first, changed);
    pending.submitted();
    let (next, _held) = site.prepare_pipelines(&pool);
    assert_ne!(first, render(&next, Change::None));
    assert_eq!(site.shaders().edited().unwrap(), [2]);
}
