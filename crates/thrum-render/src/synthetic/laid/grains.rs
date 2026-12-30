//! Per-device material textures and the material group that binds them.
use super::{GRAINS, PicturePair, Pictures, SIDE};
use crate::{device::PipelineDevice, features::programs::Shader};
use wgpu::util::DeviceExt;

/// The grains on a device, and the pictures shown beside them.
pub(in crate::synthetic) struct Grains {
    pictures: Pictures,
    /// What the material group binds where nothing was made.
    plain: Vec<wgpu::TextureView>,
    sampler: wgpu::Sampler,
    /// The leans and the tones.
    made: Option<[wgpu::TextureView; 2]>,
    brought: Option<PicturePair>,
    shown: u64,
}

impl Grains {
    pub(in crate::synthetic) fn new(
        device: &wgpu::Device,
        pictures: Pictures,
        plain: Vec<wgpu::TextureView>,
    ) -> Self {
        Self {
            pictures,
            plain,
            sampler: sampler(device),
            made: None,
            brought: None,
            shown: 0,
        }
    }

    /// Make what a row of the table asks for and is not here. It is true when there is something new to
    /// bind.
    pub(in crate::synthetic) fn follow(
        &mut self,
        device: &PipelineDevice,
        queue: &wgpu::Queue,
        needs_grains: bool,
    ) -> bool {
        let mut new = false;
        if let Some((asked, maker)) = self.pictures.newer(self.shown) {
            self.brought = Some(maker.make(device, queue));
            self.shown = asked;
            new = true;
        }
        if self.made.is_none() && needs_grains {
            let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("laid grains"),
            });
            self.made = Some(make(device, queue, encoder));
            new = true;
        }
        new
    }

    /// The material group of a scene that surfaces made by rule may lie in.
    pub(in crate::synthetic) fn group(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        table: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let brought = |side: usize| self.brought.as_ref().map(|views| &views[side]);
        let made = |side: usize| self.made.as_ref().map(|views| &views[side]);
        let views = [
            brought(0).unwrap_or(&self.plain[0]),
            made(0).unwrap_or(&self.plain[1]),
            made(1).unwrap_or(&self.plain[2]),
            brought(1).unwrap_or(&self.plain[3]),
        ];
        crate::binding::scene_material_group(
            device,
            layout,
            table,
            views,
            &self.sampler,
            self.plain.get(4),
        )
    }
}

/// The sampler of a scene with something laid in it.
fn sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("laid surfaces"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        // A long wall is seen along itself.
        anisotropy_clamp: 8,
        ..Default::default()
    })
}

fn view(texture: &wgpu::Texture, layer: u32, mip: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        base_mip_level: mip,
        mip_level_count: Some(1),
        base_array_layer: layer,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

/// Make every grain with its smaller copies, and send the work.
fn make(
    device: &PipelineDevice,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
) -> [wgpu::TextureView; 2] {
    let layers = u32::try_from(GRAINS.len()).expect("a few grains");
    let mips = SIDE.ilog2() + 1;
    let [leans, tones] = ["laid leans", "laid tones"].map(|label| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: layers,
            },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        })
    });
    let program = |label, shader: Shader, entry| {
        let module = shader.compile(device, label);
        device.compute(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        })
    };
    let raise = program("laid grain heights", Shader::LaidGrain, "raise");
    let lean = program("laid grain leans", Shader::LaidGrain, "lean");
    let halve = program("laid grain halving", Shader::LaidGrainHalving, "halve");
    let raised = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("laid grain heights"),
        size: u64::from(SIDE) * u64::from(SIDE) * 16,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("laid grains"),
        timestamp_writes: None,
    });
    for layer in 0..layers {
        let which = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("laid grain"),
            contents: bytemuck::bytes_of(&[layer, 0, 0, 0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let (tone, slope) = (view(&tones, layer, 0), view(&leans, layer, 0));
        for (program, bindings) in [(&raise, &[0_u32, 3][..]), (&lean, &[0, 1, 2, 3])] {
            let resource = |binding: u32| match binding {
                0 => which.as_entire_binding(),
                1 => wgpu::BindingResource::TextureView(&tone),
                2 => wgpu::BindingResource::TextureView(&slope),
                _ => raised.as_entire_binding(),
            };
            let entries: Vec<_> = bindings
                .iter()
                .map(|&binding| wgpu::BindGroupEntry {
                    binding,
                    resource: resource(binding),
                })
                .collect();
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("laid grain"),
                layout: &program.get_bind_group_layout(0),
                entries: &entries,
            });
            pass.set_pipeline(program);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(SIDE / 8, SIDE / 8, 1);
        }
        pass.set_pipeline(&halve);
        for mip in 1..mips {
            let views = [
                view(&tones, layer, mip - 1),
                view(&leans, layer, mip - 1),
                view(&tones, layer, mip),
                view(&leans, layer, mip),
            ];
            let entries: Vec<_> = (0..)
                .zip(&views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("laid grain halving"),
                layout: &halve.get_bind_group_layout(0),
                entries: &entries,
            });
            pass.set_bind_group(0, &group, &[]);
            let groups = (SIDE >> mip).div_ceil(8);
            pass.dispatch_workgroups(groups, groups, 1);
        }
    }
    drop(pass);
    let _submitted = device.initialize(queue, [encoder.finish()]);
    [leans, tones].map(|texture| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    struct Allowed(Arc<AtomicBool>);
    impl crate::runtime::SubmissionLease for Allowed {
        fn permits_frame(&self) -> bool {
            self.0.load(Ordering::Acquire)
        }
        fn with_entry(&self, record: &mut dyn FnMut(&dyn Fn() -> bool)) {
            if self.permits_frame() {
                record(&|| self.permits_frame());
            }
        }
    }

    #[test]
    fn first_grain_upload_respects_the_host_lease() {
        let Some(gpu) = thrum_test_support::gpu("grain setup lease", Some(wgpu::Backend::Metal))
        else {
            return;
        };
        let (device, queue) = pollster::block_on(crate::test_device::portable(&gpu, None));
        let grant = Arc::new(AtomicBool::new(true));
        let permissions = Allowed(Arc::clone(&grant));
        let capabilities = crate::capabilities::DeviceContext::capture(&gpu.adapter, &device, 1)
            .with_submission_lease(permissions);
        let gate = capabilities.site().setup();
        grant.store(false, Ordering::Release);
        assert!(!gate.permitted());
        let mark = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("grain encoder completion"),
            size: 4,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Distinguish submitting the texture encoder itself from wgpu's
        // independent staging writes, which can finish as a buffer is mapped.
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let (send, done) = std::sync::mpsc::channel();
        encoder.clear_buffer(&mark, 0, None);
        encoder.map_buffer_on_submit(&mark, wgpu::MapMode::Read, .., move |result| {
            send.send(result).unwrap();
        });
        let pictures = super::make(capabilities.site(), &queue, encoder);
        assert!(!gate.resume(&queue));
        let retire = || {
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(crate::device::GPU_WAIT),
                })
                .unwrap()
        };
        retire();
        assert!(
            matches!(done.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "the first material reached the queue after its lease was revoked"
        );
        grant.store(true, Ordering::Release);
        assert!(gate.resume(&queue));
        retire();
        done.try_recv().expect("resumed preparation").unwrap();
        mark.unmap();
        drop(pictures);
    }
}
