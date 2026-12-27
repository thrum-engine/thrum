//! Coarse load-bearing envelope. The rings include the horizontal
//! transitions at the hips and shoulders, without hidden internal lids.
use super::Column;
use glam::DVec2;
use thrum_water_model::{BodyMotion, Surface, WaterLoad};

pub(super) fn load(heading: DVec2, velocity: DVec2, water: &Column) -> WaterLoad {
    // Metres relative to the bed at the query. A symmetric pair of legs,
    // trunk and head displaces 76 litres at full immersion.
    let section = |base: f64, width: f64, area: f64| {
        let fore = heading * (0.5 * area / width);
        let side = heading.perp() * (0.5 * width);
        [-fore - side, fore - side, fore + side, side - fore].map(|p| [p.x, base, p.y])
    };
    let legs = section(0., 0.24, 0.028);
    let hips = section(0.90, 0.24, 0.028);
    let waist = section(0.90, 0.39, 0.073);
    let shoulders = section(1.51, 0.39, 0.073);
    let neck = section(1.51, 0.18, 0.026);
    let head = section(1.75, 0.18, 0.026);
    let motion = BodyMotion {
        velocity: [velocity.x, 0., velocity.y],
        ..BodyMotion::default()
    };
    let mut surface = Surface {
        wet: water.depth > 0.,
        ..Surface::default()
    };
    surface.sample.height = water.depth;
    surface.sample.velocity = water.velocity;
    surface.sample.slope = water.slope;
    let mut load = WaterLoad::default();
    let mut quad = |[a, b, c, d]: [[f64; 3]; 4]| {
        load.add_face(motion, [a, b, c], [0.; 2], &surface);
        load.add_face(motion, [c, d, a], [0.; 2], &surface);
    };
    quad(legs);
    for [bottom, top] in [legs, hips, waist, shoulders, neck, head].array_windows() {
        for i in 0..4 {
            let j = (i + 1) % 4;
            quad([bottom[i], top[i], top[j], bottom[j]]);
        }
    }
    quad([head[3], head[2], head[1], head[0]]);
    load
}
