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
                let mut uniforms = 0;
                let mut textures = 0;
                for (handle, global) in module.global_variables.iter() {
                    if global.binding.is_none() || info.get_entry_point(entry)[handle].is_empty() {
                        continue;
                    }
                    uniforms += u32::from(global.space == wgpu::naga::AddressSpace::Uniform);
                    textures += u32::from(matches!(
                        module.types[global.ty].inner,
                        wgpu::naga::TypeInner::Image { .. }
                    ));
                }
                let lights = binding::StageBindings {
                    uniform_buffers: 3 + u32::from(atmosphere) + u32::from(cloud),
                    sampled_textures: 5 * u32::from(atmosphere) + u32::from(cloud),
                    ..Default::default()
                };
                let counts = shader_input_counts(shadows, atmosphere, lights, false);
                assert_eq!(
                    uniforms, counts[0],
                    "atmosphere={atmosphere} shadows={shadows} cloud={cloud}"
                );
                // The material layout also reserves the unused normal texture array.
                assert_eq!(
                    textures + 1,
                    counts[1],
                    "atmosphere={atmosphere} shadows={shadows} cloud={cloud}"
                );
                let kept = crate::synthetic::surfaces::lit_source(&source, shadows);
                let admission = shader_input_counts(shadows, atmosphere, lights, true);
                assert_eq!(admission, [counts[0] + 1, counts[1]]);
                assert_resolve(&kept, admission);
            }
        }
    }
}

/// Reflect what the secondary resolve actually reads, including the plane-air
/// path, the extra height map and the material pass's three images.
fn assert_resolve(source: &str, [uniforms, textures]: [u32; 2]) {
    use wgpu::naga::{AddressSpace, TypeInner};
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
    kept.sort_unstable();
    assert_eq!(kept, [0, 1, 2, 3]);
    assert!(
        counts.uniform_buffers <= uniforms && counts.sampled_textures < textures,
        "{counts:?}"
    );
    assert!(
        counts.fits(&binding::StageBindings::portable_limits()),
        "{counts:?}"
    );
}
