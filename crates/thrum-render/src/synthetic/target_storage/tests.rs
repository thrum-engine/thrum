use super::*;
use crate::{
    capabilities::DeviceContext,
    synthetic::{CaptureSource, PreparedSynthetic, SyntheticScene},
};

#[test]
fn metal_recipe_replacement_retains_old_target_and_exact_channels() {
    pollster::block_on(async {
        let Some(crate::test_device::Opened {
            gpu, device, queue, ..
        }) = crate::test_device::open(
            "metal_recipe_replacement_retains_old_target_and_exact_channels",
            Some(wgpu::Backend::Metal),
            crate::capabilities::DeviceProfile::Portable,
            &crate::synthetic::tests::support::NO_FEATURES,
        )
        else {
            return;
        };
        let adapter = gpu.adapter;
        let capabilities = DeviceContext::capture(&adapter, &device, 41);
        assert_eq!(capabilities.unified_memory(), Some(true));
        assert_eq!(
            capabilities.registry_digest(),
            capabilities.clone().registry_digest()
        );
        let unknown = DeviceContext::capture_device(&device, 41);
        assert!(unknown.with_recipe_override("apple-tile").is_err());
        let scene = SyntheticScene::grid(1).unwrap();
        for source in [CaptureSource::Sdr, CaptureSource::SceneLinear] {
            let portable = capabilities
                .clone()
                .with_recipe_override("portable")
                .unwrap();
            let apple = DeviceContext::capture(&adapter, &device, 42)
                .with_recipe_override("apple-tile")
                .unwrap();
            let old = PreparedSynthetic::prepare_with_capabilities(
                &portable,
                &queue,
                &scene,
                crate::synthetic::FrameLighting::Diagnostic(
                    crate::synthetic::SyntheticLight::default(),
                ),
                1.0,
            )
            .await
            .unwrap();
            let new = PreparedSynthetic::prepare_with_capabilities(
                &apple,
                &queue,
                &scene,
                crate::synthetic::FrameLighting::Diagnostic(
                    crate::synthetic::SyntheticLight::default(),
                ),
                1.0,
            )
            .await
            .unwrap();
            let old_target =
                OffscreenTarget::with_capture_source(&device, &old, 65, 33, source).unwrap();
            let new_target =
                OffscreenTarget::with_capture_source(&device, &new, 65, 33, source).unwrap();
            assert!(
                new_target.day_depth.is_none(),
                "no stored override-only twin without stars"
            );
            let old_depth = old_target
                .textures
                .texture(&old_target.plan.ids.depth)
                .unwrap();
            let new_depth = new_target
                .textures
                .texture(&new_target.plan.ids.depth)
                .unwrap();
            assert_eq!(
                crate::test_device::metal_storage_mode(old_depth),
                Some("Private")
            );
            assert_eq!(
                crate::test_device::metal_storage_mode(new_depth),
                Some("Memoryless")
            );
            let (old_count, old_bytes) = old_target.texture_allocation();
            let (new_count, new_bytes) = new_target.texture_allocation();
            println!(
                "driver-resident bytes with both complete generations and shared/unique resources={:?}",
                capabilities.resident_device_bytes()
            );
            assert_eq!(old_count, new_count);
            assert_eq!(
                old_bytes, new_bytes,
                "nominal texture footprint counts memoryless allocations too"
            );
            println!(
                "source={source:?} old={old_count}/{old_bytes} new={new_count}/{new_bytes} retained overlap textures={} nominal_bytes={} fallback_only_bytes=0",
                old_count + new_count,
                old_bytes + new_bytes
            );
            let mut pixels = Vec::new();
            for (prepared, target, generation) in [(&old, &old_target, 41), (&new, &new_target, 42)]
            {
                let mut readback = target.readback(&device);
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                prepared
                    .encode_with_readback(&mut encoder, generation, target, None, &mut readback)
                    .unwrap();
                queue.submit([encoder.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                pixels.push(readback.try_collect(generation).unwrap().unwrap());
            }
            assert_eq!(pixels[0], pixels[1], "same-target raw channels are exact");
        }
    });
}

#[test]
fn four_panes_have_two_distinct_flights_of_scratch() {
    pollster::block_on(async {
        let Some(crate::test_device::Opened {
            gpu, device, queue, ..
        }) = crate::test_device::open(
            "four panes",
            Some(wgpu::Backend::Metal),
            crate::capabilities::DeviceProfile::Portable,
            &crate::synthetic::tests::support::NO_FEATURES,
        )
        else {
            return;
        };
        let capabilities = DeviceContext::capture(&gpu.adapter, &device, 1)
            .with_recipe_override("apple-tile")
            .unwrap();
        let scene = SyntheticScene::grid(1).unwrap();
        let prepared =
            PreparedSynthetic::prepare_with_capabilities(
                &capabilities,
                &queue,
                &scene,
                crate::synthetic::FrameLighting::Diagnostic(
                    crate::synthetic::SyntheticLight::default(),
                ),
                1.0,
            )
            .await
            .unwrap();
        let mut held = crate::memory::MemoryTally::default();
        let mut ids = Vec::new();
        let mut ring = crate::graph::ViewGraphSlot::ring(capabilities.key());
        let mut retained = Vec::new();
        let mut expected = Vec::new();
        for pane in 0..4 {
            for (slot, flight) in ring.iter_mut().enumerate() {
                let inputs = prepared.target_inputs();
                let compiled = inputs
                    .compile_graph(320, 180, CaptureSource::Sdr, None)
                    .unwrap();
                let target = OffscreenTarget::from_compiled_graph_with_observation(
                    &device,
                    &inputs,
                    [320, 180],
                    compiled,
                    crate::synthetic::ForwardObservationSelection::default(),
                    Some(flight),
                )
                .unwrap();
                let depth = target.textures.texture(&target.plan.ids.depth).unwrap();
                assert_eq!(
                    crate::test_device::metal_storage_mode(depth),
                    Some("Memoryless")
                );
                let allocated: Vec<_> = target.textures.allocated().cloned().collect();
                if pane == 0 {
                    expected.push(allocated);
                } else {
                    assert_eq!(allocated, expected[slot]);
                }
                for texture in target.textures.allocated() {
                    held.texture("graph", texture);
                }
                let output = target.textures.texture(&target.plan.ids.output).unwrap();
                if !ids.contains(output) {
                    ids.push(output.clone());
                }
                retained.push(target);
            }
        }
        let bytes = held.finish("four panes", None).bytes();
        eprintln!(
            "four 320x180 panes retained {bytes} backed transient bytes, {} output textures",
            ids.len()
        );
        assert_eq!(ids.len(), 2);
        for a in &expected[0] {
            assert!(!expected[1].contains(a));
        }
        let mut full = crate::memory::MemoryTally::default();
        for _ in 0..2 {
            let target = OffscreenTarget::new(&device, &prepared, 640, 360).unwrap();
            for texture in target.textures.allocated() {
                full.texture("graph", texture);
            }
        }
        let full_bytes = full.finish("one pane", None).bytes();
        eprintln!("one full window retained {full_bytes} backed transient bytes");
        assert!(2 * bytes <= full_bytes);
        let inputs = prepared.target_inputs();
        let compiled = inputs
            .compile_graph(321, 180, CaptureSource::Sdr, None)
            .unwrap();
        let odd = OffscreenTarget::from_compiled_graph_with_observation(
            &device,
            &inputs,
            [321, 180],
            compiled,
            crate::synthetic::ForwardObservationSelection::default(),
            Some(&mut ring[0]),
        )
        .unwrap();
        assert!(!ids.contains(odd.textures.texture(&odd.plan.ids.output).unwrap()));
        assert!(
            retained[0]
                .textures
                .texture(&retained[2].plan.ids.output)
                .is_none()
        );
    });
}
