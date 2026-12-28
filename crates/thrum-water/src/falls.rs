use std::sync::Arc;

use thrum_render::contribution::{QualityInvalidation, QualityKnob, QualitySettings};
use thrum_water_model::{
    Below, FallSamples, FallSegment, Map, PathPoint, Plunge, PlungeProfile, SheetProfile,
};

mod plunge;
mod release;
mod rocks;
mod runoff;
mod sheet;
pub(crate) use plunge::{Plunges, Source};
pub(super) use sheet::{Sheet, declaration};

pub(super) const SPACING: &str = "river.fall_path_spacing";

/// Physical settings used by the falling water and the plunge it drives.
#[derive(Clone, Copy, Debug, Default)]
pub struct FallsProfile {
    /// Breakup and tear thresholds for the sheet.
    pub sheet: SheetProfile,
    /// Submerged air and wave shares. The scene supplies the runtime tick length.
    pub plunge: PlungeProfile,
}

impl FallsProfile {
    pub(super) fn valid(self) -> bool {
        [
            self.sheet.breakup,
            self.sheet.breakup_exponent,
            self.sheet.tear,
            self.plunge.foam_cell,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v > 0.0)
            && [self.plunge.air_share, self.plunge.wave_share]
                .into_iter()
                .all(|v| (0.0..=1.0).contains(&v))
    }
}

pub(super) struct Falls {
    pub records: Arc<[(usize, FallSamples)]>,
    pub profile: FallsProfile,
    pub quality: QualitySettings,
    pub receiver_mask: u32,
    rocks: Option<Arc<rocks::Rocks>>,
}

impl Falls {
    // Interpolated maps can share a revision within one tick even when
    // receiving stages and launch conditions differ.
    fn levels<'a>(&'a self, map: &'a Map) -> impl Iterator<Item = u64> + 'a {
        (0..)
            .map_while(|i| map.body(i))
            .map(|body| body.stage.value.to_bits())
            .chain(self.records.iter().map(|(id, _)| map.gauge(*id).to_bits()))
    }

    pub(super) fn same_paths(&self, a: &Map, b: &Map) -> bool {
        a.query_revision() == b.query_revision() && self.levels(a).eq(self.levels(b))
    }

    pub(super) fn new(
        records: Vec<(usize, FallSamples)>,
        profile: FallsProfile,
        map: &Map,
    ) -> Self {
        let mut receiver_mask = 0;
        for (_, samples) in &records {
            for fall in samples.gauges().iter().flat_map(|&gauge| samples.at(gauge)) {
                for segment in &fall.segments {
                    let (Below::Body(name) | Below::Reach(name)) = &segment.below;
                    if let Some(body) = (0..crate::map_gpu::BODY_LIMIT)
                        .find(|&body| map.body(body).is_some_and(|row| row.name == *name))
                    {
                        receiver_mask |= 1 << body;
                    }
                }
            }
        }
        let receiving = receiver_mask;
        for id in 0..crate::map_gpu::BODY_LIMIT {
            if receiving & (1 << id) != 0
                && let Some(body) = map.body(id)
                && let thrum_water_model::BodyKind::Chart(chart) = &body.kind
            {
                for end in chart.ends.iter().filter(|end| end.mouth && !end.is_brink()) {
                    receiver_mask |= 1 << end.body;
                }
            }
        }
        Self {
            records: records.into(),
            profile,
            receiver_mask,
            rocks: None,
            quality: QualitySettings::new(vec![QualityKnob {
                name: SPACING.into(),
                effect: "Spacing along the waterfall sheet, millimetres",
                value: 200,
                range: 100..=1200,
                invalidation: QualityInvalidation::None,
                governor_steps: Some([200, 300, 450]),
            }])
            .expect("fall path spacing"),
        }
    }
}

pub(super) struct Segment {
    pub data: FallSegment,
    pub plunge: Option<Plunge>,
    pub bottom: PathPoint,
    pub tongue: Option<PathPoint>,
    bends: Option<Box<sheet::Bends>>,
}

