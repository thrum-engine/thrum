//! The last straight reach of a hull already under way when the game begins.
//! Bound the estimate by water the centre actually could have crossed.
use thrum_water_model::Map;

pub(crate) struct Course {
    pub body: usize,
    pub current: [f64; 2],
    pub seconds: f64,
}

pub(crate) fn estimate(map: &Map, place: [f64; 2], velocity: [f64; 2]) -> Option<Course> {
    let speed = velocity[0].hypot(velocity[1]);
    if !speed.is_finite() || speed == 0. {
        return None;
    }
    let here = map.wet_sample(place)?;
    let [x, z] = here.row.current;
    // The whitewater threshold also keeps noise around a common drift
    // out of the initial estimate. Normal forcing takes over immediately.
    if (velocity[0] - x).hypot(velocity[1] - z) <= 0.22 {
        return None;
    }
    // A rise time and a half for bubbles, within the fine stock window.
    // On a fine bed shorten the reach rather than skipping a cell.
    let stride = (0.5 * map.bed().lattice().1).min(0.25);
    let step = (stride / speed).min(3.6);
    let mut seconds = 0.;
    for i in 1..=112 {
        let age = (f64::from(i) * step).min(3.6);
        let point = [place[0] - age * velocity[0], place[1] - age * velocity[1]];
        if map.wet_sample(point).is_none_or(|s| s.body != here.body) {
            break;
        }
        seconds = age;
        if seconds >= 3.6 {
            break;
        }
    }
    (seconds > 0.).then_some(Course {
        body: here.body,
        current: [x, z],
        seconds,
    })
}

// A launch under way brings the translation of that reference volume,
// without extending its instantaneous damping force into the past.
pub(super) struct Underway {
    pub place: [f64; 2],
    pub axis: [f64; 2],
    pub footprint: [f64; 2],
    pub spread: f64,
    pub reference: f64,
    pub velocity: [f64; 2],
    pub seconds: f64,
}

pub(super) fn underway(page: &super::Page, map: &Map) -> Vec<Underway> {
    page.bodies
        .iter()
        .filter_map(|body| {
            let load = page.planes.get(&body.id)?;
            let reference = body.force - load.excess;
            if reference <= 0. || !reference.is_finite() {
                return None;
            }
            let course = estimate(map, body.place, load.velocity)?;
            let (sin, cos) = body.heading.sin_cos();
            Some(Underway {
                place: body.place,
                axis: [cos, sin],
                footprint: body.footprint,
                spread: load.spread,
                reference,
                velocity: load.velocity,
                seconds: course.seconds,
            })
        })
        .collect()
}

impl Underway {
    // Limit the earlier centre to the interior of this periodic window.
    // The edge already damps the waves that travel out afterwards.
    pub(super) fn duration(&self, local: [f32; 2], metres: f32) -> Option<f64> {
        let mut seconds = self.seconds;
        for (x, v) in local.into_iter().zip(self.velocity) {
            if v == 0. {
                continue;
            }
            let cells = if v > 0. {
                x
            } else {
                super::GRID_WIDTH as f32 - x
            };
            let distance = f64::from(cells * metres) - self.footprint[0].max(self.footprint[1]);
            seconds = seconds.min(distance / v.abs());
        }
        (seconds >= 1e-4).then_some(seconds)
    }
}
