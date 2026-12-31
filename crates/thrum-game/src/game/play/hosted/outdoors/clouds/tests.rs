use crate::Weather;
use thrum_cloud_model::{Density, Field, HeapedForm};

use super::*;
use crate::num;

/// The share of the sky above 3 degrees that this weather hides, over many places and times.
///
/// Every ray starts somewhere else, so a few hundred of them stand for the whole sky.
fn hidden(field: &Field, weather: &Weather) -> f64 {
    const RAYS: u32 = 240;
    let shown = weather.shown(false);
    let parameters = Parameters {
        coverage: step(shown.coverage),
        kind: step(shown.kind),
        wind: [0.0; 2],
        time_scale: 1.0,
        tower: None,
    };
    let lowest = 3.0_f64.to_radians().sin();
    let hides = |ray: u32| {
        let ray = f64::from(ray);
        let state = State::at(0, parameters, [0.0; 2], [0.0; 2], 211.0 * ray).unwrap();
        let from = [ray * 7300.0, (ray * 0.618).fract() * 90_000.0];
        let up = lowest + (1.0 - lowest) * (ray + 0.5) / f64::from(RAYS);
        let along = (1.0 - up * up).sqrt();
        let (turn, rise) = (ray * 2.399_963, (up * 110.0).clamp(20.0, 90.0));
        let mut depth = 0.0;
        let mut height = 750.0;
        while height < 4400.0 && depth < 0.7 {
            let far = height / up * along;
            let point = [
                from[0] + far * turn.cos(),
                height,
                from[1] + far * turn.sin(),
            ];
            depth += field.density(point, &state, Density::Full, |_| None, 1.0) * rise / up;
            height += rise;
        }
        depth >= 0.7
    };
    f64::from((0..RAYS).map(|ray| u32::from(hides(ray))).sum::<u32>()) / f64::from(RAYS)
}

fn field() -> Field {
    let config = OpenSky::default().config();
    Field::new(config.seed, config.model, config.types)
        .unwrap()
        .with_heaped_form(HeapedForm::Plumes)
}

#[test]
fn a_sky_of_banks_or_a_deck_covers_the_share_it_is_asked_for() {
    let field = field();
    for weather in [Weather::cloudy(), Weather::overcast(), Weather::storm()] {
        for share in [0.2, 0.4, 0.6, 0.8, 1.0] {
            let hidden = hidden(&field, &weather.cover(num(share)));
            assert!(
                (hidden - f64::from(share)).abs() < 0.12,
                "asked for {share}, and {hidden} of the sky is cloud: {weather:?}"
            );
        }
    }
}

#[test]
fn heaps_show_at_a_low_cover_and_leave_the_sky_open_at_every_cover() {
    let field = field();
    let shares = [0.25, 0.42, 1.0].map(|share| hidden(&field, &Weather::fair().cover(num(share))));
    assert!(
        0.0 < shares[0] && shares[0] < shares[1] && shares[1] < shares[2],
        "{shares:?}"
    );
    assert!(shares[2] < 0.5, "{shares:?}");
}

#[test]
fn a_shade_of_other_clouds_than_the_field_is_refused() {
    let shade = || Shade::new(OpenSky::default().config()).unwrap();
    let plumes = || shade().with_heaped_form(HeapedForm::Plumes);
    assert!(plumes().agreeing_with(&field()).is_ok());
    let refused = |shade: Shade| shade.agreeing_with(&field()).err().unwrap().to_string();
    let form = refused(shade());
    assert!(form.contains("different heaped form"), "{form}");
    let mut other = OpenSky::default().config();
    other.seed += 1;
    let seed = refused(
        Shade::new(other)
            .unwrap()
            .with_heaped_form(HeapedForm::Plumes),
    );
    assert!(seed.contains("different seed"), "{seed}");
}

#[test]
fn a_device_that_cannot_keep_the_clouds_light_says_so() {
    let mut light = LightRecord {
        binding_limit: 32 << 20,
        ..LightRecord::default()
    };
    assert_eq!(slow_light(&light), None);
    light.without = Some(NoLightCache::Ground);
    assert_eq!(
        slow_light(&light),
        None,
        "a choice of the game, not of the device"
    );
    light.without = Some(NoLightCache::TooLarge { bytes: 40 << 20 });
    let line = slow_light(&light).unwrap();
    assert!(line.contains("40 MiB where it offers 32"), "{line}");
}

