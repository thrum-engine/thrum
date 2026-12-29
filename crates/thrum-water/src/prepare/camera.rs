//! A camera's water images and bindings. World simulation, terrain and
//! wave resources remain live through every camera exchange.

use super::{BoundPattern, Glass, History, Mirrors, WaterWorldState, optics};
use std::{mem::swap, sync::Arc};

/// Mirror filtering and lens coverage depend on the eye. A clock,
/// mailbox, reservoir or wave stock must never be copied here.
struct Optics {
    group: wgpu::BindGroup,
    film_group: Option<wgpu::BindGroup>,
    pattern: Option<BoundPattern>,
    mirrors: Option<Mirrors>,
    visibility: Option<optics::mirror::visibility::Visibility>,
    history: Option<History>,
    writer: Option<wgpu::BindGroup>,
    glass: Option<Glass>,
}

#[derive(Default)]
pub(crate) struct Images {
    epoch: Option<Arc<()>>,
    optics: Option<Box<Optics>>,
}

impl Images {
    pub(crate) fn exchange(&mut self, world: &mut WaterWorldState) -> bool {
        let fresh = self
            .epoch
            .as_ref()
            .is_none_or(|epoch| !Arc::ptr_eq(epoch, &world.view_epoch));
        if fresh {
            self.epoch = Some(Arc::clone(&world.view_epoch));
            self.optics = Optics::fork(world).map(Box::new);
        }
        if let Some(optics) = &mut self.optics {
            optics.exchange(world);
        }
        fresh
    }
}

impl Optics {
    fn fork(world: &WaterWorldState) -> Option<Self> {
        let mut surface = world.surface_bindings.clone()?;
        let mut film = world.film_mirror_bindings.clone();
        let mirrors = world.mirrors.as_ref().map(Mirrors::fork);
        if let Some(mirrors) = &mirrors {
            surface.replace(mirrors.entries());
            if let Some(fields) = &mut film {
                fields.replace(mirrors.entries());
            }
        }
        let history = world
            .lens_history
            .as_ref()
            .map(|original| original.resize([1; 2])(&surface.device));
        let writer = history.as_ref().map(|h| {
            world.lens_cut.as_ref().expect("lens cut").resize_writer()(&surface.device, h)
        });
        let glass = world
            .glass
            .as_ref()
            .zip(history.as_ref())
            .map(|(glass, h)| glass.fork(&surface.device, h));
        if let Some(h) = &history {
            surface.replace(h.entries());
        }
        let visibility = world
            .mirror_visibility
            .as_ref()
            .map(|v| v.fork(&surface.device));
        Some(Self {
            group: surface.bind("camera water field"),
            film_group: film
                .as_ref()
                .map(|fields| fields.bind("camera standing film field")),
            mirrors,
            visibility,
            history,
            writer,
            glass,
            pattern: None,
        })
    }

    fn exchange(&mut self, world: &mut WaterWorldState) {
        swap(&mut self.group, &mut world.group);
        swap(&mut self.film_group, &mut world.film_group);
        swap(&mut self.mirrors, &mut world.mirrors);
        swap(&mut self.visibility, &mut world.mirror_visibility);
        swap(&mut self.history, &mut world.lens_history);
        swap(&mut self.glass, &mut world.glass);
        if let Some(pattern) = &mut world.pattern {
            swap(&mut self.pattern, &mut pattern.bound);
        }
        if let Some(writer) = &mut self.writer {
            world
                .lens_cut
                .as_mut()
                .expect("camera lens cut")
                .exchange_writer(writer);
        }
    }
}
