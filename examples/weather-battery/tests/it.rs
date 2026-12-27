//! Verify every scenario in the weather test battery runs deterministically without a window.

use thrum::{Edges, WaterDetail, WeatherDetail, prelude::*};
use weather_battery::{
    game, game_with_detail, game_with_look, look_for_preset,
    rules::{Battery, FIRES, Fire, FireLight, ShedInterior, SteamWisp, WindSock, height},
};

#[test]
fn all_nine_weather_battery_modes_run_and_satisfy_physical_invariants() -> Result {
    // Mode 4 (Rain): open-sky fire quenches rapidly within 1.5 s while shed fire survives.
    let mut rain = game().test_in(Battery {
        mode: 4,
        ..Battery::default()
    })?;
    let level = rain.level3d();
    assert!(!level.open_sky(FIRES[0]), "shed fire must be sheltered");
    assert!(level.open_sky(FIRES[1]), "yard fire must be open to sky");
    assert!(
        (FIRES[0].y - num(1.02)).abs() < num(0.005)
            && (FIRES[1].y - num(0.8604)).abs() < num(0.005),
        "both campfire rings must sit flush on their hearth/terrace pavers: {FIRES:?}"
    );
    rain.step_for(seconds(1.5))?;
    let heats = rain.run(|fires: Query<'_, (&Transform3d, &Fire)>| {
        let mut out: Vec<_> = fires
            .iter()
            .map(|(at, f)| (at.position.x, f.heat))
            .collect();
        out.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("finite x"));
        out
    })?;
    let sheltered: Vec<_> = heats
        .iter()
        .filter(|(x, _)| *x < Num::ZERO)
        .map(|(_, h)| *h)
        .collect();
    let exposed: Vec<_> = heats
        .iter()
        .filter(|(x, _)| *x > Num::ZERO)
        .map(|(_, h)| *h)
        .collect();
    assert_eq!(
        sheltered,
        vec![Num::ONE, Num::ONE],
        "sheltered shed ember bed and flame core must stay burning"
    );
    assert_eq!(
        exposed,
        vec![Num::ZERO, Num::ZERO],
        "open-sky rain must rapidly quench both ember bed and flame core within 1.5 s"
    );
    let light_heats = rain.run(|lights: Query<'_, &FireLight>| {
        let mut out: Vec<_> = lights.iter().map(|l| (l.index, l.heat)).collect();
        out.sort_by_key(|(idx, _)| *idx);
        out.into_iter().map(|(_, h)| h).collect::<Vec<_>>()
    })?;
    assert_eq!(
        light_heats,
        vec![Num::ONE, Num::ZERO],
        "offset fire lights must track paired campfire heat"
    );
    let quenched_wisps = rain.run(|wisps: Query<'_, &SteamWisp>| {
        wisps.iter().map(|w| w.active).fold(Num::ZERO, Num::max)
    })?;
    assert_eq!(
        quenched_wisps,
        Num::ZERO,
        "steam wisps must vanish once the outdoor firepit is cold"
    );

    // Snow and Freeze/Thaw modes must never show rain-quench steam wisps.
    for (mode, phase) in [(6, 1), (7, 2)] {
        let mut dry_or_snow = game().test_in(Battery {
            mode,
            phase,
            ..Battery::default()
        })?;
        dry_or_snow.step_for(seconds(0.5))?;
        let max_wisp = dry_or_snow.run(|wisps: Query<'_, &SteamWisp>| {
            wisps.iter().map(|w| w.active).fold(Num::ZERO, Num::max)
        })?;
        assert_eq!(
            max_wisp,
            Num::ZERO,
            "mode {mode} phase {phase} must hide rain-only steam wisps"
        );
    }

    // Mode 2 (Wind/Sand): windsock extends strongly horizontally downwind in gale.
    let mut wind = game().test_in(Battery {
        mode: 2,
        ..Battery::default()
    })?;
    wind.step_for(seconds(1))?;
    let (strain, mouth_tip_y_delta) = wind.run(|socks: Query<'_, (&Transform3d, &WindSock)>| {
        let mut segs: Vec<_> = socks
            .iter()
            .map(|(at, s)| (s.segment, s.strain, at.rotation.rotate(Vec3::UP)))
            .collect();
        segs.sort_by_key(|(idx, _, _)| *idx);
        let strain = segs[0].1;
        let count = i32::try_from(segs.len()).expect("segment count fits");
        let avg_y = segs
            .iter()
            .map(|(_, _, dir)| dir.y.abs())
            .fold(Num::ZERO, |a, b| a + b)
            / Num::from(count);
        (strain, avg_y)
    })?;
    assert!(strain > num(0.7), "windsock should extend in windstorm");
    assert!(
        mouth_tip_y_delta < num(0.35),
        "windsock segments should extend horizontally in gale, got |y|={mouth_tip_y_delta:?}"
    );

    // Mode 5 (Thunderstorm): scripted bolts fire deterministically over the lake & recur in 3 s.
    let mut thunder = game().test_in(Battery {
        mode: 5,
        ..Battery::default()
    })?;
    thunder.step_for(seconds(0.30))?;
    let early = thunder
        .resource::<Weather>()?
        .lightning_now()
        .expect("early scripted lightning should be active at 0.30 s");
    assert!(early.is_ground, "scripted bolt must be cloud-to-ground");
    thunder.step_for(seconds(0.45))?; // 0.75 s
    assert!(
        thunder.resource::<Weather>()?.lightning_now().is_some(),
        "second scripted lightning bolt should be active at 0.75 s"
    );
    thunder.step_for(seconds(0.95))?; // 1.70 s
    assert!(
        thunder.resource::<Weather>()?.lightning_now().is_some(),
        "recurring scripted lightning bolt should fire mid-clip"
    );

    // Mode 7 (Freeze/Melt): lake shallows freeze while river rapids stay open at partial freeze.
    let mut freeze = game().test_in(Battery {
        mode: 7,
        phase: 0,
        animate: false,
        ..Battery::default()
    })?;
    freeze.step_for(seconds(0.5))?;
    let w = freeze.resource::<Weather>()?;
    let level = freeze.level3d();
    let lake_shore = (-16..=6)
        .filter_map(|x| level.water((x, 36)))
        .min_by(|a, b| a.depth.partial_cmp(&b.depth).expect("finite depth"))
        .expect("calm shallow west lake shore");
    let lake_deep = level.water((6, 36)).expect("deep lake center");
    let river_mid = level.water((11, 2)).expect("flowing river");
    assert!(
        w.surface_ice_at(lake_shore) > w.surface_ice_at(lake_deep)
            && w.surface_ice_at(lake_shore) >= w.surface_ice_at(river_mid),
        "shallow calm shore ({lake_shore:?} -> {:?}) should freeze ahead of deep center ({lake_deep:?} -> {:?}) and flowing river ({river_mid:?} -> {:?})",
        w.surface_ice_at(lake_shore),
        w.surface_ice_at(lake_deep),
        w.surface_ice_at(river_mid),
    );

    // River-to-lake estuary continuity: water surface descends smoothly into the lake across
    // z = 12..26 with no abrupt step or dry seam between the river channel and lake basin.
    let mut prev_height: Option<Num> = None;
    for step in 0..=14 {
        let z = num(12.0) + Num::from(step);
        let x = num(11.0) - num(0.15) * (z - 2);
        let sample = level.water((x, z)).unwrap_or_else(|| {
            panic!("expected continuous water along river mouth at ({x:?}, {z:?})")
        });
        if let Some(prev) = prev_height {
            let drop = prev - sample.height;
            assert!(
                drop >= num(-0.02) && drop < num(0.05),
                "river mouth height should grade gently without a step at z={z:?}: prev={prev:?} cur={:?}",
                sample.height
            );
        }
        prev_height = Some(sample.height);
    }
    let mouth_end = level.water((8, 22)).expect("river mouth water");
    assert!(
        (mouth_end.height - lake_deep.height).abs() < num(0.02),
        "river mouth surface ({:?}) must match lake surface ({:?}) smoothly",
        mouth_end.height,
        lake_deep.height
    );

    // Mode 7 (Freeze/Melt) phase 2 (Warm Thaw): strong active melt with warm air & glossy wet thaw.
    let mut thaw = game().test_in(Battery {
        mode: 7,
        phase: 2,
        animate: false,
        ..Battery::default()
    })?;
    thaw.step_for(seconds(0.5))?;
    let tw = thaw.resource::<Weather>()?;
    assert!(
        tw.temperature_now() >= 14
            && tw.ice_now() > num(0.45)
            && tw.snow_cover_now() > num(0.25)
            && tw.wetness_now() > num(0.88),
        "mode 7 phase 2 should be warm active thaw, got temp={:?} ice={:?} snow={:?} wet={:?}",
        tw.temperature_now(),
        tw.ice_now(),
        tw.snow_cover_now(),
        tw.wetness_now(),
    );
    Ok(())
}

