//! Free-stream skins follow the releases accepted by the flow solve.
//! The oldest visible release either ends in air or has just landed.
mod impact;
use super::vertex::Vertex;
use glam::Vec3;
pub use impact::JetImpact;
mod section;
pub use section::JetRelease;
use section::{Section, connect};
use thrum_water_model::JET_SIDES as N;

/// A round or slotted opening. Append a separate run for each interval
/// the port was wet, including any tail still in flight after closure.
#[derive(Debug)]
pub struct FreeJet {
    /// Width in metres for a slot. Use `None` for a round jet.
    pub width: Option<f64>,
    /// Width direction at release. Choose a vector perpendicular to the
    /// flight plane so the section keeps a stable orientation in a bend.
    pub across: [f32; 3],
    /// Length of the bore behind the outlet, m. Only drawn while open.
    pub bore: f32,
    /// Include the inlet's lateral offset. Use the same offset for
    /// the landing point if the transfer excites a receiving pool.
    pub wander: bool,
    extra: usize,
    groups: usize,
}

const EXTRA: usize = 80;
const GROUPS: usize = 24;

#[cfg(test)]
mod tests;

impl FreeJet {
    /// One opening in the current view. Make one of these per opening
    /// per view, and append its disjoint runs from newest to oldest.
    #[must_use]
    pub const fn new(width: Option<f64>, across: [f32; 3]) -> Self {
        Self {
            width,
            across,
            bore: 0.,
            wander: false,
            extra: EXTRA,
            groups: GROUPS,
        }
    }

    fn section(&self, release: JetRelease) -> Option<Section> {
        Section::new(self.width, self.across, self.wander, release)
    }

    /// Maximum triangles per opening across all runs. Each dry gap
    /// removes one strip, paying for the preceding waterline. Only
    /// the current run starts in the bore.
    #[must_use]
    pub const fn triangles(releases: usize) -> usize {
        releases
            .saturating_add(EXTRA + 1)
            .saturating_mul(2 * N)
            .saturating_add(24 * GROUPS)
    }

    /// Append to a [super::Liquid] callback's buffer. Give a connected
    /// wet interval from newest to oldest. End the last sample at contact.
    /// If it has landed, pass the receiver's height in world metres.
    /// Use `None` while the leading section is still in air.
    /// The release label, not a render frame or a tick number, carries the
    /// corrugations. The presentation interval in seconds supplies motion.
    /// A downward contact returns its footprint for [JetImpact::splash].
    pub fn append(
        &mut self,
        out: &mut Vec<Vertex>,
        releases: &[JetRelease],
        elapsed: f32,
        receiver: Option<f32>,
    ) -> Option<JetImpact> {
        let first = releases.first()?;
        let last = releases.last()?;
        // About five intervals per shortest inlet oscillation. Put extra
        // samples on the same labels across views. Keep every accepted
        // endpoint, including a partial tick at the moving contact.
        let spacing = ((first.label - last.label) / (EXTRA - 1) as f64).max(0.20);
        let mut next_label = ((first.label / spacing).ceil() - 1.) * spacing;
        let mut remaining = self.extra;
        let extra = releases.windows(2).flat_map(|w| {
            let (a, b) = (w[0], w[1]);
            let start = next_label;
            let mut n = 0;
            while remaining > 0 && next_label > b.label {
                remaining -= 1;
                n += 1;
                next_label -= spacing;
            }
            (0..n)
                .filter_map(move |i| {
                    let label = start - f64::from(i) * spacing;
                    (label < a.label && label > b.label).then(|| a.interpolate(b, label))
                })
                .chain(std::iter::once(b))
        });
        let mut sections = std::iter::once(*first)
            .chain(extra)
            .map(|p| self.section(p));
        let mut item = sections.next()??;
        let mut before = item.points;
        let mut previous = None;
        let mut groups = self.groups;
        loop {
            let next = sections.next().flatten();
            let after = next.as_ref().map_or(&item.points, |s| &s.points);
            let ring = item.skin(&before, after, elapsed);
            if let Some(ref face) = previous {
                connect(out, face, &ring);
            } else if item.release.age == 0. && self.bore > 0. {
                let step = item.velocity.normalize() * self.bore;
                let start = ring.map(|mut p| {
                    p.position = (Vec3::from_array(p.position) - step).to_array();
                    p
                });
                connect(out, &start, &ring);
            }
            // A fixed material interval supplies at most one group of drops.
            // Retessellating between releases cannot seed an extra group.
            let Some(section) = next else {
                if let Some(level) = receiver
                    && item.points.iter().any(|p| p.y > level)
                {
                    connect(out, &ring, &item.enter(&ring, level, elapsed));
                }
                self.extra = remaining;
                self.groups = groups;
                return receiver.and_then(|level| JetImpact::from_section(&item, level));
            };
            if groups > 0 && item.release.label.floor() > section.release.label.floor() {
                groups -= 1;
                item.shedding(out, &ring, elapsed);
            }
            previous = Some(ring);
            before = item.points;
            item = section;
        }
    }
}
