//! Small, value-only requests for in-world cameras. The host chooses one
//! picture before mounting its view. Only a successful submission pays its turn.
use std::time::Duration;

/// One view sheet can display this many independent pictures.
pub const MONITOR_SLOTS: usize = 8;
/// Largest width or height on the sheet, before supersampling.
pub const MONITOR_SIDE: u32 = 512;

/// Reconstruction policy selected by a camera. Sparse cameras supersample each update
/// independently. A continuous camera can use its submitted temporal history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TemporalMode {
    /// Accumulate consecutive submissions, cutting history at a gap.
    EveryFrame,
    /// Reconstruct the current picture without accumulating between updates.
    ThrottledSupersampled,
}

/// One named eye mounted in the world. The host samples the owner's
/// published rows, without running a second frame callback for this eye.
#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    /// Stable identity of the attached camera, distinct from its reusable sheet slot.
    pub camera: u128,
    /// Local presentation to borrow, starting at zero.
    pub seat: u8,
    /// Camera in world metres.
    pub eye: [f32; 3],
    /// Local forward rotated into world space.
    pub forward: [f32; 3],
    /// The top of the picture in world space.
    pub up: [f32; 3],
    /// Vertical field of view, in radians.
    pub fov: f32,
    /// Finished pixels on the sheet.
    pub extent: [u32; 2],
    /// Zero requests every visible picture.
    pub interval: Duration,
    /// Some screen carrying this picture intersects a player's frustum.
    pub visible: bool,
    /// Reflect horizontally at display time.
    pub mirrored: bool,
}

impl Monitor {
    /// Temporal reconstruction policy for the requested cadence.
    #[must_use]
    pub const fn temporal(&self) -> TemporalMode {
        if self.interval.is_zero() {
            TemporalMode::EveryFrame
        } else {
            TemporalMode::ThrottledSupersampled
        }
    }

    /// The render grid is twice as wide and twice as high for sparse cameras.
    #[must_use]
    pub fn render_extent(&self) -> Option<[u32; 2]> {
        if self
            .extent
            .iter()
            .any(|side| !(1..=MONITOR_SIDE).contains(side))
        {
            return None;
        }
        let scale = match self.temporal() {
            TemporalMode::EveryFrame => 1,
            TemporalMode::ThrottledSupersampled => 2,
        };
        Some(self.extent.map(|side| side * scale))
    }
}

/// A snapshot of all named cameras, taken once per display sample.
#[derive(Default)]
pub struct Monitors {
    /// Presentation clock, including time away from the screen.
    pub now: Duration,
    /// Stable sheet slots. Empty slots carry no camera history.
    pub slots: [Option<Monitor>; MONITOR_SLOTS],
}

#[derive(Clone, Copy, Debug)]
struct Shown {
    camera: u128,
    time: Duration,
    frame: u64,
}

#[derive(Default)]
pub(crate) struct Rotation {
    shown: [Option<Shown>; MONITOR_SLOTS],
}

impl Rotation {
    /// The most overdue visible camera wins. A continuous scope has no
    /// interval to wait out, so it wins the first turn. Older submissions
    /// break ties even when the presentation clock is paused.
    pub(crate) fn due(&self, requests: &Monitors, frame: u64, economy: u8) -> Option<usize> {
        if !frame.is_multiple_of(1 << economy.min(2)) {
            return None;
        }
        requests
            .slots
            .iter()
            .enumerate()
            .filter_map(|(slot, request)| {
                let request = request.as_ref().filter(|view| view.visible)?;
                let previous = self.shown[slot]
                    .filter(|last| last.camera == request.camera && last.time <= requests.now);
                let waited =
                    previous.map_or(Duration::MAX, |last| requests.now.saturating_sub(last.time));
                let overdue = waited.checked_sub(request.interval)?;
                let age = previous.map_or(u64::MAX, |last| frame.saturating_sub(last.frame));
                Some(((overdue, age, std::cmp::Reverse(slot)), slot))
            })
            .max_by_key(|(key, _)| *key)
            .map(|(_, slot)| slot)
    }

    pub(crate) fn forget(&mut self, slot: usize) {
        self.shown[slot] = None;
    }

    pub(crate) fn submitted(&mut self, slot: usize, request: Monitor, time: Duration, frame: u64) {
        self.shown[slot] = Some(Shown {
            camera: request.camera,
            time,
            frame,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn gate(camera: u128, ms: u64) -> Monitor {
        Monitor {
            camera,
            seat: 0,
            eye: [0.0; 3],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
            fov: 1.0,
            extent: [221, 131],
            interval: Duration::from_millis(ms),
            visible: true,
            mirrored: false,
        }
    }
    #[test]
    fn only_a_visible_submitted_picture_pays_its_turn() {
        let mut requests = Monitors::default();
        requests.slots[2] = Some(gate(10, 100));
        requests.slots[4] = Some(gate(12, 100));
        let mut order = Rotation::default();
        assert_eq!(order.due(&requests, 0, 0), Some(2));
        assert_eq!(order.due(&requests, 1, 0), Some(2));
        order.submitted(2, gate(10, 100), requests.now, 1);
        assert_eq!(order.due(&requests, 2, 0), Some(4));
        order.submitted(4, gate(12, 100), requests.now, 2);
        requests.now = Duration::from_millis(99);
        assert_eq!(order.due(&requests, 3, 0), None);
        requests.now = Duration::from_millis(100);
        assert_eq!(order.due(&requests, 4, 0), Some(2));
        requests.slots[2].as_mut().unwrap().visible = false;
        assert_eq!(order.due(&requests, 5, 0), Some(4));
        requests.slots[4] = Some(gate(13, 100));
        assert_eq!(order.due(&requests, 6, 0), Some(4));
    }
    #[test]
    fn scopes_give_way_before_skipping_history_and_monitors_supersample() {
        let mut requests = Monitors::default();
        requests.slots[0] = Some(gate(21, 100));
        requests.slots[1] = Some(gate(22, 0));
        let order = Rotation::default();
        assert_eq!(order.due(&requests, 0, 0), Some(1));
        assert_eq!(order.due(&requests, 1, 1), None);
        assert_eq!(order.due(&requests, 2, 1), Some(1));
        assert_eq!(gate(21, 100).render_extent(), Some([442, 262]));
        assert_eq!(gate(22, 0).render_extent(), Some([221, 131]));
        let mut broken = gate(23, 100);
        broken.extent = [0, u32::MAX];
        assert_eq!(broken.render_extent(), None);
    }

    #[test]
    fn a_continuous_camera_cannot_leave_a_visible_monitor_blank() {
        for economy in 0..=2 {
            let mut requests = Monitors::default();
            requests.slots[0] = Some(gate(10, 0));
            requests.slots[1] = Some(gate(11, 100));
            let mut order = Rotation::default();
            let mut draws = [0; 2];
            let mut last = None;
            for frame in 0..120 {
                requests.now = Duration::from_millis(frame * 16);
                let Some(slot) = order.due(&requests, frame, economy) else {
                    continue;
                };
                if slot == 1 {
                    if let Some(time) = last {
                        assert!(requests.now.saturating_sub(time) >= Duration::from_millis(100));
                    }
                    last = Some(requests.now);
                }
                let camera = requests.slots[slot].unwrap();
                order.submitted(slot, camera, requests.now, frame);
                draws[slot] += 1;
            }
            eprintln!("economy {economy}, continuous and sparse updates {draws:?}");
            assert!(draws[0] > 0 && draws[1] > 1, "{draws:?}");
        }
    }
}
