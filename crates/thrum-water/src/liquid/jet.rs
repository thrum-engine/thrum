//! Free-stream skins follow the releases accepted by the flow solve.
//! The oldest visible release either ends in air or has just landed.
mod impact;
use super::Vertex;
use glam::Vec3;
pub use impact::JetImpact;
use std::f32::consts::TAU;
use thrum_water_model::{GRAVITY, JET_SIDES as N, JetInlet};

/// One cross-section of a free jet. Origin and velocity are at release,
/// in world axes. The observer supplies the age at the displayed time.
#[derive(Clone, Copy, Debug, Default)]
pub struct JetRelease {
    /// Centre of the opening in world metres.
    pub origin: [f32; 3],
    /// Initial velocity in m/s.
    pub velocity: [f32; 3],
    /// Wet area represented by the accepted transfer, m².
    pub area_m2: f64,
    /// Integrated [JetInlet::label_rate] at birth, in units of 2A/P.
    pub label: f64,
    /// Time since release, seconds.
    pub age: f64,
}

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

type Ring = [Vec3; N];

impl JetRelease {
    fn interpolate(self, other: Self, label: f64) -> Self {
        let t = (label - self.label) / (other.label - self.label);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "unit fraction of a release interval"
        )]
        let alpha = t as f32;
        let v0 = Vec3::from_array(self.velocity);
        let v1 = Vec3::from_array(other.velocity);
        let velocity = v0.lerp(v1, alpha);
        let flow0 = self.area_m2 * f64::from(v0.length());
        let flow1 = other.area_m2 * f64::from(v1.length());
        Self {
            origin: Vec3::from_array(self.origin)
                .lerp(Vec3::from_array(other.origin), alpha)
                .to_array(),
            velocity: velocity.to_array(),
            area_m2: (flow0 + t * (flow1 - flow0)) / f64::from(velocity.length()),
            age: self.age + t * (other.age - self.age),
            label,
        }
    }
}

#[cfg(test)]
mod tests;

struct Section {
    release: JetRelease,
    inlet: JetInlet,
    centre: Vec3,
    velocity: Vec3,
    points: Ring,
    slot: bool,
}

