//! Verify every scenario in the weather test battery runs deterministically without a window.

use thrum::{Edges, WaterDetail, WeatherDetail, prelude::*};
use weather_battery::{
    game, game_with_detail, game_with_look, look_for_preset,
    rules::{
        Battery, CabinLamp, CabinLampBulb, FIRES, Fire, FireLight, ShedInterior, SteamWisp,
        WindSock, height,
    },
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

#[test]
fn windowed_cabin_interior_is_sheltered_and_spawns_table_lamp() -> Result {
    let mut indoor = game().test_in(Battery {
        mode: 10,
        view: 0,
        phase: 0,
        animate: false,
        ..Battery::default()
    })?;
    indoor.step_for(seconds(0.25))?;
    let (lamps, bulbs) = indoor.run(
        |lamps: Query<'_, &Transform3d, With<CabinLamp>>,
         bulbs: Query<'_, &Transform3d, With<CabinLampBulb>>| {
            (
                lamps.iter().map(|t| t.position).collect::<Vec<_>>(),
                bulbs.iter().map(|t| t.position).collect::<Vec<_>>(),
            )
        },
    )?;
    let level = indoor.level3d();

    // Key points inside the enclosed windowed weather cabin must stay sheltered from open sky.
    for (label, pos) in [
        ("cabin center floor", vec3(num(0.2), num(1.6), num(-20.75))),
        ("oak worktable", vec3(num(0.15), num(2.35), num(-19.65))),
        ("cabin camera eye", vec3(num(2.45), num(2.75), num(-22.75))),
        ("sideboard lamp", vec3(num(2.42), num(2.68), num(-21.55))),
    ] {
        assert!(
            !level.open_sky(pos),
            "{label} at {pos:?} must be sheltered beneath the cabin roof"
        );
    }

    // Points just outside the south and west windows remain open to the sky.
    for (label, pos) in [
        ("outside south window", vec3(num(0.2), num(2.5), num(-15.0))),
        ("outside west window", vec3(num(-5.5), num(2.5), num(-20.6))),
    ] {
        assert!(
            level.open_sky(pos),
            "{label} at {pos:?} must remain open to sky"
        );
    }

    assert_eq!(lamps.len(), 1, "cabin should spawn one warm table lamp");
    assert_eq!(bulbs.len(), 1, "cabin should spawn one lamp shade mesh");
    assert!(
        !level.open_sky(lamps[0]) && !level.open_sky(bulbs[0]),
        "cabin lamp and shade must both sit sheltered indoors"
    );

    // Base Modes 0-8 must stay isolated from the Phase 2 cabin (open sky at cabin site, no CabinLamp).
    let mut fog = game().test_in(Battery {
        mode: 3,
        view: 2,
        phase: 1,
        animate: false,
        ..Battery::default()
    })?;
    fog.step_for(seconds(0.25))?;
    let base_cabin_lamps =
        fog.run(|lamps: Query<'_, Entity, With<CabinLamp>>| lamps.iter().count())?;
    assert_eq!(
        base_cabin_lamps, 0,
        "Modes 0-8 must not spawn the Phase 2 cabin lamp"
    );
    Ok(())
}

#[test]
fn modes_9_and_10_modulate_cloud_cover_across_transit_and_overcast() -> Result {
    for (mode, phase, expected_wet) in [(9, 0, num(0.35)), (9, 1, num(0.78)), (10, 0, Num::ZERO)] {
        let mut transit = game().test_in(Battery {
            mode,
            view: 0,
            phase,
            animate: true,
            ..Battery::default()
        })?;
        transit.step_for(seconds(0.5))?;
        let start = transit.resource::<Weather>()?;
        assert!(
            start.cover_now() >= num(0.35) && start.cover_now() <= num(0.55),
            "mode {mode} phase {phase} should open in broken sunbreak clouds, got {:?}",
            start.cover_now()
        );
        assert!(
            (start.wetness_now() - expected_wet).abs() < num(0.06),
            "mode {mode} phase {phase} wetness should match preset ({expected_wet:?}), got {:?}",
            start.wetness_now()
        );

        transit.step_for(seconds(3.3))?; // 3.8 s: peak passing cloud shadow bank
        let shadowed = transit.resource::<Weather>()?;
        assert!(
            shadowed.cover_now() > num(0.75),
            "mode {mode} phase {phase} should deepen into dense passing cloud shadow, got {:?}",
            shadowed.cover_now()
        );

        transit.step_for(seconds(2.4))?; // 6.2 s: sunbreak recovery
        let recovered = transit.resource::<Weather>()?;
        assert!(
            recovered.cover_now() < num(0.55),
            "mode {mode} phase {phase} should recover back into broken sunbreak, got {:?}",
            recovered.cover_now()
        );
    }

    // Mode 10 phase 1 holds steady overcast indoors for direct comparison against moving clouds.
    let mut overcast = game().test_in(Battery {
        mode: 10,
        view: 0,
        phase: 1,
        animate: false,
        ..Battery::default()
    })?;
    overcast.step_for(seconds(0.5))?;
    assert!(
        overcast.resource::<Weather>()?.cover_now() >= num(0.90),
        "mode 10 phase 1 should hold closed overcast cover"
    );
    Ok(())
}

#[test]
fn mode_11_nocturnal_thunderstorm_fires_outdoor_and_window_framed_bolts() -> Result {
    // Outdoor view 0: pitch-dark pre-strike baseline followed by deterministic bolts over lake.
    let mut outdoor = game().test_in(Battery {
        mode: 11,
        view: 0,
        phase: 0,
        animate: false,
        ..Battery::default()
    })?;
    outdoor.step_for(seconds(0.40))?;
    let pre = outdoor.resource::<Weather>()?;
    assert!(
        pre.rain_now() >= 30 && pre.wetness_now() >= num(0.90) && pre.fog_now() > num(0.10),
        "mode 11 should run heavy rain, soaked surfaces, and mist: rain={:?} wet={:?} fog={:?}",
        pre.rain_now(),
        pre.wetness_now(),
        pre.fog_now()
    );
    assert!(
        pre.lightning_now().is_none(),
        "mode 11 must stay dark at 0.40 s before the first scripted strike"
    );

    outdoor.step_for(seconds(0.38))?; // 0.78 s (just after 0.75 s strike)
    let first = outdoor
        .resource::<Weather>()?
        .lightning_now()
        .expect("outdoor bolt 1 should fire at 0.75 s");
    assert!(first.is_ground, "nocturnal bolt 1 must be cloud-to-ground");

    outdoor.step_for(seconds(1.15))?; // 1.93 s (just after 1.90 s strike)
    assert!(
        outdoor.resource::<Weather>()?.lightning_now().is_some(),
        "outdoor bolt 2 should fire at 1.90 s"
    );

    outdoor.step_for(seconds(0.95))?; // 2.88 s (just after 2.85 s strike)
    assert!(
        outdoor.resource::<Weather>()?.lightning_now().is_some(),
        "outdoor bolt 3 should fire at 2.85 s"
    );

    // Indoor view 2: bolts must project through the left pane of the south picture window
    // (`x in [0.80, 2.00]` at `z = -18.0`) from cabin eye `[2.45, 2.75, -22.75]`.
    let mut indoor = game().test_in(Battery {
        mode: 11,
        view: 2,
        phase: 0,
        animate: false,
        ..Battery::default()
    })?;
    indoor.step_for(seconds(0.60))?;
    assert!(
        indoor.resource::<Weather>()?.lightning_now().is_none(),
        "mode 11 indoor view must stay dark before the 0.85 s bolt"
    );

    let window_x = |strike: Vec3| -> f32 {
        let eye_x = 2.45_f32;
        let eye_z = -22.75_f32;
        let t = (-18.0 - eye_z) / (strike.z.f32() - eye_z);
        eye_x + t * (strike.x.f32() - eye_x)
    };

    indoor.step_for(seconds(0.28))?; // 0.88 s (just after 0.85 s strike)
    let indoor_1 = indoor
        .resource::<Weather>()?
        .lightning_now()
        .expect("indoor bolt 1 should fire at 0.85 s");
    let wx1 = window_x(indoor_1.position);
    assert!(
        indoor_1.is_ground && (0.95..=1.85).contains(&wx1),
        "indoor bolt 1 at {:?} must frame inside south window left pane [0.95, 1.85], got x={wx1:.2}",
        indoor_1.position
    );

    indoor.step_for(seconds(1.20))?; // 2.08 s (just after 2.05 s strike)
    let indoor_2 = indoor
        .resource::<Weather>()?
        .lightning_now()
        .expect("indoor bolt 2 should fire at 2.05 s");
    let wx2 = window_x(indoor_2.position);
    assert!(
        indoor_2.is_ground && (0.95..=1.85).contains(&wx2),
        "indoor bolt 2 at {:?} must frame inside south window left pane [0.95, 1.85], got x={wx2:.2}",
        indoor_2.position
    );
    Ok(())
}

#[test]
fn mode_12_golden_sunbreak_sets_rain_wetness_and_clears_southwest_ridge() -> Result {
    let mut sunbreak = game().test_in(Battery {
        mode: 12,
        view: 0,
        phase: 0,
        animate: false,
        ..Battery::default()
    })?;
    sunbreak.step_for(seconds(0.5))?;
    let w = sunbreak.resource::<Weather>()?;
    assert!(
        w.rain_now() >= 4 && w.rain_now() <= 10,
        "mode 12 should have active light-to-moderate sunshower rain, got {:?}",
        w.rain_now()
    );
    assert!(
        w.wetness_now() >= num(0.90),
        "mode 12 must keep rain-drenched wet surfaces, got {:?}",
        w.wetness_now()
    );
    assert!(
        w.cover_now() >= num(0.42) && w.cover_now() <= num(0.75),
        "mode 12 should keep broken storm cloud cover for a sunbreak, got {:?}",
        w.cover_now()
    );
    assert!(
        w.fog_now() == 0,
        "mode 12 should keep rain-washed clear air without bleached volumetric fog glare, got {:?}",
        w.fog_now()
    );
    let storm_cell = w
        .thunderhead()
        .expect("mode 12 should place a departing thunderhead in the upper sky");
    assert!(
        storm_cell.position.length() > num(2600.0),
        "departing storm cell at {:?} must stay outside its local rain radius from the valley",
        storm_cell.position
    );

    // Regression guard: Mode 12's low golden sunbreak ray (16.5 deg elev, 165 deg bearing SSE)
    // must clear the south-southeast valley ridge for both the wet yard terrace and the cabin floor.
    let bearing = 165.0_f32.to_radians();
    let (ux, uz) = (bearing.sin(), -bearing.cos());
    for (label, ox, oy, oz) in [
        ("yard terrace", -1.5_f32, 0.9_f32, -4.5_f32),
        ("windowed cabin", 0.2_f32, 2.2_f32, -19.6_f32),
    ] {
        let mut max_elev_deg = -90.0_f32;
        for step in 3..=200 {
            let d = step as f32;
            let x = ox + ux * d;
            let z = oz + uz * d;
            if x.abs() > 127.0 || z.abs() > 127.0 {
                break;
            }
            let h = height(num(x), num(z)).f32();
            max_elev_deg = max_elev_deg.max((h - oy).atan2(d).to_degrees());
        }
        assert!(
            max_elev_deg < 16.0,
            "{label} ridge along 165 deg must stay below Mode 12's 16.5 deg sunbreak, got {max_elev_deg:.2} deg"
        );
    }
    Ok(())
}

#[test]
fn mode_13_snow_albedo_sets_snow_cover_and_sub_zero_temperature() -> Result {
    // Phase 0: sunlit winter snowpack (open sky, deep snow, sub-zero temperature, frozen lake).
    let mut sunlit = game().test_in(Battery {
        mode: 13,
        view: 0,
        phase: 0,
        animate: false,
        ..Battery::default()
    })?;
    sunlit.step_for(seconds(0.5))?;
    let w0 = sunlit.resource::<Weather>()?;
    assert!(
        w0.temperature_now() < Num::ZERO
            && w0.snow_cover_now() >= num(0.90)
            && w0.ice_now() >= num(0.60)
            && w0.cover_now() < num(0.25)
            && w0.snow_now() == 0,
        "mode 13 phase 0 should be clear sub-zero snowpack: temp={:?} snow_cover={:?} ice={:?} cover={:?} snow={:?}",
        w0.temperature_now(),
        w0.snow_cover_now(),
        w0.ice_now(),
        w0.cover_now(),
        w0.snow_now()
    );

    // Regression guard: Mode 13 phase 0's winter Sun (24.0 deg elev, 212 deg bearing) must clear
    // the southwest valley ridge so direct winter sunlight illuminates the snowy ground outside
    // both cabin windows (driving ceiling bounce) and the outdoor snowdrift hillside.
    let bearing = 212.0_f32.to_radians();
    let (ux, uz) = (bearing.sin(), -bearing.cos());
    for (label, ox, oz) in [
        ("outside cabin south window snow", -1.0_f32, -12.0_f32),
        ("outside cabin west window snow", -8.0_f32, -19.5_f32),
        ("outdoor snowdrift hillside", -10.0_f32, 10.0_f32),
    ] {
        let oy = height(num(ox), num(oz)).f32() + 0.1;
        let mut max_elev_deg = -90.0_f32;
        for step in 3..=200 {
            let d = step as f32;
            let x = ox + ux * d;
            let z = oz + uz * d;
            if x.abs() > 127.0 || z.abs() > 127.0 {
                break;
            }
            let h = height(num(x), num(z)).f32();
            max_elev_deg = max_elev_deg.max((h - oy).atan2(d).to_degrees());
        }
        assert!(
            max_elev_deg < 23.0,
            "{label} ridge along 212 deg must stay below Mode 13's 24.0 deg winter sun, got {max_elev_deg:.2} deg"
        );
    }

    // Phase 1: overcast winter flat-light whiteout (closed sky, light snowfall, sub-zero snowpack).
    let mut flat = game().test_in(Battery {
        mode: 13,
        view: 2,
        phase: 1,
        animate: false,
        ..Battery::default()
    })?;
    flat.step_for(seconds(0.5))?;
    let w1 = flat.resource::<Weather>()?;
    assert!(
        w1.temperature_now() < Num::ZERO
            && w1.snow_cover_now() >= num(0.90)
            && w1.ice_now() >= num(0.65)
            && w1.cover_now() >= num(0.90)
            && w1.snow_now() > Num::ZERO,
        "mode 13 phase 1 should be overcast sub-zero snow whiteout: temp={:?} snow_cover={:?} ice={:?} cover={:?} snow={:?}",
        w1.temperature_now(),
        w1.snow_cover_now(),
        w1.ice_now(),
        w1.cover_now(),
        w1.snow_now()
    );
    Ok(())
}
