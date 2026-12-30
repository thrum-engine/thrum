//! A digital button keeps one physical state. A frame and a tick can read
//! the same press on different schedules. Device adapters own only the mapping.

/// A read-only sample for one input map.
#[derive(Clone, Copy, Default)]
pub(super) struct ButtonSample {
    pub(super) held: bool,
    pub(super) frames: usize,
    pub(super) ticks: usize,
    pub(super) released: bool,
    pub(super) latched: bool,
}

impl ButtonSample {
    /// This button together with the same one of somebody else.
    pub(super) fn with(mut self, other: Self) -> Self {
        self.held |= other.held;
        self.frames = self.frames.saturating_add(other.frames);
        self.ticks = self.ticks.saturating_add(other.ticks);
        self.released |= other.released;
        self.latched |= other.latched;
        self
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "holding, release, PressOnce and play admission are independent"
)]
#[derive(Clone, Copy, Default)]
pub(super) struct ButtonState {
    held: bool,
    released: bool,
    latched: bool,
    frames: usize,
    ticks: usize,
    epoch: u64,
    shared: bool,
    context_frames: usize,
    shared_frames: usize,
}

impl ButtonState {
    /// Return true only on the edge that began a press.
    pub(super) fn transition(&mut self, held: bool, epoch: u64, accepts_play: bool) -> bool {
        if !held {
            self.release();
            return false;
        }
        if self.held {
            return false;
        }
        self.held = true;
        self.latched = self.epoch != epoch || !self.latched;
        self.epoch = epoch;
        self.shared = accepts_play;
        self.frames = self.frames.saturating_add(1);
        self.context_frames = self.context_frames.saturating_add(1);
        if self.shared {
            self.shared_frames = self.shared_frames.saturating_add(1);
            self.ticks = self.ticks.saturating_add(1);
        }
        true
    }

    pub(super) fn release(&mut self) {
        self.released |= self.held;
        self.held = false;
    }

    /// The binding went away. There is no release for the next binding to read.
    pub(super) fn cancel_hold(&mut self) {
        self.held = false;
    }

    pub(super) fn context_changed(&mut self) {
        self.context_frames = 0;
        self.shared_frames = 0;
        self.finish_tick();
    }

    pub(super) fn finish_frame(&mut self) {
        self.frames = 0;
        self.context_frames = 0;
        self.shared_frames = 0;
        self.released = false;
    }

    pub(super) fn finish_tick(&mut self) {
        self.ticks = 0;
    }

    /// Device activity, before any input map selects its context.
    pub(super) fn physical(self) -> ButtonSample {
        ButtonSample {
            held: self.held,
            released: self.released,
            latched: self.latched,
            frames: self.frames,
            ticks: self.ticks,
        }
    }

    /// Local menus can see a press that play never accepted.
    pub(super) fn read(self, local: bool, epoch: Option<u64>) -> ButtonSample {
        let mut sample = self.physical();
        if !local {
            sample.frames = self.shared_frames;
        } else if epoch.is_some() {
            sample.frames = self.context_frames;
        }
        if epoch.is_some_and(|epoch| epoch != self.epoch) || (!local && !self.shared) {
            sample.held = false;
            sample.released = false;
            sample.latched = false;
        }
        sample
    }
}
