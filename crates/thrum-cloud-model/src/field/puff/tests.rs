use crate::{Field, Profile, Type};

#[test]
fn shape_extent_fits_each_mature_cell() {
    const DEPTH: [f64; 2] = [1450.0, 3800.0];
    // Subtracting a world-space centre from a puff's position can lose a
    // few ulps at the outer lattice sites.
    const ROUNDING_METRES: f64 = 1e-9;
    let weather = Profile {
        pitch: 4600.0,
        period: 1800.0,
        puff_fade: 300.0,
        puff_erosion: 0.85,
        detail_mean: 0.5,
        erosion: 0.61,
    };
    let kind = Type {
        base: 1600.0,
        depth: DEPTH,
        liquid_water: 0.00032,
        droplet_radius: 12e-6,
        deck: 0.0,
        profile: [0.25, 0.47],
    };
    let field = Field::new(39, weather, vec![kind; 2]).expect("fair field");
    for i in -5..=5 {
        for j in -5..=5 {
            let cell = field.cell(i, j, 0);
            let depth = DEPTH[0] + cell.depth * (DEPTH[1] - DEPTH[0]);
            let shape = field.shape(cell, DEPTH, 300.0);
            assert!(shape.spheres.len() > 1);
            for puff in shape.spheres {
                let [x, y, z] = puff.centre;
                let reach = (x - cell.centre[0]).hypot(z - cell.centre[1]) + puff.radius;
                let top = y + puff.radius;
                assert!(
                    reach <= cell.radius + ROUNDING_METRES,
                    "{i}, {j}: {reach} m"
                );
                assert!(top <= depth + ROUNDING_METRES, "{i}, {j}: {top} m");
            }
        }
    }
}

#[test]
fn simultaneous_rays_share_geometry_but_a_new_time_site_or_shape_rebuilds_it() {
    use super::clusters::{Key, Neighbourhoods};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let cache = Neighbourhoods::default();
    let fills = AtomicUsize::new(0);
    let sample = |key| {
        cache.evaluate(
            key,
            || {
                fills.fetch_add(1, Ordering::Relaxed);
                Vec::new()
            },
            |clusters| assert!(clusters.is_empty()),
        );
    };
    let key = Key {
        site: [-1, 0],
        time: 12.0,
        coverage: 0.6,
        share: 0.5,
        fade: 150.0,
    };
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| sample(key));
        }
    });
    assert_eq!(fills.load(Ordering::Relaxed), 1);
    for changed in [
        Key { time: 13.0, ..key },
        Key {
            coverage: 0.5,
            ..key
        },
        Key { share: 0.9, ..key },
        Key { fade: 160.0, ..key },
        Key {
            site: [255, 0],
            ..key
        },
    ] {
        sample(changed);
        sample(changed);
        sample(key);
    }
    assert_eq!(fills.load(Ordering::Relaxed), 11);
}