#[test]
fn a_picture_stays_darker_under_a_thunderhead_that_shades_a_deck() {
    let stops = |mut weather: Weather, eye: [f32; 3]| {
        weather.call_thunderhead(crate::vec3(3000, 0, -200), crate::Seconds::ZERO);
        let game = crate::Game::new("Omen").scene(move |scene: &mut crate::Scene| {
            scene.weather(weather);
        });
        let mut game = game.test().unwrap();
        game.step_ticks(1).unwrap();
        let shown = game
            .published_view()
            .state()
            .weather()
            .expect("thunderhead")
            .shown(false);
        OpenSky::exposure_reduction(shown.tower, shown.travel, shown.kind, shown.coverage, eye)
    };
    let under = [3000.0, 2.0, -200.0];
    for deck in [Weather::overcast(), Weather::rainy(), Weather::storm()] {
        assert!((0.55..0.75).contains(&stops(deck, under)));
        let [near, far] = [6000.0, 60_000.0].map(|x| stops(deck, [x, 2.0, -200.0]));
        assert!((0.5..0.6).contains(&near) && far < 0.05, "{near} {far}");
        // Over the deck the Sun shines.
        assert_eq!(stops(deck, [3000.0, 4000.0, -200.0]), 0.0);
    }
    // Heaps leave the thunderhead to be seen, and its own shade is all there is.
    for open in [Weather::fair(), Weather::overcast().cover(0)] {
        assert_eq!(stops(open, under), 0.0);
    }
}

/// The clouds far off have their light in bricks, tens of thousands of them. When those were lit over
/// the first fifty pictures, the clouds stood in bands meanwhile, and a player saw them go.
#[cfg(target_os = "macos")]
#[test]
fn the_clouds_have_all_their_light_from_the_first_pictures_on_metal()
-> Result<(), Box<dyn std::error::Error>> {
    use super::super::super::{live::LiveHost, sprite_looks_tests::readback};
    use crate::{Camera3d, Game, Look, Scene, Sky, game::assets::Assets};
    use thrum_app::offscreen::Offscreen;
    use thrum_render::capabilities::{DeviceRecipe, metal_instance};

    let opened = pollster::block_on(DeviceRecipe::default().open(&metal_instance(), None))?;
    let game = Game::new("Sky")
        .look(Look::plain())
        .scene(|scene: &mut Scene| {
            scene.weather(Weather::cloudy().wind(crate::Vec3::ZERO));
            scene.sky(Sky::clear().sun(16.0, 118.0));
            scene.camera(Camera3d::looking_at([0.0, 2.0, 7.0], [0.0, 4.5, 0.0]).fov(60.0));
        });
    let hosted = LiveHost::new(game.test()?, Assets::default(), None)?.offscreen();
    let (device, queue) = (&opened.device, &opened.queue);
    let mut host = Offscreen::new(hosted, device, &opened.capabilities, queue, [320, 180])?;
    host.enable_capture(1)?;
    // A cloud is drawn in four parts by turns, so a picture is held against one of the same turn. Each
    // is read, as the host gives the oldest that it keeps.
    let (mut early, mut late) = (Vec::new(), Vec::new());
    for frame in 0..=61 {
        host.step_at(std::time::Duration::from_millis(16) * frame)?;
        late = readback(&mut host)?.rgba;
        if frame == 1 {
            early.clone_from(&late);
        }
    }
    let steps = early.iter().zip(&late);
    let steps: u32 = steps.map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    let off = f64::from(steps) / early.len() as f64;
    assert!(off < 1.0, "the clouds went on changing by {off} of 255");
    Ok(())
}

#[test]
fn the_middle_scene_resets_the_sky_even_at_the_same_tick() {
    let storm = crate::Game::new("Clouds")
        .scene(|scene: &mut crate::Scene| {
            scene.weather(Weather::storm());
        })
        .test()
        .expect("storm");
    let empty = crate::Game::new("Indoors")
        .scene(|_: &mut crate::Scene| {})
        .test()
        .expect("indoors");
    let clouds = Clouds {
        weather: WeatherPublisher::default(),
        unread: Cell::new(None),
    };
    for (game, active) in [(&storm, true), (&empty, false), (&storm, true)] {
        clouds.show(game.published_view(), 3).expect("sky");
        assert_eq!(clouds.weather.aerosol(0.00001).is_some(), active);
    }
}
