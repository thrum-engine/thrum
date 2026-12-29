//! The two in-flight images must never alias. Within either image, all attachments for one
//! pane are consumed before the next pane starts. A detached replacement, a capture and
//! another world each build their own ring so they can be submitted independently.

use crate::device::DeviceGeneration;

/// Frames whose GPU work may overlap.
pub(crate) const IN_FLIGHT: usize = 2;

type Descriptor = wgpu::TextureDescriptor<'static>;
type Textures = Vec<Option<wgpu::Texture>>;

/// Exact descriptors *after* graph lifetime analysis, including usage, sRGB view permission,
/// sample count and transient storage. Equal sizes alone do not authorize reuse.
#[derive(PartialEq, Eq)]
struct ViewGraphVariant(Vec<Option<Descriptor>>);

/// One ordered series of panes. Access is exclusive during preparation.
pub(crate) struct ViewGraphSlot {
    device: DeviceGeneration,
    variants: Vec<(ViewGraphVariant, Textures)>,
    day_depths: Vec<(Descriptor, wgpu::Texture)>,
}

impl ViewGraphSlot {
    pub(crate) fn ring(device: &DeviceGeneration) -> [Self; IN_FLIGHT] {
        std::array::from_fn(|_| Self {
            device: device.clone(),
            variants: Vec::new(),
            day_depths: Vec::new(),
        })
    }

    pub(crate) fn belongs_to(&self, device: &DeviceGeneration) -> bool {
        self.device == *device
    }

    pub(crate) fn day_depth(
        &mut self,
        device: &wgpu::Device,
        descriptor: Descriptor,
    ) -> wgpu::Texture {
        if let Some((_, depth)) = self.day_depths.iter().find(|(key, _)| *key == descriptor) {
            return depth.clone();
        }
        let depth = device.create_texture(&descriptor);
        self.day_depths.push((descriptor, depth.clone()));
        depth
    }

    pub(super) fn allocate(device: &wgpu::Device, descriptors: &[Option<Descriptor>]) -> Textures {
        descriptors
            .iter()
            .map(|descriptor| descriptor.as_ref().map(|desc| device.create_texture(desc)))
            .collect()
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        descriptors: Vec<Option<Descriptor>>,
    ) -> Textures {
        let variant = ViewGraphVariant(descriptors);
        if let Some((_, physical)) = self.variants.iter().find(|(key, _)| *key == variant) {
            return physical.clone();
        }
        let slots = Self::allocate(device, &variant.0);
        self.variants.push((variant, slots.clone()));
        slots
    }
}
