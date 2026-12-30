use super::{MeshId, RowMaterials};

#[test]
fn replacing_visuals_retains_each_committed_hit_tint_with_shared_images() {
    let (device, _queue) = thrum_test_support::device_without_gpu();
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &crate::binding::scene_material_entries(),
    });
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    let fresh = || RowMaterials {
        table: device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: crate::abi::MATERIAL_BYTES as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        }),
        sampler: device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        }),
        defaults: vec![view.clone(); 4],
        declared: vec![true; 3],
        committed: Vec::new(),
        pending: Vec::new(),
        serial: None,
        switching: false,
    };
    let mut previous = fresh();
    let tints = [Some([0.25, 0.5, 0.25]), None, Some([0.5, 0.75, 1.0])];
    let views = vec![Some(view.clone()); 3];
    // Upload while the mean colours are still being prepared. The first
    // switch is discarded, then retried with the same publication.
    previous.stage(1, &views, None, &device, &layout);
    previous.submitted();
    for _ in 0..2 {
        previous.switching = true;
        previous.stage(1, &views, Some(&tints), &device, &layout);
        for (row, want) in tints.into_iter().enumerate() {
            assert_eq!(
                previous.base_colour_mean(MeshId::selected(row).unwrap()),
                want
            );
        }
    }
    previous.submitted();
    let mut next = fresh();
    next.inherit(&previous, &device, &layout);
    for (row, want) in tints.into_iter().enumerate() {
        let id = MeshId::selected(row).unwrap();
        assert_eq!(previous.base_colour_mean(id), want);
        assert_eq!(next.base_colour_mean(id), want);
    }
    assert_eq!(
        next.committed[0].as_ref().unwrap().group,
        next.committed[2].as_ref().unwrap().group
    );
    assert_ne!(
        next.committed[0].as_ref().unwrap().group,
        previous.committed[0].as_ref().unwrap().group
    );

    // With no new means, retain each row's own tint. An explicit empty
    // entry in a new table removes the old tint, even on the same image.
    next.switching = true;
    next.stage(2, &views, None, &device, &layout);
    next.submitted();
    let changed = [None, tints[2], None];
    next.stage(3, &views, Some(&changed), &device, &layout);
    for (row, want) in tints.into_iter().enumerate() {
        assert_eq!(next.base_colour_mean(MeshId::selected(row).unwrap()), want);
    }
    next.switching = true;
    next.stage(3, &views, Some(&changed), &device, &layout);
    next.submitted();
    for (row, want) in changed.into_iter().enumerate() {
        assert_eq!(next.base_colour_mean(MeshId::selected(row).unwrap()), want);
    }
}
