use super::{Path, PathBuf};
use crate::device::PipelineDevice;

fn shader(checkout: &Path) -> PathBuf {
    let path = checkout.join("crates/sample/src/run.wgsl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "fn run() {}\n").unwrap();
    path
}

#[test]
fn unrelated_devices_watch_their_own_files() {
    let first = thrum_test_support::Scratch::new("first-checkout");
    let second = thrum_test_support::Scratch::new("second-checkout");
    let a = shader(first.as_ref());
    let b = shader(second.as_ref());
    let a_site = PipelineDevice::mint(&thrum_test_support::device_without_gpu().0, 1);
    let b_site = PipelineDevice::mint(&thrum_test_support::device_without_gpu().0, 1);
    assert_eq!(
        a_site.shaders().watch_checkout(first.as_ref(), &[]),
        std::slice::from_ref(&a)
    );
    assert_eq!(
        b_site.shaders().watch_checkout(second.as_ref(), &[]),
        std::slice::from_ref(&b)
    );
    assert!(a_site.shaders().last_read(&b).is_none());
    assert!(b_site.shaders().last_read(&a).is_none());
    assert_eq!(
        a_site.clone().shaders().last_read(&a).as_deref(),
        Some("fn run() {}\n")
    );
    let session = std::sync::Arc::downgrade(&a_site.shaders().0);
    let module = a_site.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("first site"),
        source: wgpu::ShaderSource::Wgsl("fn run() {}\n".into()),
    });
    drop(a_site);
    assert!(
        session.upgrade().is_none(),
        "a saved recipe must not retain its registry"
    );
    drop(module);
}

#[test]
fn trial_edits_stay_with_their_host_even_when_it_shares_a_device() {
    let device = thrum_test_support::device_without_gpu().0;
    let first = PipelineDevice::mint(&device, 1);
    let peer = PipelineDevice::mint(&device, 1);
    let shaders = first.shaders();
    shaders.try_edits("1u\0return_value()").unwrap();
    let text = "fn return_value() -> u32 { return 7u; }\nfn run() -> u32 { return 1u; }";
    for site in [&peer, &first] {
        let _module = site.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("two hosts"),
            source: wgpu::ShaderSource::Wgsl(text.into()),
        });
    }
    assert_eq!(shaders.edited().unwrap(), [1]);
    assert_eq!(peer.shaders().edited().unwrap(), Vec::<usize>::new());
    let mut next = PipelineDevice::mint(&device, 2);
    next.follow_shaders(shaders);
    let _module = next.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("replacement"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    assert_eq!(shaders.edited().unwrap(), [2]);
    assert_eq!(peer.shaders().edited().unwrap(), Vec::<usize>::new());
}

fn watched_pipeline(checkout: &Path) -> (PathBuf, PipelineDevice, crate::device::ComputePipeline) {
    let file = shader(checkout);
    let device = thrum_test_support::device_without_gpu().0;
    let site = PipelineDevice::mint(&device, 1);
    let shaders = site.shaders();
    let text = "@compute @workgroup_size(1) fn main() {}\n";
    std::fs::write(&file, text).unwrap();
    assert_eq!(
        shaders.watch_checkout(checkout.as_ref(), &[]),
        std::slice::from_ref(&file)
    );
    let module = site.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("runs"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let layout = site.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    let live = site.compute(&wgpu::ComputePipelineDescriptor {
        label: Some("runs"),
        layout: Some(&layout),
        module: &module,
        entry_point: Some("main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    (file, site, live)
}

#[test]
fn dropping_the_last_owner_before_install_leaves_the_revision_alone() {
    let checkout = thrum_test_support::Scratch::new("gone-before-install");
    let (file, site, live) = watched_pipeline(checkout.as_ref());
    let shaders = site.shaders();
    let revision = shaders.revision();
    // A previous command may have used this pipeline to make a table.
    let _recorded = wgpu::ComputePipeline::clone(&live);
    std::fs::write(
        &file,
        "@compute @workgroup_size(1) fn main() { _ = 11u; }\n",
    )
    .unwrap();
    assert_eq!(shaders.reload().unwrap().unwrap().pipelines, 1);
    drop(live);
    assert!(!shaders.install());
    assert_eq!(shaders.revision(), revision);
    assert!(!shaders.take_remake());

    for _ in 0..=super::FRAMES_BEFORE_RELOAD {
        shaders.recording();
    }
    assert!(shaders.take_remake());
}

#[test]
fn refusing_a_pipeline_leaves_no_candidate_modules_or_pending_installs() {
    let checkout = thrum_test_support::Scratch::new("refused-shader");
    let (file, site, live) = watched_pipeline(checkout.as_ref());
    let shaders = site.shaders();
    let first = wgpu::ComputePipeline::clone(&live);
    let before = shaders.registry().modules.len();
    // The text compiles, but this pipeline has no group for its new binding.
    std::fs::write(&file, "@group(0) @binding(0) var<uniform> x: u32;\n@compute @workgroup_size(1) fn main() { _ = x; }\n").unwrap();
    assert!(matches!(
        shaders.reload(),
        Some(Err(super::ReloadError::Pipeline { .. }))
    ));
    assert_eq!(shaders.registry().modules.len(), before);
    assert!(!shaders.install());
    assert_eq!(*live, first);
}