impl Section {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "local flight in display precision"
    )]
    fn new(port: &FreeJet, release: JetRelease) -> Option<Self> {
        if !release.label.is_finite()
            || !release.age.is_finite()
            || release.age < 0.
            || !release.origin.iter().all(|n| n.is_finite())
        {
            return None;
        }
        let launch = Vec3::from_array(release.velocity);
        let speed = f64::from(launch.length());
        let inlet = JetInlet::new(release.area_m2, speed, port.width).ok()?;
        let age = release.age as f32;
        let gravity = Vec3::NEG_Y * GRAVITY as f32;
        let velocity = launch + gravity * age;
        let tangent = velocity.try_normalize()?;
        let across = Vec3::from_array(port.across);
        let right = (across - across.dot(tangent) * tangent).try_normalize()?;
        let normal = tangent.cross(right);
        let mut centre = Vec3::from_array(release.origin) + (launch + velocity) * (0.5 * age);
        if port.wander {
            let [u, v] = inlet.offset(release.label, release.age);
            centre += right * u as f32 + normal * v as f32;
        }
        let points = inlet
            .section(release.label, release.age, f64::from(velocity.length()))
            .map(|[u, v]| centre + right * u as f32 + normal * v as f32);
        Some(Self {
            release,
            inlet,
            centre,
            velocity,
            points,
            slot: port.width.is_some(),
        })
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "local displacements and dimensionless material labels"
    )]
    fn skin(&self, before: &Ring, after: &Ring, dt: f32) -> [Vertex; N] {
        let r = self.release;
        let t = dt.min(r.age as f32);
        let delta = (self.velocity + Vec3::Y * (0.5 * GRAVITY as f32 * t)) * t;
        let turbulence = self.inlet.spectrum(r.age).map(|v| v as f32);
        let smear = 2. * self.inlet.spread(r.age) as f32;
        let tangent = self.velocity.normalize();
        let width = (self.points[0] - self.points[N / 2]).normalize_or_zero();
        std::array::from_fn(|i| {
            let p = self.points[i];
            let across = self.points[(i + 1) % N] - self.points[(i + N - 1) % N];
            let radial = p - self.centre;
            let outward = across
                .cross(tangent)
                .normalize_or(radial.normalize_or_zero());
            // A transverse normal alone makes every lengthwise fold
            // invisible. Both slopes belong to the same moving skin.
            let slope = across.cross(after[i] - before[i]).normalize_or(outward);
            let normal = if slope.dot(outward) > 0. {
                slope
            } else {
                outward
            };
            let thickness = if self.slot {
                let opposite = self.points[(N - i) % N];
                let flat = (p - opposite).dot(outward).abs();
                let edge = (self.points[N / 4] - self.points[3 * N / 4]).length();
                flat.max(0.5 * edge)
            } else {
                2. * radial.dot(outward).abs()
            };
            let edge = outward.dot(width).powi(2).min(1.);
            let folded = 1. - normal.dot(outward).clamp(0., 1.);
            let mix = smear / (smear + thickness).max(1e-6);
            let broken = turbulence[1].min(1.) * turbulence[0] / (turbulence[0] + 1.);
            let air = if self.slot {
                mix * broken * folded.max(edge)
            } else {
                0.
            };
            Vertex {
                position: p.to_array(),
                normal: normal.to_array(),
                thickness,
                aeration: air,
                curved: if self.slot { 2. - edge } else { 1. },
                displacement: delta.to_array(),
                material: [TAU * i as f32 / N as f32, -(r.label as f32)],
                turbulence,
            }
        })
    }

    // The flight solver lands the centre. The upper shore of an oblique
    // section is then still in air. Continue the incident flow until the
    // last point crosses the receiver. Its depth trims the submerged skin.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "metre offsets in display space"
    )]
    fn enter(&self, ring: &[Vertex; N], level: f32, elapsed: f32) -> [Vertex; N] {
        let highest = self.points.iter().map(|p| p.y).fold(level, f32::max);
        let h = highest - level;
        let g = GRAVITY as f32;
        let speed = (self.velocity.y * self.velocity.y + 2. * g * h).sqrt();
        let age = if self.velocity.y > 0. {
            (speed + self.velocity.y) / g
        } else {
            2. * h / (speed - self.velocity.y).max(1e-6)
        };
        let delta = age * (self.velocity - 0.5 * g * age * Vec3::Y);
        let step = self.velocity - g * (age - 0.5 * elapsed) * Vec3::Y;
        let label = self.release.label - f64::from(age) * self.inlet.label_rate();
        ring.map(|mut p| {
            p.position = (Vec3::from_array(p.position) + delta).to_array();
            p.displacement = (elapsed * step).to_array();
            p.material[1] = -(label as f32);
            p
        })
    }

    // Only a protrusion that can pay for its new free surface can
    // separate. Spend at most one turnover's transverse energy per
    // unit mass. These drops sample the stream's visual coverage.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "bounded local radius and velocity"
    )]
    fn shedding(&self, out: &mut Vec<Vertex>, ring: &[Vertex; N], dt: f32) {
        let [we, age] = self.inlet.spectrum(self.release.age).map(|v| v as f32);
        if age <= 1. || we <= 6. {
            return;
        }
        let rms = self.inlet.fluctuation() as f32;
        let length = we * thrum_water_model::CAPILLARY_COEFFICIENT as f32 / (rms * rms);
        let speed = rms * (1. - 6. / we).sqrt();
        let elapsed = self.release.age as f32 * (1. - 1. / age);
        for j in 0..3 {
            let strip = &ring[j * N / 3..(j + 1) * N / 3];
            let distance =
                |v: &Vertex| (Vec3::from_array(v.position) - self.centre).length_squared();
            let lead = strip
                .iter()
                .max_by(|a, b| distance(a).total_cmp(&distance(b)))
                .expect("angular sector");
            let n = Vec3::from_array(lead.normal);
            let kick = n * speed;
            let position = Vec3::from_array(lead.position) + kick * elapsed;
            super::Droplet {
                centre: position.to_array(),
                velocity: (self.velocity + kick).to_array(),
                radius: length,
                aeration: 0.,
            }
            .spray(out, dt.min(elapsed));
        }
    }
}

fn connect(out: &mut Vec<Vertex>, front: &[Vertex; N], back: &[Vertex; N]) {
    for i in 0..N {
        let j = (i + 1) % N;
        let close = |mut p: Vertex| {
            if j == 0 && p.curved >= 1. {
                p.material[0] = TAU;
            }
            p
        };
        let end = close(front[j]);
        out.extend([front[i], end, back[i], end, close(back[j]), back[i]]);
    }
}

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
            .map(|p| Section::new(self, p));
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
