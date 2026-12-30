use super::{Foam, Settings};
use thrum_test_support::{record, records};

// A hull is a nested record, so the reflection compares its size and holds no scalar kind for it.
impl records::Kind for super::settings::HullRecord {
    const KIND: Option<records::RecordScalar> = None;
}

#[test]
fn foam_settings_match_the_shader_layout() {
    // The submitted-frame browser probe reads these without Rust reflection.
    // Keep the footer locatable as the two arrays of sources grow.
    assert_eq!(std::mem::offset_of!(Settings, banks), 64);
    assert_eq!(std::mem::offset_of!(Settings, time_wind), 80);
    assert_eq!(
        std::mem::offset_of!(Settings, window),
        size_of::<Settings>() - 32
    );
    let source = crate::records::SURFACE_FIELD.to_owned()
        + crate::flow::UNIFORM_CARRIAGE
        + &Foam::source(true, true);
    records::named(
        "foam sampling shader",
        &source,
        &[record!(
            Settings as "FoamSettings",
            origins,
            banks,
            time_wind,
            camera,
            jacobian_variance,
            long_bounds,
            hulls,
            components,
            strikes,
            release,
            tracks,
            window,
            hold,
        )],
    );
}

#[test]
fn a_new_batch_can_arrive_while_the_previous_collisions_start_to_foam() {
    use super::{IMPACT_LIMIT, impacts::Impacts};
    use bytemuck::Zeroable;
    let batch = |tick| {
        let mut kick = crate::interaction::Kick::impact(
            thrum_water_model::Impulse {
                id: 2,
                tick,
                place: [0.; 2],
                radius: 0.3,
                vertical: 12.,
            },
            8.,
        );
        kick.remaining = Some(0.25);
        [kick; IMPACT_LIMIT]
    };
    let mut previous = Impacts::default();
    let mut new = Impacts::default();
    let mut settings = Settings::zeroed();
    // Display tick 5.5 when the latest endpoint is 6.
    settings.window[3] = 0.125_f32.to_bits();
    previous.stage(&new, false, &batch(5));
    assert_eq!(previous.release(&mut settings, 5, 1.125, 0.25), 0);
    for _ in 0..2 {
        new.stage(&previous, false, &batch(6));
        assert_eq!(new.release(&mut settings, 6, 1.375, 0.25), IMPACT_LIMIT);
        assert!(
            settings
                .release
                .iter()
                .all(|row| row[0].to_bits() == 1.1875_f32.to_bits())
        );
        assert_eq!(new.dropped, 0);
    }
    previous.stage(&new, false, &[]);
    assert_eq!(
        previous.release(&mut settings, 7, 1.625, 0.25),
        IMPACT_LIMIT
    );
    assert!(
        settings
            .release
            .iter()
            .all(|row| row[0].to_bits() == 1.4375_f32.to_bits())
    );
    assert_eq!(previous.dropped, 0);
}

#[test]
fn held_contacts_survive_discard_and_keep_distinct_spray_slots() {
    use super::{IMPACT_LIMIT, impacts::Impacts};
    use bytemuck::Zeroable;
    let hit = |tick, id| {
        crate::interaction::Kick::impact(
            thrum_water_model::Impulse {
                id,
                tick,
                place: [6.0, 2.0],
                vertical: 12.0,
                radius: 0.3,
            },
            2. * f64::from(u32::try_from(id).expect("test ID")),
        )
    };
    let mut settings = Settings::zeroed();
    let mut a = Impacts::default();
    let mut b = Impacts::default();
    b.stage(&a, false, &[hit(5, 2), hit(5, 3)]);
    // Do not submit a first attempt that also included a tick-six impact.
    a.stage(&b, false, &[hit(6, 4)]);
    assert_eq!(a.release(&mut settings, 6, 1.5, 0.25), 3);
    let first = settings.release;
    a.stage(&b, false, &[hit(6, 4)]);
    assert_eq!(a.release(&mut settings, 6, 1.5, 0.25), 3);
    assert_eq!(settings.release, first);
    assert_eq!(
        settings.release[..3],
        [[1.25, 2., 0., 4.], [1.25, 3., 1., 6.], [1.5, 4., 2., 8.]]
    );
    b.stage(&a, false, &[hit(7, 5)]);
    assert_eq!(b.release(&mut settings, 7, 1.75, 0.25), 1);
    assert_eq!(settings.release[0], [1.75, 5., 3., 10.]);
    a.stage(&b, false, &[hit(8, 6); IMPACT_LIMIT - 1]);
    b.stage(&a, false, &[hit(9, 7), hit(9, 8)]);
    assert_eq!(b.release(&mut settings, 9, 2.25, 0.25), IMPACT_LIMIT);
    assert_eq!(b.dropped, 1);
    assert_eq!(settings.release[IMPACT_LIMIT - 1], [2.25, 7., 3., 14.]);
    a.stage(&b, false, &[hit(10, 9)]);
    b.stage(&a, true, &[]);
    assert_eq!(b.release(&mut settings, 1, 0.25, 0.25), 0);
    assert_eq!(settings.hold[3], 0.0);
}
