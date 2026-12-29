//! Counts belong to one in-flight target. The OS may schedule its encoding
//! on any thread. Non-diagnostic builds retain no storage or work.
#[cfg(any(test, all(target_os = "macos", feature = "creation-counters")))]
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Default)]
pub(crate) struct DrawCounts {
    #[cfg(any(test, all(target_os = "macos", feature = "creation-counters")))]
    direct: AtomicU32,
    #[cfg(any(test, all(target_os = "macos", feature = "creation-counters")))]
    prepared: AtomicU32,
}

impl DrawCounts {
    #[cfg(any(test, all(target_os = "macos", feature = "creation-counters")))]
    pub(crate) fn draw(&self, prepared: bool, groups: usize) {
        if prepared {
            self.prepared.fetch_add(1, Ordering::Relaxed);
        } else {
            let commands = 2 + u32::try_from(groups).expect("fullscreen bindings");
            self.direct.fetch_add(commands, Ordering::Relaxed);
        }
    }

    pub(crate) fn take(&self) -> (u32, u32) {
        #[cfg(any(test, all(target_os = "macos", feature = "creation-counters")))]
        {
            (
                self.direct.swap(0, Ordering::Relaxed),
                self.prepared.swap(0, Ordering::Relaxed),
            )
        }
        #[cfg(not(any(test, all(target_os = "macos", feature = "creation-counters"))))]
        {
            let _ = self;
            (0, 0)
        }
    }
}

/// Only creation diagnostics read back the bytes of a draw.
pub(crate) const fn draw_witness_usage() -> wgpu::BufferUsages {
    if cfg!(feature = "creation-counters") {
        wgpu::BufferUsages::COPY_SRC
    } else {
        wgpu::BufferUsages::empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_encoder_can_move_to_another_thread_without_stealing_its_neighbours_draws() {
        let first = DrawCounts::default();
        let other = DrawCounts::default();
        first.draw(false, 2);
        other.draw(true, 1);
        std::thread::scope(|scope| {
            scope.spawn(|| first.draw(true, 1));
        });
        assert_eq!(first.take(), (4, 1));
        assert_eq!(other.take(), (0, 1));
        assert_eq!(first.take(), (0, 0));
    }
}
