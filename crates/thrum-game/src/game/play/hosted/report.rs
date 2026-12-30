//! One launch's frame reports. The renderer delivers samples and images in
//! completion order. The frame reads them by submission or picture request.

use std::{
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use thrum_render::runtime::{FrameError, FrameSample, SubmittedImage};

use super::{frame_costs, pictures};
use crate::dev::late::{Late, Stages};

/// What the renderer said of the pictures that are done, on its way to the game that keeps it.
#[derive(Default)]
struct Done {
    stages: Vec<(u64, Stages)>,
    passes: Option<Vec<(String, f64)>>,
    /// The next picture asks the graphics chip how long its passes take.
    times: bool,
}

impl Done {
    fn observe(&mut self, sample: &FrameSample) {
        let micros = |time: Duration| u32::try_from(time.as_micros()).unwrap_or(u32::MAX);
        let stages = Stages {
            upload: micros(sample.extract_cpu + sample.upload_cpu),
            encode: micros(sample.encode_cpu),
            wait: micros(sample.surface_wait),
        };
        if self.stages.len() < 16 {
            self.stages.push((sample.submission_order, stages));
        }
        if let Some(timings) = sample
            .gpu_pass_ns
            .as_ref()
            .filter(|_| sample.timing_requested)
        {
            let passes = timings.passes().iter();
            self.passes = Some(
                passes
                    .map(|pass| (pass.name.to_string(), pass.nanoseconds))
                    .collect(),
            );
        }
    }
}

#[derive(Default)]
pub(super) struct DevFrames {
    active: AtomicBool,
    latest: Mutex<Option<FrameSample>>,
    pictures: Mutex<pictures::Pictures>,

    costs: Mutex<frame_costs::Mail>,
    done: Mutex<Done>,
}

impl DevFrames {
    fn active(&self) -> bool {
        self.active.load(Relaxed)
    }

    pub(super) fn set_active(&self, active: bool) {
        if self.active.swap(active, Relaxed) && !active {
            self.latest.lock().expect("frame timing").take();
        }
    }

    pub(super) fn costs(&self) -> MutexGuard<'_, frame_costs::Mail> {
        self.costs.lock().expect("frame costs")
    }

    pub(super) fn pictures(&self) -> MutexGuard<'_, pictures::Pictures> {
        self.pictures.lock().expect("dev pictures")
    }

    pub(super) fn take_latest(&self) -> Option<FrameSample> {
        self.latest.lock().expect("frame timing").take()
    }

    pub(super) fn timing_demand(&self) -> bool {
        let asked = self.active() || self.costs().gpu;
        asked || self.done.lock().expect("done pictures").times
    }

    pub(super) fn observe(&self, sample: &FrameSample) {
        if self.active() && sample.timing_requested {
            *self.latest.lock().expect("frame timing") = Some(sample.clone());
        }
        self.costs().observe(sample);
        self.done.lock().expect("done pictures").observe(sample);
    }

    pub(super) fn complete(&self, late: &mut Late) {
        let mut done = self.done.lock().expect("done pictures");
        for (submission, stages) in done.stages.drain(..) {
            late.measured(submission, stages);
        }
        if let Some(passes) = done.passes.take() {
            late.passes(passes);
        }
        done.times = late.times_passes();
    }

    pub(super) fn armed_picture(&self) -> Option<u64> {
        self.costs().armed_picture
    }

    pub(super) fn picture_request(&self) -> Option<u64> {
        let pictures = self.pictures();
        let turn = pictures.wanted();
        if turn.is_some() || !pictures.asked() {
            self.costs().armed_picture = pictures.request;
        }
        turn
    }

    pub(super) fn receive(&self, turn: u64, image: Result<SubmittedImage, FrameError>) {
        pictures::receive(&self.pictures, turn, image);
    }
}

#[cfg(test)]
mod tests {
    use super::DevFrames;

    #[test]
    fn each_launch_only_arms_its_own_ready_picture() {
        let first = DevFrames::default();
        let other = DevFrames::default();
        first.pictures().ask(Some(7), Some(vec!["cart".to_owned()]));
        assert_eq!(first.picture_request(), None);
        assert_eq!(first.armed_picture(), None);
        first.pictures().ask(Some(7), None);
        let turn = first.picture_request().expect("ready");
        assert_eq!(first.armed_picture(), Some(7));
        assert_eq!(other.picture_request(), None);
        assert_eq!(other.armed_picture(), None);

        first.pictures().ask(None, None);
        assert_eq!(first.picture_request(), None);
        assert_eq!(first.armed_picture(), None);
        first.pictures().ask(Some(8), None);
        assert!(first.picture_request().expect("new request") > turn);
        assert_eq!(first.armed_picture(), Some(8));

        first.set_active(true);
        assert!(first.timing_demand());
        assert!(!other.timing_demand());
        first.set_active(false);
        assert!(!first.timing_demand());
    }
}
