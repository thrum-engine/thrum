//! Reflect every supported view fragment variant so a new shader input cannot
//! silently outgrow the stage counts admitted before pipeline creation.
use super::*;

#[test]
fn secondary_shader_layout_is_bounded_by_the_admission_counts() {
    for atmosphere in [false, true] {
        for shadows in [false, true] {
            for cloud in [false, true] {
                if cloud && !atmosphere {
                    continue;
                }
                let source = crate::synthetic::scene_source::secondary_source(
                    &crate::synthetic::scene_source::fixtures::secondary(
                        atmosphere,
                        atmosphere && shadows,
                        cloud,
                        crate::render_config::SunShadows::from(shadows),
                    ),
                );
                let module = wgpu::naga::front::wgsl::parse_str(&source).expect("view shader");
                let info = wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .expect("valid view shader");
                let entry = module
                    .entry_points
                    .iter()
                    .position(|entry| {
                        entry.name
                            == if shadows {
                                "secondary_shadowed_fragment"
                            } else {
                                "secondary_fragment"
                            }
                    })
                    .expect("view fragment");
                let (reflected, _) = reflect(&module, &info, entry);
                let lights = binding::StageBindings {
                    uniform_buffers: 3 + u32::from(atmosphere) + u32::from(cloud),
                    sampled_textures: 5 * u32::from(atmosphere) + u32::from(cloud),
                    storage_buffers: 3,
                    samplers: 2 * u32::from(atmosphere),
                    storage_textures: 0,
                };
                let view = view_entries(
                    false,
                    crate::capabilities::culling::CullMode::Direct,
                    shadows,
                    atmosphere,
                );
                let (opaque, lit) = shader_inputs(&view, lights, false, true);
                check_reflected(reflected, opaque);
                assert_eq!(
                    reflected.uniform_buffers, opaque.uniform_buffers,
                    "atmosphere={atmosphere} shadows={shadows} cloud={cloud}"
                );
                // The material layout also reserves the unused normal texture array.
                assert_eq!(
                    reflected.sampled_textures + 1,
                    opaque.sampled_textures,
                    "atmosphere={atmosphere} shadows={shadows} cloud={cloud}"
                );
                let kept = crate::synthetic::surfaces::lit_source(&source, shadows);
                let resolve = lit.expect("surface resolve");
                assert_eq!(resolve.uniform_buffers, opaque.uniform_buffers + 1);
                assert_eq!(resolve.sampled_textures + 1, opaque.sampled_textures);
                assert_resolve(&kept, resolve);
            }
        }
    }
}

/// Reflect what the secondary resolve actually reads, including the plane-air
/// path, the extra height map and the material pass's three images.
fn assert_resolve(source: &str, admitted: binding::StageBindings) {
    let module = wgpu::naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    let info = wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    let entry = module
        .entry_points
        .iter()
        .position(|entry| entry.name == "shaded_lit")
        .expect("surface resolve");
    let (counts, mut kept) = reflect(&module, &info, entry);
    kept.sort_unstable();
    assert_eq!(kept, [0, 1, 2, 3]);
    check_reflected(counts, admitted);
}

fn reflect(
    module: &wgpu::naga::Module,
    info: &wgpu::naga::valid::ModuleInfo,
    entry: usize,
) -> (binding::StageBindings, Vec<u32>) {
    use wgpu::naga::{AddressSpace, TypeInner};
    let mut counts = binding::StageBindings::default();
    let mut kept = Vec::new();
    for (handle, global) in module.global_variables.iter() {
        let Some(slot) = &global.binding else {
            continue;
        };
        if info.get_entry_point(entry)[handle].is_empty() {
            continue;
        }
        if slot.group == 2 {
            kept.push(slot.binding);
        }
        match global.space {
            AddressSpace::Uniform => counts.uniform_buffers += 1,
            AddressSpace::Storage { .. } => counts.storage_buffers += 1,
            AddressSpace::Handle => match module.types[global.ty].inner {
                TypeInner::Image { .. } => counts.sampled_textures += 1,
                TypeInner::Sampler { .. } => counts.samplers += 1,
                _ => panic!("unexpected handle"),
            },
            _ => panic!("unexpected binding"),
        }
    }
    (counts, kept)
}

fn check_reflected(used: binding::StageBindings, admitted: binding::StageBindings) {
    let limits = wgpu::Limits {
        max_uniform_buffers_per_shader_stage: admitted.uniform_buffers,
        max_sampled_textures_per_shader_stage: admitted.sampled_textures,
        max_samplers_per_shader_stage: admitted.samplers,
        max_storage_buffers_per_shader_stage: admitted.storage_buffers,
        max_storage_textures_per_shader_stage: admitted.storage_textures,
        ..binding::StageBindings::portable_limits()
    };
    assert!(used.fits(&limits), "{used:?} exceeds {admitted:?}");
    assert!(
        admitted.fits(&binding::StageBindings::portable_limits()),
        "{admitted:?}"
    );
}

#[test]
fn the_view_sheet_and_each_fragment_limit_participate_in_admission() {
    use binding::StageBindings;
    let view = view_entries(
        false,
        crate::capabilities::culling::CullMode::Direct,
        true,
        true,
    );
    let light = StageBindings {
        uniform_buffers: 7,
        sampled_textures: 8,
        storage_buffers: 7,
        samplers: 14,
        storage_textures: 0,
    };
    let (opaque, resolve) = shader_inputs(&view, light, true, true);
    let resolve = resolve.expect("resolve");
    let (plain, no_resolve) = shader_inputs(&view, light, false, false);
    assert_eq!(no_resolve, None);
    assert_eq!(opaque.sampled_textures, plain.sampled_textures + 1);
    assert_eq!(opaque.sampled_textures, 16);
    assert_eq!(opaque.storage_buffers, 8);
    assert_eq!(opaque.samplers, 16);
    assert_eq!(resolve.uniform_buffers, 12);
    let portable = StageBindings::portable_limits();
    assert_eq!(admit_fragment(opaque, &portable), Ok(()));
    assert_eq!(admit_fragment(resolve, &portable), Ok(()));
    for limits in [
        wgpu::Limits {
            max_sampled_textures_per_shader_stage: 15,
            ..portable.clone()
        },
        wgpu::Limits {
            max_storage_buffers_per_shader_stage: 7,
            ..portable.clone()
        },
        wgpu::Limits {
            max_samplers_per_shader_stage: 15,
            ..portable.clone()
        },
    ] {
        assert_eq!(
            admit_fragment(opaque, &limits),
            Err(SecondaryViewError::ShaderLimit)
        );
    }
    let short = wgpu::Limits {
        max_uniform_buffers_per_shader_stage: 11,
        ..portable
    };
    assert_eq!(admit_fragment(opaque, &short), Ok(()));
    assert_eq!(
        admit_fragment(resolve, &short),
        Err(SecondaryViewError::RecordLimit)
    );
}
