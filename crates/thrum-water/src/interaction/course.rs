//! The last straight reach of a hull already under way when the game begins.
//! Bound the estimate by water the centre actually could have crossed.
use thrum_water_model::Map;

pub(crate) struct Course {
    pub body: usize,
    pub current: [f64; 2],
    pub seconds: f64,
}

pub(crate) fn course(map: &Map, place: [f64; 2], velocity: [f64; 2]) -> Option<Course> {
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