#[test]
fn mode_8_transitions_sweep_all_states_smoothly_and_recover_clear() -> Result {
    // Mode 8 (Transitions): sweeps all states smoothly over 20 s and returns cleanly to Clear.
    let mut trans = game_with_detail(WeatherDetail::Low).test_in(Battery {
        mode: 8,
        ..Battery::default()
    })?;
    trans.step_for(seconds(1.5))?;
    let clear_start = trans.resource::<Weather>()?;
    assert_eq!(clear_start.fog_now(), 0);
    assert_eq!(clear_start.rain_now(), 0);
    assert_eq!(clear_start.snow_now(), 0);
    assert_eq!(clear_start.cover_now(), 0);

    trans.step_for(seconds(3.0))?; // 4.5 s: gradual overcast build before storm
    let overcast_mid = trans.resource::<Weather>()?;
    assert!(
        overcast_mid.cover_now() > num(0.5) && overcast_mid.rain_now() == 0,
        "mode 8 should build smooth overcast before rain, got cover={:?} rain={:?}",
        overcast_mid.cover_now(),
        overcast_mid.rain_now()
    );

    trans.step_for(seconds(2.7))?; // 7.2 s: peak storm rain & wetness
    let storm_mid = trans.resource::<Weather>()?;
    assert!(
        storm_mid.rain_now() > 20,
        "mode 8 should reach heavy rain, got {:?}",
        storm_mid.rain_now()
    );
    assert!(
        storm_mid.wetness_now() > Num::ZERO,
        "mode 8 should wet ground, got {:?}",
        storm_mid.wetness_now()
    );

    trans.step_for(seconds(1.3))?; // 8.5 s: smooth wind lull across rain-to-snow handoff
    let handoff = trans.resource::<Weather>()?;
    assert!(
        handoff.wind_now().length() < num(10.0),
        "mode 8 wind should ease across rain-to-snow handoff to avoid a leaf burst, got {:?}",
        handoff.wind_now().length()
    );

    trans.step_for(seconds(2.0))?; // 10.5 s: sub-zero snow & shoreline ice
    let snow_mid = trans.resource::<Weather>()?;
    assert!(
        snow_mid.snow_now() > 20,
        "mode 8 should transition to snow, got {:?}",
        snow_mid.snow_now()
    );
    assert!(
        snow_mid.temperature_now() < Num::ZERO
            && snow_mid.snow_cover_now() > Num::ZERO
            && snow_mid.ice_now() > Num::ZERO,
        "mode 8 should freeze and accumulate snow/ice, got temp={:?} snow={:?} ice={:?}",
        snow_mid.temperature_now(),
        snow_mid.snow_cover_now(),
        snow_mid.ice_now()
    );

    trans.step_for(seconds(4.0))?; // 14.5 s: warm active thaw + mist
    let thaw_mid = trans.resource::<Weather>()?;
    assert!(
        thaw_mid.temperature_now() > Num::ZERO
            && thaw_mid.snow_now() == 0
            && thaw_mid.fog_now() > Num::ZERO,
        "mode 8 should warm into misty thaw, got temp={:?} snow={:?} fog={:?}",
        thaw_mid.temperature_now(),
        thaw_mid.snow_now(),
        thaw_mid.fog_now()
    );

    trans.step_for(seconds(5.0))?; // 19.5 s: full dry recovery back to crisp Clear
    let final_w = trans.resource::<Weather>()?;
    assert_eq!(
        final_w.fog_now(),
        0,
        "mode 8 must clear fog by end of cycle"
    );
    assert_eq!(
        final_w.rain_now(),
        0,
        "mode 8 must clear rain by end of cycle"
    );
    assert_eq!(
        final_w.snow_now(),
        0,
        "mode 8 must clear snow by end of cycle"
    );
    assert_eq!(
        final_w.cover_now(),
        0,
        "mode 8 must clear clouds by end of cycle"
    );
    assert_eq!(
        final_w.wetness_now(),
        0,
        "mode 8 must dry ground by end of cycle"
    );
    assert_eq!(
        final_w.snow_cover_now(),
        0,
        "mode 8 must clear snowpack by end of cycle"
    );
    assert_eq!(
        final_w.ice_now(),
        0,
        "mode 8 must clear ice by end of cycle"
    );
    Ok(())
}

