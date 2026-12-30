//! A world's dispatch policy and the safe splitting of independent work.

#[cfg(not(target_arch = "wasm32"))]
use super::crew;
use super::crew::Crew;

/// Worker selection for one deterministic fixed-tick candidate. Platform
/// policy can select a pool for its core classes without changing game rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionMode {
    /// Run each job on the tick caller.
    Serial,
    /// Permit worker dispatch under the game's measured work policy.
    Rayon,
    /// Force native worker dispatch for correctness and crossover qualification.
    RayonForced,
}

/// Engine-owned dispatch over independent mutable candidate jobs. Both modes
/// use the same job callback; games apply results in canonical order afterward.
#[derive(Clone, Copy, Debug)]
pub struct Executor {
    mode: ExecutionMode,
    hands: Hands,
}

/// Which running game gets which helpers in a side-by-side comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrewSide {
    /// The original game, including the odd hand if there is one.
    First,
    /// The running comparison. A saved picture needs no share.
    Second,
}

/// The hands one world may borrow. The host chooses this before the first tick.
/// The scheduler, clock and physical device are never inputs to rule code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrewPolicy {
    /// No helpers, including a trial already running alongside other trials.
    Serial,
    /// Interactive native play. Reserve two performance cores for the caller
    /// and presentation. A pair of games splits the remaining cores.
    Interactive {
        /// Hardware performance cores, excluding efficiency cores.
        performance_cores: usize,
        /// Some only when another live game shares this device.
        beside: Option<CrewSide>,
    },
    /// A fixed helper count for a workload or a conformance run.
    Fixed(usize),
}

impl CrewPolicy {
    /// (First helper, count). The pool has at most 63 helpers plus its caller.
    pub(super) fn share(self) -> (usize, usize) {
        match self {
            Self::Serial => (0, 0),
            Self::Fixed(helpers) => (0, helpers.min(63)),
            Self::Interactive {
                performance_cores,
                beside,
            } => {
                let helpers = performance_cores.saturating_sub(2).min(63);
                let first = helpers.div_ceil(2);
                match beside {
                    None => (0, helpers),
                    Some(CrewSide::First) => (0, first),
                    Some(CrewSide::Second) => (first, helpers - first),
                }
            }
        }
    }

    /// The number of additional threads this world requests.
    #[must_use]
    pub fn helpers(self) -> usize {
        self.share().1
    }
}

#[derive(Clone, Copy, Debug)]
enum Hands {
    World(CrewPolicy),
    /// The caller alone, taking shares in an order drawn with this seed.
    Shuffled(u32),
}

impl Default for Executor {
    fn default() -> Self {
        Self::serial()
    }
}

impl Executor {
    /// Caller-only dispatch, for game work below its measured crossover.
    pub fn serial() -> Self {
        Self::in_mode(ExecutionMode::Serial)
    }

    pub(super) fn in_mode(mode: ExecutionMode) -> Self {
        // The lower-level test and workload interface uses four hands.
        // Interactive games always supply the host's measured policy.
        let policy = if mode == ExecutionMode::Serial {
            CrewPolicy::Serial
        } else {
            CrewPolicy::Fixed(3)
        };
        Self {
            mode,
            hands: Hands::World(policy),
        }
    }

    /// Dispatch for one running world. Hardware is measured by the host.
    #[must_use]
    pub fn for_world(policy: CrewPolicy) -> Self {
        let mode = if policy.helpers() == 0 || cfg!(target_arch = "wasm32") {
            ExecutionMode::Serial
        } else {
            ExecutionMode::Rayon
        };
        Self {
            mode,
            hands: Hands::World(policy),
        }
    }

    /// Dispatch with the given number of hands including the caller. For
    /// measuring a crossover and verifying independence of scheduling.
    pub fn of(hands: usize) -> Self {
        let mode = if hands < 2 {
            ExecutionMode::Serial
        } else {
            ExecutionMode::RayonForced
        };
        Self {
            mode,
            hands: Hands::World(CrewPolicy::Fixed(hands.saturating_sub(1))),
        }
    }

