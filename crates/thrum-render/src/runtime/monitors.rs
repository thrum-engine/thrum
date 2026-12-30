//! One visible in-world camera takes a turn ahead of the local players.
//! Leave the primary mounted after every exit, even a refused submission.

use super::{
    FrameError, FrameWorld, MonitorViews, RenderView, RenderWorld, SceneSource, ViewDiscontinuity,
};
use crate::{graph::ViewGraphSlot, monitor::Monitor};

impl RenderView {
    pub(super) fn mount_monitor(&self, frame: &mut super::SceneFrame) -> Result<(), FrameError> {
        if let Some((_, camera)) = self.monitor {
            frame.view.mount(camera)?;
        }
        Ok(())
    }
}

impl MonitorViews {
    fn retire(&mut self, slot: usize, generation: &crate::device::DeviceGeneration) {
        if self.parked[slot].take().is_some() {
            // The ring must never turn a long sequence of resolutions into
            // an unbounded allocation cache. Live eyes keep their leases.
            self.ring = ViewGraphSlot::ring(generation);
        }
        self.order.forget(slot);
    }
}

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Last completed submission for a named camera slot, for frame reports.
    #[must_use]
    pub fn camera_view(&self, slot: usize) -> Option<&RenderView> {
        Some(&self.monitors.as_ref()?.parked.get(slot)?.as_ref()?.view)
    }

    pub(super) fn with_monitor(
        &mut self,
        alpha: f32,
        economy: u8,
        draw: impl FnOnce(&mut Self) -> Result<bool, FrameError>,
    ) -> Result<bool, FrameError> {
        if !self.prepared.has_monitors() {
            return Ok(false);
        }
        let requests =
            self.source
                .monitors(self.world.source(), alpha, self.active.render_extent)?;
        let key = self.prepared.capabilities().key();
        let mut bank = self.monitors.take().unwrap_or_else(|| {
            Box::new(MonitorViews {
                order: crate::monitor::Rotation::default(),
                parked: std::array::from_fn(|_| None),
                ring: ViewGraphSlot::ring(key),
                visible: false,
            })
        });
        bank.visible = false;
        for (slot, request) in requests.slots.iter().enumerate() {
            let previous = bank.parked[slot].as_ref().and_then(|eye| eye.view.monitor);
            if let Some(camera) = request {
                bank.visible |= camera.visible;
                if previous.is_some_and(|(_, old)| {
                    old.camera != camera.camera
                        || old.seat != camera.seat
                        || old.extent != camera.extent
                        || old.temporal() != camera.temporal()
                }) {
                    bank.retire(slot, key);
                }
            } else if previous.is_some() {
                bank.retire(slot, key);
            }
        }
        let frame = self.next_submission_order;
        let result = if let Some(slot) = bank.order.due(&requests, frame, economy) {
            let camera = requests.slots[slot].expect("only a requested camera is due");
            let result = self.render_monitor(&mut bank, slot, camera, draw);
            if matches!(result, Ok(true)) {
                bank.order.submitted(slot, camera, requests.now, frame);
                self.source.monitor_submitted(slot);
            }
            result
        } else {
            Ok(false)
        };
        if bank.parked.iter().all(Option::is_none)
            && let Some(scene) = self.prepared.three_d_mut()
        {
            scene.retire_observer();
        }
        self.monitors = Some(bank);
        result
    }

    fn render_monitor(
        &mut self,
        bank: &mut MonitorViews,
        slot: usize,
        camera: Monitor,
        draw: impl FnOnce(&mut Self) -> Result<bool, FrameError>,
    ) -> Result<bool, FrameError> {
        let index = u32::try_from(slot).expect("bounded sheet");
        let extent = camera
            .render_extent()
            .ok_or(FrameError::InvalidState("invalid camera size"))?;
        let owner = self
            .active
            .id
            .for_seat(camera.seat)
            .filter(|_| camera.seat < self.source.local_views())
            .ok_or(FrameError::InvalidState("unknown camera owner"))?;
        let entry = &mut bank.parked[slot];
        if entry.is_none() {
            *entry = Some(self.park_view(owner.monitor(index), extent, None, &mut bank.ring)?);
        }
        let other = entry.as_mut().expect("a prepared camera");
        other.view.monitor = Some((index, camera));
        other.view.temporal = camera.temporal();
        self.set_other(other, camera.seat)?;
        let result = draw(self);
        self.set_other(other, 0)?;
        if !matches!(result, Ok(true)) {
            other.view.history_reset_pending = ViewDiscontinuity::CameraCut;
        }
        result
    }
}