#[test]
fn quality_presets_configure_expected_looks_and_step_cleanly() -> Result {
    let cases = [
        ("standard", Look::standard().weather(WeatherDetail::High)),
        (
            "balanced",
            Look::standard()
                .weather(WeatherDetail::Medium)
                .water(WaterDetail::Simple)
                .bounce(false)
                .lamp_shadows(false),
        ),
        (
            "performance",
            Look::plain()
                .edges(Edges::Smooth)
                .bloom(0.0)
                .weather(WeatherDetail::Low),
        ),
        (
            "ultra",
            Look::standard()
                .weather(WeatherDetail::Ultra)
                .water(WaterDetail::Fine),
        ),
    ];

    for (name, expected) in cases {
        let look = look_for_preset(name, WeatherDetail::High);
        assert_eq!(look, expected, "preset {name:?} produced unexpected Look");

        let mut test_game = game_with_look(look).test_in(Battery {
            mode: 4,
            ..Battery::default()
        })?;
        test_game.step_for(seconds(0.25))?;
        assert!(
            test_game.resource::<Weather>()?.rain_now() > 0,
            "preset {name:?} should run weather rules cleanly"
        );
    }

    assert_eq!(
        look_for_preset("standard", WeatherDetail::Low),
        Look::standard().weather(WeatherDetail::Low),
    );
    assert_eq!(
        look_for_preset("", WeatherDetail::Medium),
        Look::standard().weather(WeatherDetail::Medium),
    );
    assert_eq!(
        look_for_preset(" BALANCED ", WeatherDetail::High),
        look_for_preset("balanced", WeatherDetail::High),
    );
    assert_eq!(
        look_for_preset("balanced", WeatherDetail::High).weather(WeatherDetail::High),
        Look::standard()
            .weather(WeatherDetail::High)
            .water(WaterDetail::Simple)
            .bounce(false)
            .lamp_shadows(false),
    );
    Ok(())
}

