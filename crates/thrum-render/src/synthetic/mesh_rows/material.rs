//! Device-local material groups for the same publication the row route draws.

use super::{MeshRows, live::LiveRows};
use crate::synthetic::mesh_arena::MeshId;

pub(in crate::synthetic) enum RowMaterial<'a> {
    Loading,
    Default,
    Bound(&'a wgpu::BindGroup),
}

#[derive(Clone)]
struct Binding {
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    mean_rgb: Option<[f32; 3]>,
}

pub(in crate::synthetic) struct RowMaterials {
    declared: Vec<bool>,
    table: wgpu::Buffer,
    defaults: Vec<wgpu::TextureView>,
    sampler: wgpu::Sampler,
    committed: Vec<Option<Binding>>,
    pending: Vec<Option<Binding>>,
    serial: Option<u64>,
    switching: bool,
}

impl RowMaterials {
    pub(in crate::synthetic) fn new(
        device: &wgpu::Device,
        reader: &MeshRows,
        table: wgpu::Buffer,
        defaults: Vec<wgpu::TextureView>,
    ) -> Option<Self> {
        let declared = reader.base_colour_rows();
        if !declared.contains(&true) {
            return None;
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cooked row base colour"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Some(Self {
            declared,
            table,
            defaults,
            sampler,
            committed: Vec::new(),
            pending: Vec::new(),
            serial: None,
            switching: false,
        })
    }

    pub(in crate::synthetic) fn import_count(&self) -> usize {
        self.declared.iter().filter(|bound| **bound).count()
    }

    pub(super) fn record(
        &mut self,
        rows: &LiveRows,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) {
        self.switching = rows.switching();
        let Some(state) = rows.reader().state() else {
            return;
        };
        // A visual candidate may have inherited the old bindings before residency
        // retired its set. Only the reader's committed publication can make them
        // drawable. An offered switch below can still draw its pending views.
        if state.identity.is_none() {
            self.committed.clear();
        }
        let publication = state.pending.as_ref().and_then(|p| {
            p.base_colours
                .as_ref()
                .map(|views| (p.serial, views, p.base_colour_means.as_deref()))
        });
        let Some((serial, views, means)) = publication else {
            self.pending.clear();
            self.serial = None;
            return;
        };
        self.stage(serial, views, means, device, layout);
    }

    fn stage(
        &mut self,
        serial: u64,
        views: &[Option<wgpu::TextureView>],
        means: Option<&[Option<[f32; 3]>]>,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) {
        if self.serial != Some(serial) {
            self.pending.clear();
            for view in views {
                let binding = view.as_ref().map(|view| {
                    self.committed
                        .iter()
                        .chain(&self.pending)
                        .flatten()
                        .find(|bound| bound.view == *view)
                        .cloned()
                        .unwrap_or_else(|| self.bind(device, layout, view))
                });
                self.pending.push(binding);
            }
            self.serial = Some(serial);
        }
        // The views can arrive before their means. Sample the tints on
        // the offered switch, even when the groups are already prepared.
        if self.switching {
            for (index, binding) in self.pending.iter_mut().enumerate() {
                let Some(bound) = binding else { continue };
                bound.mean_rgb = match means {
                    Some(rows) => rows.get(index).copied().flatten(),
                    // No new table. Only this row's own unchanged view
                    // can keep its tint. Shared groups carry no authority.
                    None => self
                        .committed
                        .get(index)
                        .and_then(Option::as_ref)
                        .filter(|old| old.view == bound.view)
                        .and_then(|old| old.mean_rgb),
                };
            }
        }
    }

    pub(super) fn inherit(
        &mut self,
        previous: &Self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) {
        // The layout and table belong to this visual preparation, even on the same device.
        self.committed.clear();
        for binding in &previous.committed {
            let rebuilt = binding.as_ref().map(|binding| {
                // Reuse a group per texture, but inherit the tint of this
                // particular material. Rows sharing a texture can differ.
                let mut rebuilt = self
                    .committed
                    .iter()
                    .flatten()
                    .find(|bound| bound.view == binding.view)
                    .cloned()
                    .unwrap_or_else(|| self.bind(device, layout, &binding.view));
                rebuilt.mean_rgb = binding.mean_rgb;
                rebuilt
            });
            self.committed.push(rebuilt);
        }
    }

    pub(super) fn submitted(&mut self) {
        if self.switching {
            std::mem::swap(&mut self.committed, &mut self.pending);
            // Submitted command buffers retain their bindings through completion.
            self.pending.clear();
            self.serial = None;
            self.switching = false;
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        view: &wgpu::TextureView,
    ) -> Binding {
        Binding {
            view: view.clone(),
            group: crate::binding::scene_material_group(
                device,
                layout,
                &self.table,
                [
                    view,
                    &self.defaults[1],
                    &self.defaults[2],
                    &self.defaults[3],
                ],
                &self.sampler,
                self.defaults.get(4),
            ),
            mean_rgb: None,
        }
    }

    pub(in crate::synthetic) fn base_colour_mean(&self, mesh: MeshId) -> Option<[f32; 3]> {
        let row = mesh.row().checked_sub(2)? as usize;
        if self.declared.get(row) != Some(&true) {
            return None;
        }
        let rows = if self.switching {
            &self.pending
        } else {
            &self.committed
        };
        rows.get(row)?.as_ref()?.mean_rgb
    }

    /// Select the group, or hide a bound row that is not resident on this device.
    pub(in crate::synthetic) fn select(&self, mesh: MeshId) -> RowMaterial<'_> {
        let Some(row) = mesh
            .row()
            .checked_sub(2)
            .map(|row| row as usize)
            .filter(|&row| self.declared.get(row) == Some(&true))
        else {
            return RowMaterial::Default;
        };
        let rows = if self.switching {
            &self.pending
        } else {
            &self.committed
        };
        rows.get(row)
            .and_then(Option::as_ref)
            .map_or(RowMaterial::Loading, |binding| {
                RowMaterial::Bound(&binding.group)
            })
    }
}

#[cfg(test)]
mod tests;
