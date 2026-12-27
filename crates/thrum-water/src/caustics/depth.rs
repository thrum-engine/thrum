//! Conservative depth support of the sunlit part of a surveyed bed.

use thrum_water_model::{BodyKind, Map};

/// A bed receiver samples in both the world column and the ray's window.
/// Both have to be inside, so only the bed below this square can contribute.
/// Shafts and diagnostic taps may need other points. See the caller.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "only finite coordinates inside the allocated lattice convert to indices"
)]
pub(super) fn rungs(map: &Map, origin: [f32; 2], side: u32, limit: u32) -> u32 {
    let bed = map.bed();
    let (start, spacing, size) = bed.lattice();
    let mut bounds = [0..0, 0..0];
    for axis in 0..2 {
        let first = (f64::from(origin[axis]) - start[axis]) / spacing;
        let last = (f64::from(origin[axis]) + f64::from(side) - start[axis]) / spacing;
        if !(first >= 0. && last.ceil() < f64::from(u32::try_from(size[axis]).unwrap_or_default()))
        {
            return limit;
        }
        // Include all four supports of every bilinear cell on the border.
        bounds[axis] = first.floor() as usize..last.ceil() as usize + 1;
    }
    let [x, z] = bounds;
    // A dense survey must not turn a saved rung into a costly CPU scan.
    if x.len().saturating_mul(z.len()) > 4096 {
        return limit;
    }
    let mut high = f64::NEG_INFINITY;
    for body in (0..).map_while(|i| map.body(i)) {
        match body.kind {
            BodyKind::Sea | BodyKind::Basin { .. } => {
                high = high.max(body.level + body.stage.value);
            }
            BodyKind::Chart(_) | BodyKind::Hollows(_) => return limit,
        }
    }
    let mut depth = 0.0_f64;
    for row in z {
        let off = row * size[0];
        let lowest = bed.heights()[off + x.start..off + x.end]
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        depth = depth.max(high - lowest);
    }
    // A small vertical guard for raster and interpolation error. Rung i
    // is at .25 * sqrt(2)^i metres. Keep the bracketing upper rung too.
    let squared = (4.0 * (depth + 0.05)).powi(2);
    (5..limit)
        .find(|&n| f64::from(1u32 << (n - 1)) >= squared)
        .unwrap_or(limit)
}

#[cfg(test)]
mod tests {
    use super::rungs;
    use thrum_water_model::{Bed, Body, BodyKind, Map, Profile, Stage};

    #[test]
    fn only_unreachable_rungs_under_a_survey_can_sleep() {
        let mut heights = vec![-0.625; 33 * 33];
        heights[20 * 33 + 18] = -7.;
        let bed = Bed::new([0.; 2], 1., [33; 2], heights).unwrap();
        let body = Body {
            name: "Shelf".into(),
            kind: BodyKind::Sea,
            level: 0.,
            stage: Stage {
                min: 0.,
                value: 0.,
                max: 1.,
            },
            gains: [0.; 4],
            fetch: 800.,
        };
        let mut map = Map::prepare(
            bed,
            vec![body],
            Profile {
                margin_height: 0.3,
                swash_ratio: 0.7,
            },
        )
        .unwrap();
        // Five layers bracket 0.25 to 1 m. Include a deep corner just
        // outside the footprint if it can influence a bilinear sample.
        assert_eq!(rungs(&map, [1., 1.], 18, 13), 5);
        assert_eq!(rungs(&map, [1., 1.1], 18, 13), 11);
        assert_eq!(rungs(&map, [1., 1.1], 18, 7), 7);
        assert_eq!(rungs(&map, [-0.01, 1.], 18, 13), 13);
        assert_eq!(rungs(&map, [1., 15.], 18, 13), 13);
        map.set_stage(0, 1.).unwrap();
        assert_eq!(rungs(&map, [1., 1.], 18, 13), 7);
    }
}
