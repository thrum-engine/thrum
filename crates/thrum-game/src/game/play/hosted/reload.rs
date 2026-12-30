//! Put a rebuilt game into the running window: its rules, frame functions and looks take over
//! between two pictures, on the device and surface that are open.

use super::{
    super::super::assets::Assets,
    Source, World, clock_of, content, outdoors,
    prepare::{FrameStart, Request, SceneAssembly, SceneRequirements, Start},
    rejected, scene_lighting,
};
use crate::TestGame;
use thrum_app::{GameError, Gpu};
use thrum_render::runtime::RenderWorld;

#[expect(
    clippy::print_stderr,
    reason = "report live code reload diagnostics and setting clamps to the tool output"
)]
pub(super) fn apply_pending(host: &mut RenderWorld<World, Source>) {
    let pending = {
        let mut game = host.source().game.borrow_mut();
        game.tools
            .link_mut()
            .as_mut()
            .and_then(|link| link.pending_code_reload.take())
    };
    let Some(req) = pending else {
        return;
    };
    let mut loaded_by = serde_json::Value::Null;
    let result = (|| -> crate::Result<_> {
        let (handoff, _loading) = {
            let mut game = host.source().game.borrow_mut();
            (
                game.take_code_handoff()?,
                game.session.diagnostics().loading(),
            )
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
        Ok((new_test_game, assets, outcome, rules_module.entry))
    })();
    match result {
        Err(error) => {
            content::reply(host.source(), req.id, Err(error));
        }
        Ok((new_test_game, mut new_assets, outcome, entry)) => {
            new_assets.keep_shaders(&new_test_game);
            let new_tick = new_test_game.committed_tick();
            if let Err(error) = install_program(host, new_test_game, new_assets, outcome.kept_world)
            {
                content::reply(
                    host.source(),
                    req.id,
                    Err(crate::Error::refused(
                        "T0216",
                        "code reload",
                        error.to_string(),
                        "The previous scene is still running. Correct the failed preparation and save again.",
                    )),
                );
                return;
            }
            // The old entry remains paired with the old scene until installation succeeds.
            host.continuous_source_mut().dev_entry = entry;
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
            let world = host.world_mut();
            if let Some(entry) = &mut world.scene_entry {
                entry.publish(&world.game.borrow_mut());
            }
            let mut report = content::report(&outcome, new_tick);
            report["loaded_by"] = loaded_by;
            content::reply(host.source(), req.id, Ok(report));
        }
    }
}

pub(super) fn install_program(
    host: &mut RenderWorld<World, Source>,
    new_test_game: TestGame,
    new_assets: Assets,
    kept_world: bool,
) -> Result<(), GameError> {
    install_checked(host, new_test_game, new_assets, kept_world, None, |scene| {
        if let Some(error) = scene.contribution_error() {
            return Err(rejected(error));
        }
        Ok(())
    })
}

pub(super) fn install_checked(
    host: &mut RenderWorld<World, Source>,
    new_test_game: TestGame,
    new_assets: Assets,
    kept_world: bool,
    allowance: Option<u64>,
    validate: impl FnOnce(&RenderWorld<World, Source>) -> Result<(), GameError>,
) -> Result<(), GameError> {
    let new_clock = clock_of(&new_test_game)?;
    let requirements = SceneRequirements::of(&new_test_game, &new_assets).map_err(rejected)?;
    let new_capacity = requirements.capacity;
    #[cfg(thrum_ui)]
    let new_has_interface = requirements.interface;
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
        && scene_lighting(source.game.borrow_mut().definition.views()) == scene_lighting(new_test_game.definition.views())
        && source.solids.as_ref().is_none_or(|solids| {
            solids.holds_levels_of(new_test_game.render_setup())
                && solids.holds_lands_of(new_test_game.published_view())
                && solids.draws(new_test_game.published_view())
        })
        && source.drawn3d.is_some() == new_test_game.definition.art().drawn.is_some()
        && (source.solids.is_none()
            || outdoors::Outdoors::draws(source.outdoors.as_ref(), new_test_game.published_view()))
        // The maps of the clouds turn with the ticks, and a save can change a paused game's sky.
        && source.game.borrow_mut().published_view().state().weather() == new_test_game.published_view().state().weather()
        && u32::try_from(source.game.borrow_mut().session.world().read().capacity()) == Ok(new_capacity)
        && new_test_game.max_particle_capacity() <= source.game.borrow_mut().max_particle_capacity()
    {
        content::install(host, new_test_game, Some(new_assets));
        host.world_mut().install_clock(new_clock);
        return Ok(());
    }

    let cooked = new_assets.store.clone().map(Into::into);
    #[cfg(feature = "multiplayer")]
    let new_test_game = super::RunningGame::Solo(Box::new(new_test_game));
    let (assembly, _) = SceneAssembly::new(
        new_test_game,
        new_assets,
        cooked,
        Start::Replacement(requirements),
    )
    .map_err(rejected)?;
    let mut budget = assembly
        .requirements
        .budget(&assembly.game, host.scene_extent());
    budget.allowance = allowance;
    // The existing shell owns its input, controls and worker throughout.
    // Preparation has no consumer for that pending stream. The temporary
    // world goes away after transferring only the validated scene.
    let mut frame = FrameStart::new(host.world().input.pending());
    frame.dev_frames.clone_from(&host.world().dev_frames);
    let source = host.source();
    let (offscreen, still) = source.draw_policy;
    let candidate = Request {
        products: std::sync::Arc::clone(source.game.borrow_mut().screens.active().asset_cache()),
        assembly,
        frame,
        offscreen,
        still,
        #[cfg(thrum_ui)]
        reader: source.reader.clone(),
        #[cfg(all(thrum_ui, feature = "multiplayer"))]
        ticket_clipboard: std::sync::Arc::clone(&source.ticket_clipboard),
        #[cfg(thrum_ui)]
        output: source.interface_output,
    };
    pollster::block_on(host.reassemble::<GameError>(
        budget,
        async move |site, _, _| {
            let gpu = Gpu {
                device: site.device,
                queue: site.queue,
                capabilities: site.capabilities,
                surface: site
                    .surface
                    .ok_or_else(|| rejected("the running window has no surface"))?,
            };
            let prepared = Box::pin(candidate.prepare(gpu)).await?;
            validate(&prepared.host)?;
            Ok(prepared.host)
        },
        |world, source, prepared, next| {
            transfer(world, source, prepared, next);
            world.install_clock(new_clock);
        },
    ))
}

/// Move recording, transport, sound and the pending pick together. The
/// shell's clock origin, controls and display observations stay with it.
fn transfer(world: &mut World, source: &mut Source, prepared: &mut World, next: &mut Source) {
    {
        let mut game = next.game.borrow_mut();
        content::handoff(
            &mut source.game.borrow_mut(),
            &mut game,
            &next.assets.catalog,
        );
        if let Some(link) = game.tools.link_mut() {
            link.cooked = next
                .assets
                .report
                .as_ref()
                .map(|(stats, _)| std::sync::Arc::clone(stats));
        }
    }
    if let Some(frames) = &world.dev_frames {
        frames.costs().lease = next.assets.report.take().map(|(_, lease)| lease);
    }
    world.game = next.game.clone();
    #[cfg(thrum_ui)]
    {
        world.interface = prepared.interface.take();
    }
    world.overlay = prepared.overlay.take();
    world.loading = prepared.loading.take();
    next.clock.set(source.clock.get());
    next.display_dt.set(source.display_dt.get());
    next.display_window = source.display_window;
    next.asked = source.asked.take();
    next.reload_generation = source.reload_generation.saturating_add(1);
}
