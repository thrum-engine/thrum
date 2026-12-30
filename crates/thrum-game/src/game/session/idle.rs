//! Remember what this session has already reported. A second screen or a
//! second picture at the same endpoint must not issue a duplicate notice.
use crate::InputContext;
use thrum_core::sim::SnapshotId;
#[cfg(not(thrum_flat))]
use {crate::Num, thrum_core::Handle};
/// How many metres under a ground that is only drawn a solid thing is when it fell through it.
#[cfg(not(thrum_flat))]
const FALLEN: i32 = 3;

/// A solid thing that was on a ground that is only drawn, or over it.
#[cfg(not(thrum_flat))]
#[derive(Clone, Copy)]
struct Above {
    who: Handle,
    /// The last tick it was seen there.
    tick: u64,
    /// Whether it was seen just under the ground since. What a rule puts far below at once is not.
    sinking: bool,
}

/// What the maker was told, and the page the world was last looked at.
#[derive(Default)]
pub(in crate::game) struct Idle {
    told: std::collections::BTreeSet<(&'static str, usize)>,
    seen: Option<(SnapshotId, u64)>,
    /// What was above the ground, by its slot in the world.
    #[cfg(not(thrum_flat))]
    above: std::collections::BTreeMap<u32, Above>,
    /// The input context the screen was last looked at in.
    context: Option<InputContext>,
}

impl Idle {
    /// The line, if this is the first time the scene gives a reason for it.
    pub(in crate::game) fn once(
        &mut self,
        what: &'static str,
        scene: usize,
        line: impl FnOnce() -> String,
    ) -> Option<String> {
        self.told.insert((what, scene)).then(line)
    }
}

impl Idle {
    pub(in crate::game) fn saw(
        &mut self,
        endpoint: (SnapshotId, u64),
    ) -> Option<(SnapshotId, u64)> {
        self.seen.replace(endpoint)
    }
    pub(in crate::game) fn entered(&mut self, context: InputContext) -> bool {
        self.context.replace(context) != Some(context)
    }
    #[cfg(not(thrum_flat))]
    pub(in crate::game) fn checking_ground(&self, scene: usize) -> bool {
        !self.told.contains(&("Ground", scene))
    }
    #[cfg(not(thrum_flat))]
    pub(in crate::game) fn fell(
        &mut self,
        handle: Handle,
        height: Num,
        tick: u64,
        second: u64,
    ) -> bool {
        // A thing that stands on the ground by its feet is a little under it as soon as it falls.
        if height >= -Num::ratio(1, 4) {
            let above = Above {
                who: handle,
                tick,
                sinking: false,
            };
            self.above.insert(handle.slot, above);
            return false;
        }
        let above = self.above.get_mut(&handle.slot);
        let Some(above) = above.filter(|above| above.who == handle) else {
            return false;
        };
        if height >= Num::from(-FALLEN) {
            above.sinking = true;
            return false;
        }
        let soon = tick
            .checked_sub(above.tick)
            .is_some_and(|ticks| ticks <= second);

        above.sinking && soon
    }
}
