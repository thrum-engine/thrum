//! Distance grouping for the maps and indirect light of one publication.
//! The four local eyes are few enough to test every peer exactly.

use glam::Vec3;
use std::sync::Arc;

const PLAYERS: usize = 4;
/// The smallest probe cascade reaches ten metres. It sets the strictest
/// separation for the four cascades stored in one GPU atlas.
const PROBE_DISTANCE: f32 = 2.5;
/// The far height grid spans sixteen kilometres.
const HEIGHT_DISTANCE: f32 = 4000.;
/// A 64 m local shelter sheet can place each eye within eight metres
/// of its centre and still cover the near rain.
const RAIN_DISTANCE: f32 = 16.;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Group {
    pub(super) center: Vec3,
    pub(super) seats: u8,
}

impl Group {
    pub(super) fn driver(self) -> usize {
        // Auxiliary eyes are submitted first, then the primary presenter.
        let extra = self.seats & !1;
        if extra == 0 {
            0
        } else {
            extra.trailing_zeros() as usize
        }
    }

    pub(super) fn slot(self) -> usize {
        self.seats.max(1).trailing_zeros() as usize
    }

    pub(super) fn cascade(self, nominal: f32) -> (Vec3, f32) {
        // Only two powers of 1.25 can be needed within a cluster.
        // Selection and outline count still follow the authored reach.
        let scale = if self.seats.is_power_of_two() {
            1.0
        } else {
            1.25
        };
        (self.center, nominal * scale)
    }
}

/// A view refers to the same group as every other member of each layer.
/// A nearby pair can split its finest layer while retaining the far maps.
#[derive(Clone, Copy, Debug)]
pub(super) struct Receivers<const N: usize> {
    pub(super) sun: [Group; N],
    pub(super) heights: Group,
    pub(super) shelter: Group,
    pub(super) probes: Group,
}

impl<const N: usize> Receivers<N> {
    pub(super) const fn alone(at: Vec3) -> Self {
        let here = Group {
            center: at,
            seats: 1,
        };
        Self {
            sun: [here; N],
            heights: here,
            shelter: here,
            probes: here,
        }
    }
}

/// The same split requires a little more room before it can join again.
/// This avoids changing texel size each time an eye moves across a seam.
fn groups(eyes: &[Vec3], distance: f32, last: [Group; PLAYERS]) -> [Group; PLAYERS] {
    let mut result = [Group::default(); PLAYERS];
    for (first, &eye) in eyes.iter().enumerate() {
        if result[first].seats != 0 {
            continue;
        }
        let mut seats = 1 << first;
        let (mut low, mut high) = (eye, eye);
        for (next, &at) in eyes.iter().enumerate().skip(first + 1) {
            if result[next].seats != 0 {
                continue;
            }
            let held = last[first].seats == 0 || last[first].seats & (1 << next) != 0;
            let reach = if held { distance } else { 0.9 * distance };
            let (min, max) = (low.min(at), high.max(at));
            // The diagonal bounds every member, including three- and
            // four-way groups where a chain of close pairs is too wide.
            if min.distance_squared(max) <= reach * reach {
                low = min;
                high = max;
                seats |= 1 << next;
            }
        }
        let center = low * 0.5 + high * 0.5;
        for (seat, target) in result.iter_mut().enumerate() {
            if seats & (1 << seat) != 0 {
                *target = Group { center, seats };
            }
        }
    }
    result
}

pub(super) struct ShadowProbePool<T, const N: usize> {
    parked: [Option<T>; PLAYERS],
    /// The one extra atlas for sequential monitor draws. While a monitor is
    /// mounted it holds the player's unchanged atlas instead.
    pub(super) observer: Option<T>,
    observer_owner: Option<Arc<()>>,
    mounted: usize,
    receivers: [Receivers<N>; PLAYERS],
    count: usize,
    clusters: u32,
    display: u64,
}

impl<T, const N: usize> Default for ShadowProbePool<T, N> {
    fn default() -> Self {
        Self {
            parked: Default::default(),
            observer: None,
            observer_owner: None,
            mounted: 0,
            receivers: [Receivers::alone(Vec3::ZERO); PLAYERS],
            count: 0,
            clusters: 1,
            display: 0,
        }
    }
}

impl<T, const N: usize> ShadowProbePool<T, N> {
    /// Only the selected cluster is mounted on the draw path. A parked
    /// cluster can never see a submission until it is selected again.
    pub(super) fn select(&mut self, slot: usize, active: &mut Option<T>) {
        if slot != self.mounted {
            self.parked[self.mounted] = active.take();
            *active = self.parked[slot].take();
            self.mounted = slot;
        }
    }

