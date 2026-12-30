//! One active path, its routed columns and the share delivered to the pool.
use super::runoff::Runoff;
use thrum_water_model::{FallSegment, Map, PathPoint, Plunge, SheetProfile};

pub(super) const COLUMNS: usize = 12;
pub(crate) struct Segment {
    pub(super) data: FallSegment,
    pub(super) plunge: Option<Plunge>,
    pub(super) bottom: PathPoint,
    pub(super) tongue: Option<PathPoint>,
    pub(super) bends: Option<Box<[Option<Runoff>; COLUMNS + 1]>>,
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

    // Integrate momentum and head over part of the measured lip. End
    // columns have half weight so adjacent pieces share a column exactly.
    // A trapped column delivers neither momentum nor work to the pool.
    #[expect(clippy::cast_precision_loss, reason = "bounded column count")]
    pub(super) fn arrival(&self, piece: usize, pieces: usize) -> Option<Plunge> {
        let mut result = self.plunge?;
        let span = COLUMNS / pieces;
        let start = span * piece;
        let end = start + span;
        let [a, b] = self.data.lip.map(glam::DVec2::from_array);
        let straight =
            |part: f64| (glam::DVec2::from_array(result.place) + (b - a) * (part - 0.5)).to_array();
        let Some(paths) = self.bends.as_deref() else {
            result.place = straight((piece as f64 + 0.5) / pieces as f64);
            return Some(result);
        };
        let mut flow = 0.0;
        let mut centre = glam::DVec2::ZERO;
        let mut time = 0.0;
        let mut vertical = 0.0;
        let mut head = 0.0;
        for (i, path) in paths[start..=end].iter().enumerate() {
            let f = (start + i) as f64 / COLUMNS as f64;
            let weight = if i == 0 || i == span { 0.5 } else { 1.0 };
            let mut foot = result;
            if let Some(path) = path {
                let Some(hit) = path.arrival(foot) else {
                    continue;
                };
                foot = hit;
            } else {
                foot.place = straight(f);
            }
            centre += glam::DVec2::from_array(foot.place) * weight;
            time += foot.time * weight;
            vertical += foot.normal_speed * weight;
            head += foot.drop * weight;
            flow += weight;
        }
        if flow == 0.0 {
            return None;
        }
        result.place = (centre / flow).to_array();
        result.time = time / flow;
        result.normal_speed = vertical / span as f64;
        result.drop = head / span as f64;
        Some(result)
    }
}
