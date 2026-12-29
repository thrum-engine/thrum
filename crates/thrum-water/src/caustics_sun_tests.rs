use super::{Profile, Water};
use std::sync::{Arc, Mutex, atomic::Ordering};
use thrum_sea_model::Spectrum;
use thrum_water_model::{Bed, Body, BodyKind, Map, Stage};

#[test]
fn caustics_direct_sun_handle_defaults_true_and_shares_lock_free_updates() {
    let map = Map::prepare(
        Bed::new([-4.0; 2], 4.0, [2, 2], vec![-2.0; 4]).expect("bed"),
        vec![Body {
            name: "lake".into(),
            kind: BodyKind::Sea,
            level: 0.0,
            stage: Stage {
                min: 0.0,
                max: 0.0,
                value: 0.0,
            },
            fetch: 100.0,
            gains: [1.0; 4],
        }],
        thrum_water_model::Profile {
            margin_height: 0.1,
            swash_ratio: 0.7,
        },
    )
    .expect("map");
    let water = Water::new(
        Arc::new(Mutex::new(map)),
        0,
        Spectrum::still(),
        Profile::default(),
    )
    .expect("water");
    let handle = water.caustics_direct_sun();
    assert!(handle.load(Ordering::Relaxed));
    handle.store(false, Ordering::Relaxed);
    assert!(!water.caustics_direct_sun().load(Ordering::Relaxed));
    water.set_caustics_direct_sun(true);
    assert!(handle.load(Ordering::Relaxed));
}