impl Segment {
    pub(super) fn new(
        data: FallSegment,
        above: &str,
        map: &Map,
        profile: SheetProfile,
    ) -> Option<Self> {
        let plunge = data.plunge(&profile, |place| {
            let water = map.sample(place)?;
            let body = map.body(water.body)?;
            (water.depth > 0.0 && body.name != above).then_some(water.row.level)
        });
        let bottom = plunge.map_or_else(
            || *data.path.last().expect("stored fall path"),
            |impact| {
                let k = data
                    .path
                    .partition_point(|point| point.distance < impact.distance)
                    .clamp(1, data.path.len() - 1);
                let [a, b] = [data.path[k - 1], data.path[k]];
                let fraction = (impact.distance - a.distance) / (b.distance - a.distance).max(1e-9);
                PathPoint {
                    place: impact.place,
                    height: (b.height - a.height).mul_add(fraction, a.height),
                    time: impact.time,
                    distance: impact.distance,
                }
            },
        );
        let lip = data.path[0];
        let path_direction = data.path.iter().skip(1).find_map(|point| {
            (glam::DVec2::from_array(point.place) - glam::DVec2::from_array(lip.place))
                .try_normalize()
        });
        let tongue = path_direction.and_then(|direction| {
            let cell = map.bed().lattice().1;
            [0.20, 0.45, 0.70, 1.0, 1.35]
                .into_iter()
                .find_map(|offset| {
                    let distance = cell * offset;
                    let place =
                        (glam::DVec2::from_array(lip.place) - direction * distance).to_array();
                    let water = map.sample(place)?;
                    (water.depth > 0.0 && map.body(water.body)?.name == above).then_some(
                        PathPoint {
                            place,
                            height: water.row.level - 0.005,
                            time: -distance / data.launch_speed.max(0.02),
                            distance: -distance,
                        },
                    )
                })
        });
        (data.discharge > 0.0 && bottom.distance > 0.0).then_some(Self {
            data,
            plunge,
            bottom,
            tongue,
            bends: None,
        })
    }
}

impl crate::Water {
    /// Set solid surfaces on the way from a waterfall lip to the pool.
    /// The triangles are in world metres and may use either winding.
    /// Supply the static contact geometry after enabling the falls and
    /// before preparing the water. An empty set restores free flight.
    /// Keep the returned survey to wet the same surfaces on fixed ticks.
    ///
    /// # Errors
    /// Requires unprepared falls and finite triangle coordinates.
    pub fn set_fall_obstacles(
        &mut self,
        triangles: impl IntoIterator<Item = [[f32; 3]; 3]>,
    ) -> Result<FallContacts, crate::WaterError> {
        if self.prepared.is_some() {
            return Err(crate::WaterError::InvalidFalls);
        }
        let falls = self.falls.as_mut().ok_or(crate::WaterError::InvalidFalls)?;
        let rocks = rocks::Rocks::new(triangles)?;
        falls.rocks = (!rocks.is_empty()).then(|| Arc::new(rocks));
        Ok(FallContacts {
            rocks: falls.rocks.clone(),
            records: Arc::clone(&falls.records),
            sheet: falls.profile.sheet,
        })
    }
}

fn active<'a>(falls: &'a Falls, map: &'a Map) -> impl Iterator<Item = Vec<Segment>> + 'a {
    paths(
        &falls.records,
        falls.profile.sheet,
        falls.rocks.as_deref(),
        map,
    )
}

/// The same static geometry and fall records used by the water. A
/// game can ask where the water touches a solid without a GPU readback.
pub struct FallContacts {
    rocks: Option<Arc<rocks::Rocks>>,
    records: Arc<[(usize, FallSamples)]>,
    sheet: SheetProfile,
}

impl FallContacts {
    /// Visit wet points, as world XYZ and wetting radius in metres.
    /// This samples the support under the stream, including any ledge
    /// downstream of its first strike. Samples overlap. Combine coverage
    /// by maximum. They are not additional sources of water.
    ///
    /// Call on the same map when the gauge or receiving level changes.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "metres for presentation and a bounded column count"
    )]
    pub fn wet_points(&self, map: &Map, mut visit: impl FnMut([f32; 3], f32)) {
        let Some(rocks) = self.rocks.as_deref() else {
            return;
        };
        for source in paths(&self.records, self.sheet, Some(rocks), map).flatten() {
            if let Some(bends) = source.bends {
                let [a, b] = source.data.lip.map(glam::DVec2::from_array);
                let half = 0.5 * a.distance(b) as f32 / (bends.len() - 1) as f32;
                for bent in bends.iter().flatten() {
                    let speed = bent.spray.velocity.dot(bent.normal);
                    let head = speed * speed / 19.62;
                    let radius = half + (0.25 * head).min(0.38);
                    for p in bent.support() {
                        visit(p.to_array(), radius);
                    }
                }
            }
        }
    }
}

fn paths<'a>(
    records: &'a [(usize, FallSamples)],
    profile: SheetProfile,
    rocks: Option<&'a rocks::Rocks>,
    map: &'a Map,
) -> impl Iterator<Item = Vec<Segment>> + 'a {
    records
        .iter()
        .filter(|(id, _)| map.river(*id).is_some())
        .flat_map(move |(id, samples)| samples.at(map.gauge(*id)))
        .map(move |fall| {
            let mut segments: Vec<_> = fall
                .segments
                .into_iter()
                .filter_map(|data| Segment::new(data, &fall.above, map, profile))
                .collect();
            if let Some(rocks) = rocks {
                sheet::route(&mut segments, rocks, profile);
            }
            segments
        })
}
