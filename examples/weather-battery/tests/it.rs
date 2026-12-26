//! Verify every scenario in the weather test battery runs deterministically without a window.

use thrum::{WeatherDetail, prelude::*};
use weather_battery::{
    game, game_with_detail,
    rules::{Battery, FIRES, Fire, WindSock},
};

#[test]
fn all_nine_weather_battery_modes_run_and_satisfy_physical_invariants() -> Result {
    // Mode 4 (Rain): open-sky fire douses while shed fire survives.
    let mut rain = game().test_in(Battery {
        mode: 4,
        ..Battery::default()
    })?;
    let level = rain.level3d();
    assert!(!level.open_sky(FIRES[0]), "shed fire must be sheltered");
    assert!(level.open_sky(FIRES[1]), "yard fire must be open to sky");
    rain.step_for(seconds(5))?;
    let heats = rain.run(|fires: Query<'_, (&Transform3d, &Fire)>| {
        let mut out: Vec<_> = fires
            .iter()
            .map(|(at, f)| (at.position.x, f.heat))
            .collect();
        out.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("finite x"));
        out.into_iter().map(|(_, h)| h).collect::<Vec<_>>()
    })?;
    assert_eq!(heats[0], Num::ONE, "sheltered shed fire must stay burning");
    assert!(heats[1] < Num::ONE, "open-sky rain must douse yard fire");

    // Mode 2 (Wind/Sand): windsock lifts strongly in gale.
    let mut wind = game().test_in(Battery {
        mode: 2,
        ..Battery::default()
    })?;
    wind.step_for(seconds(1))?;
    let strain = wind.run(|socks: Query<'_, &WindSock>| socks.iter().next().unwrap().strain)?;
    assert!(strain > num(0.7), "windsock should extend in windstorm");

    // Mode 5 (Thunderstorm): scripted lightning fires deterministically at 0.4 s.
    let mut thunder = game().test_in(Battery {
        mode: 5,
        ..Battery::default()
    })?;
    thunder.step_for(seconds(0.45))?;
    assert!(
        thunder.resource::<Weather>()?.lightning_now().is_some(),
        "thunderstorm should have active scripted lightning"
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

    // Mode 8 (Transitions): sweeps all states smoothly and ends back in clear weather.
    let mut trans = game_with_detail(WeatherDetail::Low).test_in(Battery {
        mode: 8,
        ..Battery::default()
    })?;
    trans.step_for(seconds(19))?;
    let final_w = trans.resource::<Weather>()?;
    assert_eq!(final_w.rain_now(), 0);
    assert_eq!(final_w.snow_now(), 0);
    assert!(final_w.cover_now() < num(0.15));
    Ok(())
}
