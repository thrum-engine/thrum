//! A reusable snapshot of the field layout, resources and dynamic binding slots.
use thrum_render::runtime::PipelineDevice;

#[derive(Clone)]
pub(super) struct Bindings {
    pub(super) device: PipelineDevice,
    layout: wgpu::BindGroupLayout,
    field: Vec<(u32, Binding)>,
}

#[derive(Clone)]
enum Binding {
    Buffer(wgpu::Buffer, u64, Option<wgpu::BufferSize>),
    Texture(wgpu::TextureView),
    Sampler(wgpu::Sampler),
}

impl Binding {
    fn new(resource: &wgpu::BindingResource<'_>) -> Self {
        match resource {
            wgpu::BindingResource::Buffer(buffer) => {
                Self::Buffer(buffer.buffer.clone(), buffer.offset, buffer.size)
            }
            wgpu::BindingResource::TextureView(view) => Self::Texture((*view).clone()),
            wgpu::BindingResource::Sampler(sampler) => Self::Sampler((*sampler).clone()),
            _ => unreachable!("water field uses single buffers, texture views and samplers"),
        }
    }

    fn resource(&self) -> wgpu::BindingResource<'_> {
        match self {
            Self::Buffer(buffer, offset, size) => {
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: *offset,
                    size: *size,
                })
            }
            Self::Texture(view) => wgpu::BindingResource::TextureView(view),
            Self::Sampler(sampler) => wgpu::BindingResource::Sampler(sampler),
        }
    }
}

impl Bindings {
    pub(super) fn new(
        device: &PipelineDevice,
        layout: &wgpu::BindGroupLayout,
        entries: &[wgpu::BindGroupEntry<'_>],
    ) -> Self {
        Self {
            device: device.clone(),
            layout: layout.clone(),
            field: entries
                .iter()
                .map(|entry| (entry.binding, Binding::new(&entry.resource)))
                .collect(),
        }
    }

    pub(super) fn replace<'a>(
        &mut self,
        replacements: impl IntoIterator<Item = wgpu::BindGroupEntry<'a>>,
    ) {
        for entry in replacements {
            let resource = self
                .field
                .iter_mut()
                .find(|(slot, _)| *slot == entry.binding)
                .expect("same water layout");
            resource.1 = Binding::new(&entry.resource);
        }
    }

    pub(super) fn bind(&self, label: &str) -> wgpu::BindGroup {
        let entries = self
            .field
            .iter()
            .map(|(binding, resource)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: resource.resource(),
            })
            .collect::<Vec<_>>();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.layout,
            entries: &entries,
        })
    }
}
