//! Visible mirror receivers on graded water.
use super::super::{
    plane::{Level, LevelKey, PLANE_TOLERANCE, lattice_interval},
    visibility::GRID,
};
use crate::map_gpu::BODY_LIMIT;
use glam::DVec3;
use thrum_water_model::Map;

/// Intersect the clipped reach, refining against the level after joins. A chart
/// may slope through several planes. The map alone decides wet support and ownership.
pub(super) fn hit(
    map: &Map,
    charts: &[Option<[[f64; 2]; 2]>],
    eye: DVec3,
    ray: DVec3,
    mut closest: f64,
) -> Option<(usize, f64, f64)> {
    let mut result = None;
    for (id, bounds) in charts.iter().enumerate() {
        let Some([low, high]) = *bounds else {
            continue;
        };
        let Some((start, end)) = lattice_interval(low, high, eye, ray, 1.0, closest) else {
            continue;
        };
        let mut t = start;
        let mut previous: Option<(f64, f64)> = None;
        for _ in 0..6 {
            let at = eye + ray * t;
            let level = map.supported_row(id, [at.x, at.z]).level;
            let next = (level - eye.y) / ray.y;
            if (level - at.y).abs() <= 0.005 && next >= start && next <= end {
                let p = eye + ray * next;
                if let Some(wet) = map.sample([p.x, p.z])
                    && wet.body == id
                    && wet.depth > 0.0
                    && (wet.row.level - p.y).abs() <= 0.01
                {
                    closest = next;
                    result = Some((id, next, wet.row.level));
                }
                break;
            }
            // The plane estimate converges slowly on a grazing view along
            // the grade. A secant step solves a linear reach in two probes.
            let error = level - at.y;
            let refined = previous
                .and_then(|(old_t, old_error)| {
                    let delta = error - old_error;
                    (delta.abs() > 1e-10).then(|| t - error * (t - old_t) / delta)
                })
                .unwrap_or(next)
                .clamp(start, end);
            if (refined - t).abs() < 1e-9 {
                break;
            }
            previous = Some((t, error));
            t = refined;
        }
    }
    result
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "plane identity uses submitted GPU height bits"
)]
pub(super) fn band(levels: &mut Vec<Level>, body: usize, height: f64, eye: f64) -> usize {
    let step = 0.5;
    let plane = (height / step).round().min((eye / step).floor()) * step;
    let band = (plane as f32 + 0.0).to_bits() as usize;
    if let Some(index) = levels.iter().position(|level| {
        if level.key.hollows {
            return false;
        }
        if level.samples.is_empty() {
            // Fixed bucket boundaries do not depend on receiver traversal order.
            // A bucket follows its own river when the other reaches move.
            return level.key.body == body && level.key.band == band;
        }
        (level.height - height).abs() <= 0.48
    }) {
        return index;
    }
    let index = levels.len();
    levels.push(Level {
        key: LevelKey {
            body,
            band,
            hollows: false,
        },
        height: plane,
        pixels: 0,
        receivers: 0,
        sensitivity: 0.,
        samples: Vec::new(),
        has_film: false,
    });
    index
}

/// Only the foremost wet sheet can supply a height. The coarse bed
/// already clipped it. Transient opaque occlusion affects competition
/// for slots but cannot move the plane under a stationary observer.
pub(super) fn observe(
    levels: &mut Vec<Level>,
    permanent: usize,
    id: usize,
    height: f64,
    eye: f64,
    visible: bool,
    sensitivity: f64,
) {
    let index = band(levels, id, height, eye);
    let plane = &mut levels[index];
    plane.pixels += u32::from(visible);
    // A receiver sharing an open-water plane cannot move that plane.
    if index >= permanent {
        plane.receivers += 1;
        plane.sensitivity += sensitivity;
        let weight = if plane.sensitivity > 0. {
            sensitivity / plane.sensitivity
        } else {
            f64::from(plane.receivers).recip()
        };
        plane.height += (height - plane.height) * weight;
    }
}

// For a receiver at range r, moving the plane by dh changes the
// elevation angle by cos(elevation) dh/r. Its squared coefficient
// weights the least-squares fit. Accumulate over the whole view, so
// a distant surface covering few samples cannot switch an entire reach.
#[derive(Default, Clone, Copy)]
struct Fit {
    leader: usize,
    weight: f64,
    mean: f64,
    squared: f64,
}