    /// Caller-only dispatch whose crews take the shares of any work in an order drawn anew each time.
    /// Work whose answer changes under it would change with the threads that happen to be free.
    pub fn shuffled(seed: u32) -> Self {
        Self {
            mode: ExecutionMode::Serial,
            hands: Hands::Shuffled(seed),
        }
    }

    /// Have a crew at hand while `work` runs: for work of many small stages, where calling helpers
    /// for each would take longer than the stage. A page has only the caller.
    pub fn with_crew<R>(self, work: impl FnOnce(&Crew) -> R) -> R {
        self.with_limit(usize::MAX, work)
    }

    fn with_limit<R>(self, helpers: usize, work: impl FnOnce(&Crew) -> R) -> R {
        match self.hands {
            Hands::Shuffled(seed) => work(&Crew::shuffled(seed)),
            #[cfg(not(target_arch = "wasm32"))]
            Hands::World(policy) if helpers > 0 && self.mode != ExecutionMode::Serial => {
                let (first, count) = policy.share();
                crew::gather(first, count.min(helpers), work)
            }
            Hands::World(_) => {
                let _ = helpers;
                work(&Crew::alone())
            }
        }
    }

    pub(super) fn policy(self) -> CrewPolicy {
        match self.hands {
            Hands::World(policy) => policy,
            Hands::Shuffled(_) => CrewPolicy::Serial,
        }
    }

    /// Active dispatch mode.
    pub fn mode(self) -> ExecutionMode {
        self.mode
    }

    /// Execute independent candidate jobs, never direct committed-world edits.
    pub fn for_each_mut<T: Send>(self, jobs: &mut [T], run: impl Fn(&mut T) + Send + Sync) {
        self.with_limit(jobs.len().saturating_sub(1), |crew| {
            crew.each_mut(jobs, 1, |_, part| run(&mut part[0]));
        });
    }

    /// Independent borrowed query rows, with a minimum of 64 rows per hand.
    pub fn for_each_query_row<T: Send>(self, rows: &mut [T], run: impl Fn(&mut T) + Send + Sync) {
        self.for_each_query_chunk(rows, |part| part.iter_mut().for_each(&run));
    }

    /// The same disjoint groups as row execution. A caller that lends
    /// diagnostics or other scoped values can restore them once per group.
    pub fn for_each_query_chunk<T: Send>(
        self,
        rows: &mut [T],
        run: impl Fn(&mut [T]) + Send + Sync,
    ) {
        const ROWS: usize = 64;
        let helpers = (rows.len() / ROWS).saturating_sub(1);
        if helpers == 0 || matches!(self.hands, Hands::World(CrewPolicy::Serial)) {
            if !rows.is_empty() {
                run(rows);
            }
            return;
        }
        self.with_limit(helpers, |crew| {
            let most = rows.len().div_ceil(4 * crew.hands()).max(ROWS);
            crew.each_mut(rows, most, |_, part| run(part));
        });
    }

    /// Zip disjoint borrowed chunks with ordinary safe slice iterators.
    /// The local buffer bounds stack use and never allocates, even in a very
    /// large world. Each borrowed slice is released before this call returns.
    pub(in crate::sim) fn chunks<T: Send>(
        self,
        count: usize,
        mut jobs: impl Iterator<Item = T>,
        run: impl Fn(&mut T) + Sync,
    ) {
        self.with_limit(count.saturating_sub(1), |crew| {
            if crew.is_serial() {
                jobs.for_each(|mut job| run(&mut job));
                return;
            }
            let mut batch = smallvec::SmallVec::<[T; 32]>::new();
            for job in &mut jobs {
                batch.push(job);
                if batch.len() == 32 {
                    crew.each_mut(&mut batch, 1, |_, part| run(&mut part[0]));
                    batch.clear();
                }
            }
            crew.each_mut(&mut batch, 1, |_, part| run(&mut part[0]));
        });
    }
}