#[test]
fn western_cliff_band_is_steep_while_preserving_fog_shaft_sun_clearance() {
    let slope_at = |x: f32, z: f32| -> f32 {
        let eps = 0.25_f32;
        let hx =
            (height(num(x + eps), num(z)).f32() - height(num(x - eps), num(z)).f32()) / (2.0 * eps);
        let hz =
            (height(num(x), num(z + eps)).f32() - height(num(x), num(z - eps)).f32()) / (2.0 * eps);
        hx.hypot(hz)
    };

    // Western and back rock cliff faces behind the meadow and lake must exceed 45 deg
    // (slope >= 1.0, facing.y <= 0.71) so winter snow sheds naturally off alpine rock.
    for (label, x, z) in [
        ("west cliff behind pines", -41.0, 40.0),
        ("southwest escarpment", -39.0, 56.0),
        ("back cliff behind lake", -24.0, 86.0),
    ] {
        let slope = slope_at(x, z);
        assert!(
            slope >= 1.0,
            "{label} at ({x}, {z}) must be at least 45 deg (slope >= 1.0), got {slope:.2}"
        );
    }

    // Preserve 03_fog_mist_poi_shafts sun clearance: from eye (-5.5, 1.85, -0.4) looking toward
    // sun(19 deg, 204 deg), the western ridge saddle must remain strictly below 19 deg.
    let bearing = 204.0_f32.to_radians();
    let (ux, uz) = (bearing.sin(), -bearing.cos());
    let mut max_elev_deg = -90.0_f32;
    for step in 3..=28 {
        let d = step as f32 * 5.0;
        let x = -5.5 + ux * d;
        let z = -0.4 + uz * d;
        if x.abs() > 127.0 || z.abs() > 127.0 {
            break;
        }
        let h = height(num(x), num(z)).f32();
        let elev_deg = (h - 1.85).atan2(d).to_degrees();
        max_elev_deg = max_elev_deg.max(elev_deg);
    }
    assert!(
        max_elev_deg < 18.5,
        "western ridge saddle along 204 deg sun ray must stay below 19 deg sun, got {max_elev_deg:.2} deg"
    );
}

#[test]
fn shed_interior_linings_stay_sheltered_under_roof_across_presets() -> Result {
    for preset in ["standard", "balanced", "performance"] {
        let mut test_game =
            game_with_look(look_for_preset(preset, WeatherDetail::High)).test_in(Battery {
                mode: 6,
                view: 1,
                phase: 1,
                animate: false,
                ..Battery::default()
            })?;
        test_game.step_for(seconds(0.25))?;
        let panels = test_game.run(|q: Query<'_, (&Transform3d, &ShedInterior)>| {
            q.iter()
                .map(|(at, p)| (at.position, p.is_brick))
                .collect::<Vec<_>>()
        })?;
        let level = test_game.level3d();
        assert_eq!(
            panels.len(),
            4,
            "preset {preset} must spawn all 4 shed interior lining panels"
        );
        assert_eq!(
            panels.iter().filter(|(_, is_brick)| *is_brick).count(),
            1,
            "exactly one panel should line the north brick wall"
        );
        for (pos, _) in panels {
            assert!(
                !level.open_sky(pos),
                "shed interior lining at {pos:?} must stay sheltered under the shed roof"
            );
        }
    }
    Ok(())
}
