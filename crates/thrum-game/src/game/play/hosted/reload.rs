//! Put a rebuilt game into the running window: its rules, frame functions and looks take over
//! between two pictures, on the device and surface that are open.

use std::cell::RefCell;

use thrum_app::{GameError, device_picture};
use thrum_render::{
    look::Look,
    runtime::{FrameError, RenderWorld},
    solid::Solid,
};

use super::{
    super::super::assets::Assets, super::hosted_assets::AssetReader, Source, World, content,
    extraction::Retained, outdoors, picture, rejected, scene_lighting, shape_sprite_scene,
};
#[cfg(thrum_ui)]
use super::{SceneState, interface};
use crate::TestGame;

#[expect(
    clippy::print_stderr,
    reason = "report live code reload diagnostics and setting clamps to the tool output"
)]
pub(super) fn apply_pending(host: &mut RenderWorld<World, Source>) -> Result<(), GameError> {
    let pending = {
        let mut game = host.source().game.borrow_mut();
        game.session
            .dev_link
            .as_mut()
            .and_then(|link| link.pending_code_reload.take())
    };
    let Some(req) = pending else {
        return Ok(());
    };
    let mut loaded_by = serde_json::Value::Null;
    let result = (|| -> crate::Result<(TestGame, Assets, crate::game::reload::ReloadOutcome)> {
        let handoff = {
            let mut game = host.source().game.borrow_mut();
            game.take_code_handoff()?
        };
        let loaded =
            super::super::mac::host_dylib::load_game_library(std::path::Path::new(&req.library))?;
        loaded_by = serde_json::json!({"way": loaded.way, "reason": loaded.reason, "ms": loaded.milliseconds});
        let new_game = loaded.game;
        new_game.verify_dev_rules(&req.pass)?;
        let rules_module = new_game.description.rules_module.ok_or_else(|| {
            crate::Error::invalid("code reload", "rebuilt game has no rules module")
        })?;
        let assets = Assets::load(rules_module)?;
        let (mut new_test_game, outcome) =
            content::start(&host.source().game.borrow_mut(), new_game, handoff)?;
        if new_test_game.is_3d() != host.source().solids.is_some() {
            return Err(crate::Error::refused(
                "T0216",
                "code reload",
                "the game changed between a Camera2d and a Camera3d, and its window is prepared for the other",
                "Stop the game and start it again.",
            ));
        }
        content::ready(
            &mut new_test_game,
            &host.source().game.borrow_mut(),
            &assets,
        )?;
        Ok((new_test_game, assets, outcome))
    })();
    match result {
        Err(error) => {
            content::reply(host.source(), req.id, Err(error));
            Ok(())
        }
        Ok((new_test_game, mut new_assets, outcome)) => {
            new_assets.keep_shaders(&new_test_game);
            if let Some(diagnostic) = &outcome.diagnostic {
                eprintln!("code reload: {diagnostic}");
            }
            if let Some(warning) = &outcome.restart_warning {
                eprintln!("{warning}");
            }
            let clamp_lines: Vec<String> = outcome
                .setting_clamps
                .iter()
                .map(crate::game::reload::SettingClamp::diagnostic)
                .collect();
            for line in &clamp_lines {
                eprintln!("{line}");
            }
            let new_tick = new_test_game.committed_tick();
            install_program(host, new_test_game, new_assets, outcome.kept_world)?;
            {
                let world = host.world_mut();
                world.renew_clock()?;
                if let Some(entry) = &mut world.scene_entry {
                    entry.publish(&world.game.borrow_mut());
                }
            }
            let mut report = content::report(&outcome, new_tick);
            report["loaded_by"] = loaded_by;
            content::reply(host.source(), req.id, Ok(report));
            Ok(())
        }
    }
}

