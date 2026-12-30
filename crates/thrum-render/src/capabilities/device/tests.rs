//! WP24: the portable request's texture-compression opt-in, planned against fixed offers.

use super::{DeviceProfile, DeviceRecipe, DeviceRestriction, PORTABLE_TEXTURE_COMPRESSION};
use crate::capabilities::{DeviceContext, HardwareLaunchError};
use wgpu::Features as F;

/// Features every profile requests where offered.
const BASE: F = DeviceContext::TIMING_FEATURES
    .union(DeviceContext::SUN_MAP_FEATURES)
    .union(DeviceContext::EDGE_FEATURES);
/// Features every offer carries: those, sliced 3D BC, ASTC HDR and an unrelated feature.
const ALWAYS: F = BASE
    .union(F::TEXTURE_COMPRESSION_BC_SLICED_3D)
    .union(F::TEXTURE_COMPRESSION_ASTC_HDR)
    .union(F::SHADER_F16);

fn offers() -> [(&'static str, F); 4] {
    [
        ("neither", ALWAYS),
        ("ASTC only", ALWAYS | F::TEXTURE_COMPRESSION_ASTC),
        ("BC only", ALWAYS | F::TEXTURE_COMPRESSION_BC),
        (
            "both",
            ALWAYS | F::TEXTURE_COMPRESSION_ASTC | F::TEXTURE_COMPRESSION_BC,
        ),
    ]
}

fn adapter_limits() -> wgpu::Limits {
    wgpu::Limits {
        max_texture_dimension_2d: 16_384,
        max_storage_buffers_per_shader_stage: 31,
        ..wgpu::Limits::default()
    }
}

fn plan(recipe: &DeviceRecipe<'_>, offered: F) -> Result<(F, wgpu::Limits), HardwareLaunchError> {
    recipe
        .plan_offer(offered, adapter_limits())
        .map(|(descriptor, _)| (descriptor.required_features, descriptor.required_limits))
}

#[test]
fn texture_compression_request_bits_for_every_offer_and_option() {
    for (offer, offered) in offers() {
        for compressed_textures in [false, true] {
            let portable = DeviceRecipe {
                profile: DeviceProfile::Portable,
                compressed_textures,
                ..Default::default()
            };
            let (features, limits) = plan(&portable, offered).expect("portable plan");
            let compression = if compressed_textures {
                offered & PORTABLE_TEXTURE_COMPRESSION
            } else {
                F::empty()
            };
            assert_eq!(
                features,
                BASE | compression,
                "portable {offer}, option {compressed_textures}"
            );
            assert_eq!(limits, wgpu::Limits::default(), "portable limits unchanged");

            let native = DeviceRecipe {
                compressed_textures,
                ..Default::default()
            };
            let (features, limits) = plan(&native, offered).expect("native plan");
            assert_eq!(
                features,
                BASE | (offered & DeviceContext::CONTENT_FEATURES),
                "native {offer} ignores the option"
            );
            assert_eq!(limits, adapter_limits(), "native limits unchanged");
        }
    }
}

/// A page asks for all the images and buffers that its browser gives a stage, and for nothing else past
/// WebGPU's defaults. Where the browser has only those, it is a portable request.
#[test]
fn a_page_keeps_all_four_portable_ceilings_on_oversized_adapters() {
    let least = wgpu::Limits::default();
    let planned = |offered: &wgpu::Limits| {
        let recipe = DeviceRecipe {
            profile: DeviceProfile::Page,
            ..Default::default()
        };
        let (descriptor, _) = recipe.plan_offer(ALWAYS, offered.clone()).expect("a page");
        assert_eq!(descriptor.required_features, BASE);
        descriptor.required_limits
    };
    assert_eq!(planned(&least), least);
    // Chrome 143 on an M3 Max.
    let chrome = wgpu::Limits {
        max_sampled_textures_per_shader_stage: 48,
        max_storage_buffers_per_shader_stage: 10,
        ..least.clone()
    };
    let larger = wgpu::Limits {
        max_texture_dimension_2d: 16_384,
        ..chrome.clone()
    };
    assert_eq!(planned(&larger), least);
}

#[test]
fn texture_compression_restrictions_apply_after_the_offer() {
    let both = offers()[3].1;
    let opted = |restriction: &DeviceRestriction| {
        plan(
            &DeviceRecipe {
                profile: DeviceProfile::Portable,
                compressed_textures: true,
                restriction: Some(restriction),
                ..Default::default()
            },
            both,
        )
    };
    // Feature removal takes one family away, whatever the adapter offers.
    for (removed, kept) in [
        (F::TEXTURE_COMPRESSION_ASTC, F::TEXTURE_COMPRESSION_BC),
        (F::TEXTURE_COMPRESSION_BC, F::TEXTURE_COMPRESSION_ASTC),
        (PORTABLE_TEXTURE_COMPRESSION, F::empty()),
    ] {
        let (features, limits) = opted(&DeviceRestriction {
            remove_features: removed,
            ..Default::default()
        })
        .expect("removal");
        assert_eq!(features, BASE | kept);
        assert_eq!(limits, wgpu::Limits::default());
    }
    // A narrower exact feature set is enabled exactly.
    let (features, _) = opted(&DeviceRestriction {
        features: Some(F::TEXTURE_COMPRESSION_BC | F::TIMESTAMP_QUERY),
        ..Default::default()
    })
    .expect("narrower set");
    assert_eq!(features, F::TEXTURE_COMPRESSION_BC | F::TIMESTAMP_QUERY);
    // Removing a family the adapter did not offer opens normally with the rest.
    let (features, _) = plan(
        &DeviceRecipe {
            profile: DeviceProfile::Portable,
            compressed_textures: true,
            restriction: Some(&DeviceRestriction {
                remove_features: F::TEXTURE_COMPRESSION_ASTC,
                ..Default::default()
            }),
            ..Default::default()
        },
        offers()[2].1,
    )
    .expect("empty intersection");
    assert_eq!(features, BASE | F::TEXTURE_COMPRESSION_BC);
    // Without the option a compressed family is outside the portable profile.
    let refused = plan(
        &DeviceRecipe {
            profile: DeviceProfile::Portable,
            restriction: Some(&DeviceRestriction {
                features: Some(F::TEXTURE_COMPRESSION_ASTC),
                ..Default::default()
            }),
            ..Default::default()
        },
        both,
    );
    assert!(matches!(
        refused,
        Err(HardwareLaunchError::InvalidRestriction)
    ));
    // Sliced 3D BC and unrelated features stay native only.
    let (features, _) = opted(&DeviceRestriction::default()).expect("plain");
    assert!(!features.intersects(
        F::TEXTURE_COMPRESSION_BC_SLICED_3D | F::TEXTURE_COMPRESSION_ASTC_HDR | F::SHADER_F16
    ));
}

#[test]
fn loss_closes_product_borrows_before_the_replacement_arrives() {
    use crate::device::DevicePool;

    let old = DevicePool::new(64);
    let sibling = DevicePool::new(64);
    let key = old.generation().clone();
    let watch = super::DeviceWatch::for_generation(7, &key);
    let independent = super::DeviceWatch::for_generation(7, sibling.generation());
    let lease = old.publish(42_u32, 4);
    let borrowed = lease.get(&key).expect("live");
    let snapshot = old.recent::<u32>();
    assert!(!watch.is_lost());

    watch.clone().retire();
    assert!(watch.is_lost());
    assert!(!independent.is_lost());
    assert_eq!(lease.get(&key), None);
    assert_eq!(snapshot[0].get(old.generation()), None);
    assert!(old.recent::<u32>().is_empty());
    assert_eq!(old.publish(43_u32, 4).get(&key), None);
    assert_eq!(old.retained_bytes(), 4);
    assert_eq!(*borrowed, 42);

    old.retire();
    assert_eq!(old.retained_bytes(), 0);
    assert_eq!(*borrowed, 42);
    sibling.retire();
    assert!(independent.is_lost());
}