    pub(super) fn parked(&self) -> impl Iterator<Item = &T> {
        self.parked.iter().flatten().chain(&self.observer)
    }

    /// A lighting replacement reaches even a cluster that no eye uses
    /// today. While a monitor is mounted its spare holds the player's atlas.
    pub(super) fn all_mut<'a>(
        &'a mut self,
        mounted: &'a mut Option<T>,
    ) -> impl Iterator<Item = &'a mut T> {
        mounted
            .iter_mut()
            .chain(self.parked.iter_mut().flatten())
            .chain(&mut self.observer)
    }

    pub(super) fn observed(&self, owner: &Arc<()>) -> bool {
        self.observer_owner
            .as_ref()
            .is_some_and(|last| Arc::ptr_eq(last, owner))
    }

    pub(super) fn submit_observer(&mut self, owner: &Arc<()>) {
        self.observer_owner = Some(Arc::clone(owner));
    }

    pub(super) fn retire_observer(&mut self) {
        self.observer = None;
        self.observer_owner = None;
    }

    pub(super) fn clear(&mut self, active: &mut Option<T>) {
        self.select(0, active);
        self.parked = Default::default();
        self.retire_observer();
        self.retire();
    }
    pub(super) fn is_driver(&self, seat: usize) -> bool {
        self.for_seat(seat)
            .is_none_or(|r| r.probes.driver() == seat)
    }

    pub(super) fn begin(&mut self, eyes: &[[f32; 3]], radii: [f32; N]) {
        debug_assert!((1..=PLAYERS).contains(&eyes.len()));
        let mut positions = [Vec3::ZERO; PLAYERS];
        for (at, eye) in positions.iter_mut().zip(eyes) {
            *at = Vec3::from_array(*eye);
        }
        let positions = &positions[..eyes.len()];
        let choose = |distance, last: [Group; PLAYERS]| {
            groups(
                positions,
                distance,
                if self.count == eyes.len() {
                    last
                } else {
                    [Group::default(); PLAYERS]
                },
            )
        };
        let heights = choose(HEIGHT_DISTANCE, self.receivers.map(|r| r.heights));
        let shelter = choose(RAIN_DISTANCE, self.receivers.map(|r| r.shelter));
        let probes = choose(PROBE_DISTANCE, self.receivers.map(|r| r.probes));
        let sun: [_; N] =
            std::array::from_fn(|i| choose(radii[i] * 0.5, self.receivers.map(|r| r.sun[i])));
        self.count = positions.len();
        self.clusters = probes
            .iter()
            .enumerate()
            .filter(|(i, g)| g.seats != 0 && g.slot() == *i)
            .count()
            .try_into()
            .expect("at most four clusters");
        for (seat, receiver) in self.receivers.iter_mut().enumerate() {
            *receiver = Receivers {
                heights: heights[seat],
                shelter: shelter[seat],
                probes: probes[seat],
                sun: sun.map(|per_eye| per_eye[seat]),
            };
        }
    }

    pub(super) fn submitted(&mut self) {
        self.display = self.display.wrapping_add(1);
    }

    /// The exposed governor never requests fewer than 500 probes. If
    /// several clusters must share even that step, rotate whole steps.
    /// This keeps the probe-atlas distance-tile stride intact.
    pub(super) fn due(&self, seat: usize, quality: u32, desktop: bool) -> bool {
        let total = quality * if desktop && self.clusters > 1 { 2 } else { 1 };
        let count = (total / 500).max(1);
        if count >= self.clusters {
            return true;
        }
        let slot = self.receivers[seat].probes.slot();
        let ordinal = (0..slot)
            .filter(|i| self.receivers[*i].probes.slot() == *i)
            .count();
        let first = (self.display.wrapping_mul(u64::from(count))) % u64::from(self.clusters);
        let relative = (u64::try_from(ordinal).expect("four players") + u64::from(self.clusters)
            - first)
            % u64::from(self.clusters);
        relative < u64::from(count)
    }

    pub(super) fn active(&self) -> impl Iterator<Item = &T> {
        self.parked.iter().enumerate().filter_map(|(slot, atlas)| {
            atlas.as_ref().filter(|_| {
                self.for_seat(slot)
                    .is_some_and(|eye| eye.probes.slot() == slot)
            })
        })
    }

    pub(super) fn retire(&mut self) {
        self.count = 0;
        self.clusters = 1;
        self.display = 0;
    }

    pub(super) fn for_seat(&self, seat: usize) -> Option<Receivers<N>> {
        (seat < self.count).then(|| self.receivers[seat])
    }

    pub(super) fn updates(&self, quality: u32, desktop: bool) -> u32 {
        // Use the nearest supported cadence within the combined ray
        // allowance. On desktop Metal a second atlas earns a second share.
        let clusters = self.clusters;
        let total = quality * if desktop && clusters > 1 { 2 } else { 1 };
        let each = total / clusters;
        if each >= 2000 {
            2000
        } else if each >= 1000 {
            1000
        } else {
            500
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair(distance: f32) -> [[f32; 3]; 2] {
        [[0.; 3], [distance, 0., 0.]]
    }

    #[test]
    fn a_replacement_reaches_the_monitor_its_parked_player_and_dormant_clusters() {
        use crate::synthetic::probe_volume::VolumeSchedule;
        use glam::Vec2;

        let sky = (Vec3::Y, Vec3::ONE, Vec2::ZERO);
        let step =
            |schedule: &mut VolumeSchedule| schedule.prepare(Vec3::ZERO, false, sky, 2000).len();
        let mut warm = VolumeSchedule::new();
        for _ in 0..128 {
            step(&mut warm);
            warm.submitted();
        }
        assert!(warm.settled());
        assert_eq!(step(&mut warm), 1);

        let mut pool = ShadowProbePool::<VolumeSchedule, 1>::default();
        let mut mounted = Some(warm.clone());
        for slot in 1..PLAYERS {
            pool.select(slot, &mut mounted);
            mounted = Some(warm.clone());
        }
        pool.begin(&pair(1.), [8.]);
        assert_eq!(pool.active().count(), 1);
        pool.observer = Some(warm);
        std::mem::swap(&mut mounted, &mut pool.observer);
        let owner = Arc::new(());
        pool.submit_observer(&owner);
        assert!(
            mounted
                .iter()
                .chain(pool.parked())
                .all(VolumeSchedule::held)
        );

        for history in pool.all_mut(&mut mounted) {
            history.invalidate();
        }
        assert!(pool.observed(&owner));
        assert_eq!(pool.parked().count(), PLAYERS);
        assert!(mounted.iter().chain(pool.parked()).all(|h| !h.held()));
        for history in pool.all_mut(&mut mounted) {
            history.submitted(); // The accepting frame had recorded a warm step.
            assert!(!history.held());
            assert_eq!(step(history), 32);
            assert_eq!(step(history), 32, "rejected fill must retry");
            history.submitted();
            assert_eq!(step(history), 3);
        }
    }

    #[test]
    fn sharing_is_per_cascade_and_does_not_pump_at_the_threshold() {
        let mut pool = ShadowProbePool::<(), _>::default();
        for (distance, shared) in [(3.9, true), (4.1, false), (3.95, false), (3.5, true)] {
            pool.begin(&pair(distance), [2., 8., 16.]);
            let [a, b, ..] = pool.receivers;
            assert_eq!(a.sun[0].seats, 1);
            assert_eq!(a.sun[1].seats == 3, shared);
            assert_eq!(a.sun[2].seats, 3);
            assert_eq!(a.sun[2].center, b.sun[2].center);
            assert_eq!(a.sun[2].cascade(16.).1.to_bits(), 20_f32.to_bits());
            assert_eq!(a.shelter.seats, 3);
            assert_eq!(a.probes.seats, 1);
        }
        pool.begin(&pair(4500.), [2., 8., 16.]);
        assert_eq!(pool.receivers[1].heights.seats, 2);
        assert_eq!(pool.receivers[1].shelter.center, Vec3::X * 4500.);
    }

    #[test]
    fn shared_rays_run_once_and_disjoint_eyes_stay_inside_the_frame_budget() {
        let mut pool = ShadowProbePool::<(), _>::default();
        pool.begin(&pair(1.), [8.]);
        assert_eq!(pool.clusters, 1);
        assert_eq!(pool.receivers[0].probes.driver(), 1);
        assert_eq!(pool.updates(2000, true), 2000);
        let four = [0., 10., 20., 30.].map(|x| [x, 0., 0.]);
        pool.begin(&four, [8.]);
        assert_eq!(pool.clusters, 4);
        for frame in 0..4 {
            let due = (0..4)
                .filter(|i| pool.due(*i, 500, false))
                .collect::<Vec<_>>();
            assert_eq!(due, [frame]);
            assert_eq!((0..4).filter(|i| pool.due(*i, 500, true)).count(), 2);
            pool.submitted();
        }
        for (quality, metal, budget) in
            [(2000, true, 4000), (2000, false, 2000), (1000, true, 2000)]
        {
            assert_eq!(pool.clusters * pool.updates(quality, metal), budget);
        }
    }
}