pub(super) fn install_program(
    host: &mut RenderWorld<World, Source>,
    new_test_game: TestGame,
    new_assets: Assets,
    kept_world: bool,
) -> Result<(), GameError> {
    let new_capacity =
        u32::try_from(new_test_game.session.world.runtime.read().capacity()).unwrap_or(u32::MAX);
    #[cfg(thrum_ui)]
    let new_has_interface = new_assets.has_pictures()
        || new_test_game
            .definition
            .frames
            .iter()
            .flatten()
            .any(|frame| frame.uses_ui)
        || new_test_game.has_touch_bindings();
    #[cfg(thrum_ui)]
    let same_interface =
        new_has_interface == (host.source().interface.is_some() && !host.source().bare);
    #[cfg(not(thrum_ui))]
    let same_interface = true;

    let source = host.source();
    if kept_world
        && same_interface
        && source.assets.pending_shader.is_none()
        && source.assets.shades.supports(new_test_game.published_view())
        && source.assets.catalog.matches_prepared(&new_assets)
        && (source.solids.is_some()||source.assets.shader_names.iter().eq(new_assets.shaders.keys()))
        && scene_lighting(&source.game.borrow_mut().definition.views) == scene_lighting(&new_test_game.definition.views)
        && source.solids.as_ref().is_none_or(|solids| {
            solids.holds_levels_of(new_test_game.render_setup())
                && solids.holds_lands_of(new_test_game.published_view())
                && solids.draws(new_test_game.published_view())
        })
        && source.drawn3d.is_some() == new_test_game.definition.art.drawn.is_some()
        && (source.solids.is_none()
            || outdoors::Outdoors::draws(source.outdoors.as_ref(), new_test_game.published_view()))
        // The maps of the clouds turn with the ticks, and a save can change a paused game's sky.
        && source.game.borrow_mut().published_view().state().weather() == new_test_game.published_view().state().weather()
        && u32::try_from(source.game.borrow_mut().session.world.runtime.read().capacity()) == Ok(new_capacity)
        && new_test_game.max_particle_capacity() <= source.game.borrow_mut().max_particle_capacity()
    {
        content::install(host, new_test_game, Some(new_assets));
        return Ok(());
    }

    #[cfg(thrum_ui)]
    let new_interface_display = interface::Display::for_reload(
        Some(&new_test_game.definition.theme),
        host.source().interface_output,
    )?
    .map(|display| SceneState::new(display.read_by(&host.source().reader)));
    let cooked: Option<thrum_asset_gpu::CookedSource> = new_assets.store.clone().map(Into::into);
    let soils = cooked.clone();
    let sprite_capacity = if new_assets.frames.is_empty() {
        0
    } else {
        new_capacity
    };
    let frame_capacity = new_capacity
        .saturating_add(2048)
        .saturating_add(new_test_game.max_particle_capacity());
    let tile_capacity = if new_assets.tiles.values().any(|tiles| !tiles.is_empty()) {
        frame_capacity
    } else {
        0
    };
    let mut scene = shape_sprite_scene(frame_capacity);
    scene.set_lighting(scene_lighting(&new_test_game.definition.views));
    scene.world_capacity = new_capacity
        .checked_add(sprite_capacity)
        .and_then(|total| total.checked_add(tile_capacity))
        .ok_or_else(|| rejected("too many world sprite slots"))?;
    let (reader, contribution) =
        AssetReader::prepare(new_assets, cooked, &mut scene, (&new_test_game, false))?;
    #[cfg(thrum_ui)]
    let new_interface_config = new_interface_display
        .as_ref()
        .map(|_| interface::Display::config(&reader));
    #[cfg(not(thrum_ui))]
    let new_interface_config = None;
    let loading = reader.loading.clone();
    let stats = contribution
        .as_ref()
        .map(thrum_asset_gpu::CookedAssets::stats);
    let (drawn, drawer) = new_test_game.prepare_drawn(contribution.as_ref()).unzip();
    let still = {
        let game = host.source().game.borrow_mut();
        let link = game.session.dev_link.as_ref();
        link.is_some_and(|link| link.offscreen_extent.is_some())
    };
    let device = host.device_capabilities().clone();
    let old = host.source().solids.as_ref();
    let old_look = old.map(|solids| solids.look().0);
    let solids = old.map(|solids| {
        Solid::new(solids.reloaded(new_test_game.render_setup(), new_capacity, &device))
    });
    let (mut outside, mut parts, mut scene3d) = (None, None, None);
    if let Some(solids) = &solids {
        let lease = contribution
            .as_ref()
            .map(thrum_asset_gpu::CookedAssets::lease);
        solids.read_assets(new_test_game.published_view(), soils, lease);
        let mut scene = solids.scene().map_err(FrameError::Render)?;
        if new_test_game.definition.weather {
            scene.rain = Some(solids.standing());
        }
        reader.shades.prepare(&mut scene);
        let (drawing, places) = outdoors::prepare(new_test_game.published_view(), &mut scene)?;
        outside = Some(drawing);
        parts = Some(places);
        scene3d = Some(scene);
    }
    let over = super::overlay::over(&new_test_game, host.world_mut());
    let overlay = host.world_mut().overlay.clone();
    // The source tells of the new game before its scene is prepared: that scene is made for the
    // light that the source names, and the one that goes may have had no weather.
    let source = host.source_mut();
    {
        let mut current = source.game.borrow_mut();
        content::replace(&mut current, new_test_game, &reader.catalog);
        if let Some(link) = current.session.dev_link.as_mut() {
            link.cooked = stats;
        }
    }
    source.assets = reader;
    source.solids = solids;
    source.drawn3d = drawn;
    source.outdoors = outside;
    source.overlay = overlay;
    source.retained = RefCell::new(Retained::new(new_capacity, sprite_capacity, tile_capacity));
    source.rows = Vec::with_capacity(new_capacity as usize + 32);
    source.changes.clear();
    source.picture = None;
    source.reload_generation = source.reload_generation.saturating_add(1);
    #[cfg(thrum_ui)]
    {
        source.interface.clone_from(&new_interface_display);
        source.bare = !new_has_interface;
    }
    if let Some(scene) = scene3d {
        pollster::block_on(host.replace_scene(scene, new_interface_config))
            .map_err(|error| picture::too_large(new_capacity, error))?;
        if !still {
            govern_again(host, old_look)?;
        }
    } else {
        pollster::block_on(host.replace_sprite_scene(scene, new_interface_config))?;
    }
    let solids = host.source().solids.as_ref();
    let sea = solids.and_then(|solids| solids.cloud_sea());
    let hills = super::lands::ground(solids.map(|solids| &**solids), still);
    let made = outdoors::Made {
        models: contribution,
        hills,
        shaded: host.source().assets.shades.surfaces.is_some(),
    };
    outdoors::attach(host, made, parts, [sea, drawer, over])?;
    host.world_mut().loading = loading;
    #[cfg(thrum_ui)]
    {
        host.world_mut().interface = new_interface_display.filter(|_| new_has_interface);
    }
    Ok(())
}

/// Let a window's picture give way as the new look says, when the last one said otherwise.
fn govern_again(
    host: &mut RenderWorld<World, Source>,
    last: Option<Look>,
) -> Result<(), GameError> {
    let Some((look, reconstruction)) = host.source().solids.as_ref().map(|now| now.look()) else {
        return Ok(());
    };
    if last.is_some_and(|last| last.sampling == look.sampling && last.gives_way == look.gives_way) {
        return Ok(());
    }
    host.stop_governing();
    host.set_render_scale(thrum_render::synthetic::RenderScale::Native)?;
    device_picture::govern(&look, reconstruction, host)
}
