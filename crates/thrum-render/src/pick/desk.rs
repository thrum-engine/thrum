//! One window's pick readback. A later request can wait for the next
//! submission while the current readback is still in flight.

use super::{
    PickAsk, Picked,
    probe::{Probes, Scratch},
    taken::{Taken, Window},
};
use crate::error::RenderError;

/// Pictures that a pick's private textures outlive the last question by.
const KEEP: u32 = 120;

/// Where questions wait, are recorded and come back. It is empty until somebody asks.
#[derive(Default)]
pub(crate) struct Desk {
    asked: Option<PickAsk>,
    /// The one question for the picture, held until its pane is drawn.
    routed: Option<(PickAsk, bool)>,
    flying: Option<Box<Taken>>,
    landed: Option<Result<Picked, RenderError>>,
    scratch: Vec<Scratch>,
    generation: u64,
    idle: u32,
}

pub(crate) struct Answer {
    pub(crate) id: u64,
    pub(crate) view_proj: Option<[[f32; 4]; 4]>,
    pub(crate) window: Option<Window>,
    pub(crate) result: Result<Picked, RenderError>,
}

impl Desk {
    pub(crate) fn ask(&mut self, ask: PickAsk) {
        self.asked = Some(ask);
    }

    pub(crate) fn pending(&self) -> bool {
        self.asked.is_some() || self.routed.is_some() || self.busy()
    }
    pub(crate) fn busy(&self) -> bool {
        self.flying.is_some()
    }

    /// One visit per window, even while a pick waits for a later pane.
    pub(crate) fn begin(&mut self, generation: u64, source: impl FnOnce() -> Option<PickAsk>) {
        if self.busy() || self.routed.is_some() {
            return;
        }
        let source = source();
        self.routed = self
            .next(source, generation)
            .map(|ask| (ask, source.is_some()));
    }

    pub(crate) fn for_view(
        &mut self,
        owns: impl FnOnce([u32; 2]) -> bool,
    ) -> Option<(PickAsk, bool)> {
        self.routed.take_if(|(ask, _)| owns(ask.pixel))
    }

    /// A source's own request takes priority. The tool can still use the following frame.
    pub(crate) fn next(&mut self, source: Option<PickAsk>, generation: u64) -> Option<PickAsk> {
        debug_assert!(!self.busy());
        let Some(ask) = source.or_else(|| self.asked.take()) else {
            self.idle = self.idle.saturating_add(1);
            if self.idle > KEEP {
                self.scratch = Vec::new();
            }
            return None;
        };
        self.idle = 0;
        if self.generation != generation {
            self.generation = generation;
            self.scratch = Vec::new();
        }
        Some(ask)
    }

    pub(crate) fn probes<'e>(
        &'e mut self,
        device: &'e wgpu::Device,
        encoder: &'e mut wgpu::CommandEncoder,
    ) -> Probes<'e> {
        Probes::new(device, encoder, &mut self.scratch)
    }

    pub(crate) fn submitted(&mut self, taken: Taken) {
        debug_assert!(!self.busy());
        self.flying = Some(Box::new(taken));
    }

    /// Only a ready landing consumes the question and its per-layer metadata.
    pub(crate) fn collect(&mut self) -> Option<Answer> {
        let bytes = self.flying.as_mut()?.landing.take()?;
        let taken = self.flying.take().expect("a pick is on its way");
        Some(Answer {
            id: taken.ask.id,
            view_proj: taken.view_proj,
            window: taken.window,
            result: bytes
                .map_err(|()| RenderError::Readback)
                .map(|bytes| taken.answer(&bytes)),
        })
    }

    pub(crate) fn deliver(&mut self, answer: Result<Picked, RenderError>) {
        self.landed = Some(answer);
    }

    pub(crate) fn take(&mut self) -> Option<Result<Picked, RenderError>> {
        self.landed.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    impl Desk {
        pub(crate) fn retained_targets(&self) -> usize {
            self.scratch.len()
        }
    }

    #[test]
    fn source_precedes_the_latest_waiting_tool_request() {
        let ask = |id| PickAsk {
            id,
            pixel: [1, 2],
            interface: None,
        };
        let mut desk = Desk::default();
        desk.ask(ask(1));
        desk.ask(ask(2));
        assert_eq!(desk.next(Some(ask(3)), 1), Some(ask(3)));
        assert!(desk.pending());
        assert_eq!(desk.next(None, 1), Some(ask(2)));
        assert!(!desk.pending());
        assert_eq!(desk.next(None, 2), None);
    }
}