pub(super) fn share(levels: &mut [Level], cells_per_radian: f64) {
    if levels.len() < 2 {
        return;
    }
    let mut fits = [Fit::default(); BODY_LIMIT];
    for (i, p) in levels.iter().enumerate() {
        let fit = &mut fits[p.key.body];
        if p.sensitivity <= 0. {
            continue;
        }
        if fit.weight == 0. || p.sensitivity > levels[fit.leader].sensitivity {
            fit.leader = i;
        }
        fit.weight += p.sensitivity;
        let delta = p.height - fit.mean;
        fit.mean += delta * (p.sensitivity / fit.weight);
        fit.squared += p.sensitivity * delta * (p.height - fit.mean);
    }
    let area = f64::from(GRID[0] * GRID[1]);
    for fit in fits {
        if fit.weight <= 0. {
            continue;
        }
        let (left, rest) = levels.split_at_mut(fit.leader);
        let (main, right) = rest.split_first_mut().expect("leading receiver");
        // Resolve a grade as the RMS deviation goes from a quarter
        // to half a selector cell. Also limit the shift of the
        // leading plane as a fraction of its vertical reach.
        let rms = cells_per_radian * (fit.squared / area).sqrt();
        let error = rms.max((main.height - fit.mean).abs() / PLANE_TOLERANCE);
        if error >= 0.5 {
            continue;
        }
        let u = (4. * error - 1.).max(0.);
        let spread = u * u * (3. - 2. * u);
        let height = |h: f64| fit.mean + spread * (h - fit.mean);
        main.height = height(main.height);
        for other in left.iter_mut().chain(right) {
            if other.key.body != main.key.body {
                continue;
            }
            other.height = height(other.height);
            if spread == 0. {
                main.receivers += other.receivers;
                main.pixels += other.pixels;
                other.pixels = 0;
                other.receivers = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_water_model::{Bed, Body, BodyKind, Chart, Profile, Stage};

    #[test]
    fn one_sample_on_a_distant_bend_cannot_switch_the_reflection() {
        for visible in [false, true] {
            for votes in [0, 1, 3, 7, 10] {
                let mut levels = Vec::new();
                for _ in 0..268 {
                    observe(&mut levels, 0, 0, -0.65, 0.94, true, 1. / 49.);
                }
                for _ in 0..votes {
                    observe(&mut levels, 0, 0, 0.14, 0.94, visible, 1. / 1024.);
                }
                // A single ray can see beyond the next rise too.
                observe(&mut levels, 0, 0, 0.88, 0.94, visible, 1. / 10000.);
                share(&mut levels, 16.);
                let selected = super::super::choose(&levels, [None; 2], 2);
                let plane = selected[0].unwrap();
                assert!((plane.height + 0.65).abs() < 0.002);
                assert_eq!(plane.pixels, 268 + if visible { votes + 1 } else { 0 });
                assert!(selected[1].is_none());
            }
        }
    }

    #[test]
    fn different_rivers_keep_their_own_views_and_zoom_resolves_a_second_reach() {
        let planes = |id, zoom, height| {
            let mut levels = Vec::new();
            for _ in 0..200 {
                observe(&mut levels, 0, 0, -0.7, 1., true, 1. / 49.);
            }
            for _ in 0..64 {
                observe(&mut levels, 0, id, height, 1., true, 1. / 256.);
            }
            share(&mut levels, zoom);
            levels
        };
        // Including two rivers in the same half-metre band.
        for h in [-0.35, 0.1] {
            let narrow = planes(1, 2., h);
            assert!((narrow[0].height + 0.7).abs() < 1e-12);
            assert!((narrow[1].height - h).abs() < 1e-12);
        }
        let mut last = 0.;
        for i in 1..=360 {
            let at = planes(0, f64::from(i) * 0.1, 0.1);
            let d = at[1].height - at[0].height;
            assert!(d >= last - 1e-12 && d - last < 0.015);
            assert_eq!(at[0].pixels + at[1].pixels, 264);
            last = d;
        }
        assert!((last - 0.8).abs() < 1e-12);
    }

    #[test]
    fn occlusion_ranks_visible_graded_receivers_without_shifting_their_plane() {
        let sample = |visible: [bool; 4]| {
            let mut levels = Vec::new();
            for (height, clear) in [-0.62, -0.5, -0.39, -1.1].into_iter().zip(visible) {
                observe(&mut levels, 0, 1, height, 1.2, clear, 1.);
            }
            levels
        };
        let open = sample([true; 4]);
        let occluded = sample([true, false, false, false]);
        for (lhs, rhs) in open.iter().zip(&occluded) {
            assert_eq!(lhs.height.to_bits(), rhs.height.to_bits());
        }
        assert_eq!(open[0].pixels, 3);
        assert_eq!(occluded[0].pixels, 1);
        assert_eq!(occluded[1].pixels, 0);
        let picked = super::super::choose(&occluded, [None; 2], 2);
        assert!(picked[0].is_some() && picked[1].is_none());
    }

    #[test]
    fn slope_votes_only_where_the_map_is_wet() {
        let footprint: Vec<bool> = (0..81)
            .map(|i| (1..8).contains(&(i % 9)) && (1..8).contains(&(i / 9)))
            .collect();
        let bed = Bed::new(
            [0.0; 2],
            2.0,
            [9; 2],
            footprint
                .iter()
                .map(|wet| if *wet { -1.0 } else { 6.0 })
                .collect(),
        )
        .expect("contained");
        let chart = Chart {
            footprint,
            levels: (0..81).map(|i| 2.0 + f64::from(i % 9) * 0.25).collect(),
            currents: vec![[0.0; 2]; 81],
            ends: vec![],
        };
        let map = Map::prepare(
            bed,
            vec![Body {
                name: "graded".into(),
                kind: BodyKind::Chart(chart),
                level: 0.0,
                stage: Stage {
                    min: 0.0,
                    max: 0.0,
                    value: 0.0,
                },
                fetch: 1.0,
                gains: [0.0; 4],
            }],
            Profile {
                margin_height: 0.0,
                swash_ratio: 0.0,
            },
        )
        .expect("river");
        let charts = [map.surface_bounds(0)];
        let eye = DVec3::new(1.0, 4.0, 8.0);
        let point = DVec3::new(8.0, 3.0, 8.0);
        let ray = (point - eye) / 10.0;
        let (body, t, height) = hit(&map, &charts, eye, ray, 100.0).expect("graded hit");
        assert!((height - 3.0).abs() < 0.01 && (t - 10.0).abs() < 0.01);
        assert!(hit(&map, &charts, eye, ray, 5.0).is_none());
        assert!(hit(&map, &charts, eye - DVec3::Z * 8.0, ray, 100.0).is_none());
        let mut levels = Vec::new();
        let first = band(&mut levels, body, height, eye.y);
        assert_eq!(first, band(&mut levels, body, height + 0.1, eye.y));
        assert_ne!(first, band(&mut levels, body, height - 1.0, eye.y));
    }
}
