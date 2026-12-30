//! Apply data-only edits at a frame boundary. Preparing a fresh game reruns
//! every typed content validator. It uses the running module's registrations,
//! compiled Rust and cooked assets, then installs the same handoff.
use super::{RenderWorld, RunningGame, Source, TestGame, World};
use crate::game::reload::{ReloadHandoff, ReloadOutcome};
use serde_json::{Value, json};
use std::cell::RefCell;

/// Start the next build on the running game's world and save slots.
pub(super) fn start(
    running: &TestGame,
    mut next: crate::Game,
    handoff: ReloadHandoff,
) -> crate::Result<(TestGame, ReloadOutcome)> {
    #[cfg(target_os = "macos")]
    next.diagnostics.follow(running.session.diagnostics());
    next.description.save_setup = running.session.saves().storage.hand_on();
    next.description.save_setup.options = running.options_now();
    next.start_for_reload(handoff)
}

pub(super) fn ready(
    game: &mut TestGame,
    prior: &TestGame,
    assets: &crate::game::assets::Assets,
) -> crate::Result<()> {
    // A replacement in this host continues to read the same published rigs.
    #[cfg(not(thrum_flat))]
    game.screens
        .active_mut()
        .use_products(prior.screens.active());
    assets.verify(game)?;
    // First, so that the recording that begins here knows of it.
    game.screens.active_mut().primary_mut().tool_hold = prior.screens.active().primary().tool_hold;
    game.retain_inputs()?;
    // A structural fallback starts a new scene. Preserve the agent's pause
    // using the same recorded pause commit as an initial MCP start.
    if game.session.record().initial_image.is_none()
        && prior.session.world().state().paused()
        && !game.session.world().state().paused()
    {
        game.pause();
        game.step()?;
    }
    game.session.services_mut().hosted = true;
    game.session.inbox().clear();
    Ok(())
}

pub(in crate::game::play) fn report(outcome: &ReloadOutcome, tick: u64) -> Value {
    json!({"kept_world":outcome.kept_world,"tick":tick,"diagnostic":outcome.diagnostic,
        "restart_warning":outcome.restart_warning,
        "setting_clamps":outcome.setting_clamps.iter().map(crate::game::reload::SettingClamp::diagnostic).collect::<Vec<_>>()})
}

/// Keep the mix and its device, so that music and loops play on, and tell it what the next game
/// is made of. In a browser, code changes start a new page, which makes its own at boot.
#[cfg(all(
    feature = "sound",
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
fn keep_sound(
    current: &mut RunningGame,
    next: &mut TestGame,
    assets: &crate::game::assets::Assets,
) {
    let deep = next.is_3d();
    #[cfg(not(target_arch = "wasm32"))]
    let rains = next.definition.weather();
    let speaker = next.screens.active_mut().primary_mut().speaker.get_mut();
    speaker.carry_on(current.screens.active_mut().primary_mut().speaker.get_mut());
    #[cfg(not(target_arch = "wasm32"))]
    if speaker.output.is_none() {
        crate::sound::output::device::open(
            speaker,
            &assets.sounds,
            &assets.tracks,
            assets.store.as_deref(),
            [deep, rains, true],
        );
    }
    if let Some(output) = &mut speaker.output {
        output.catalogue(&assets.sounds, &assets.tracks, deep);
    }
}

pub(super) fn replace(
    current: &mut RunningGame,
    mut next: TestGame,
    assets: &crate::game::assets::Assets,
) {
    handoff(current, &mut next, assets);
    #[cfg(feature = "multiplayer")]
    {
        *current = RunningGame::Solo(Box::new(next));
    }
    #[cfg(not(feature = "multiplayer"))]
    {
        *current = next;
    }
}

/// Called only after the replacement has passed the last fallible check.
pub(super) fn handoff(
    current: &mut RunningGame,
    next: &mut TestGame,
    assets: &crate::game::assets::Assets,
) {
    let _ended = current.finish_recording_at_reload();
    #[cfg(target_os = "macos")]
    next.session
        .record_mut()
        .take_recovery(current.session.record_mut());
    #[cfg(all(
        feature = "sound",
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    keep_sound(current, next, assets);
    #[cfg(not(all(
        feature = "sound",
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )))]
    let _ = assets;
    next.__walk_on_from(current);
    next.session.diagnostics().often();
    next.set_link(current.tools.link_mut().take());
    // It still knows what it holds.
    next.session.services_mut().held_before.clear();
    // The maker's hand is still on what it tuned.
    *next.screens.active_mut().tuned_mut() =
        std::mem::take(current.screens.active_mut().tuned_mut());
    // What it draws next owes nothing to the last game's pictures.
    #[cfg(target_os = "macos")]
    if let Some(link) = next.tools.link_mut() {
        link.unseen_ticks = crate::game::host::screen::MOST_UNSEEN;
    }
    next.screens.active_mut().primary_mut().tool_hold =
        current.screens.active().primary().tool_hold;
    next.screens.active_mut().primary_mut().view3d_cuts +=
        current.screens.active().primary().view3d_cuts;
    // A world that begins again looks where its scene says, if it says so.
    if next.committed_tick() != 0 || !next.screens.active().primary().input.aimed {
        next.screens
            .active_mut()
            .primary_mut()
            .input
            .carry_looks(&current.screens.active().primary().input);
    }
    next.carry_seats(current);
    next.screens.active_mut().primary_mut().input.touch.visible |=
        current.screens.active().primary().input.touch.visible;
    next.screens.active_mut().primary_mut().input.device =
        current.screens.active().primary().input.device;
    next.session
        .saves_mut()
        .storage
        .carry_on(&mut current.session.saves_mut().storage);
    next.session.warnings().append(current.session.warnings());
    next.carry_choices(current);
}

pub(super) fn reply(source: &Source, id: u64, result: crate::Result<Value>) {
    let mut game = source.game.borrow_mut();
    let tick = game.committed_tick();
    if let Some(link) = game.tools.link_mut() {
        link.send(&match result {
            Ok(value) => json!({"id":id,"tick":tick,"result":value}),
            Err(error) => crate::game::refusal(id, tick, &error),
        });
        link.flush();
    }
}

fn prepare(source: &Source) -> crate::Result<(TestGame, ReloadOutcome)> {
    let mut current = source.game.borrow_mut();
    let handoff = current.take_content_handoff()?;
    let entry = source
        .dev_entry
        .ok_or_else(|| crate::Error::invalid("content", "a development entry is required"))?;
    let candidate = crate::library::with_set(current.definition.program().library_set, entry);
    let (mut game, outcome) = start(&current, candidate, handoff)?;
    ready(&mut game, &current, &source.assets.catalog)?;
    Ok((game, outcome))
}

pub(super) fn apply(host: &mut RenderWorld<World, Source>) {
    let id = host
        .source()
        .game
        .borrow_mut()
        .tools
        .link_mut()
        .as_mut()
        .and_then(|link| link.pending_content.take());
    let Some(id) = id else { return };
    let (next, outcome) = match prepare(host.source()) {
        Ok(value) => value,
        Err(error) => {
            reply(host.source(), id, Err(error));
            return;
        }
    };
    let report = report(&outcome, next.committed_tick());
    install(host, next, None);
    let world = host.world_mut();
    if let Some(entry) = &mut world.scene_entry {
        entry.publish(&world.game.borrow_mut());
    }
    reply(host.source(), id, Ok(report));
}

/// Install a validated world with unchanged prepared sprite and UI resources.
/// Cut extraction history even if the image has the same tick and stable IDs.
pub(super) fn install(
    host: &mut RenderWorld<World, Source>,
    next: TestGame,
    assets: Option<crate::game::assets::Assets>,
) {
    #[cfg(thrum_ui)]
    if let Some(display) = &host.source().interface {
        display
            .borrow_mut()
            .clear_for_reload(&next.definition.theme());
    }
    let capacity =
        u32::try_from(next.session.world().read().capacity()).expect("validated world capacity");
    let device = host.device_capabilities().clone();
    let source = host.source_mut();
    if let Some(assets) = assets {
        source.assets.catalog = assets;
    }
    replace(&mut source.game.borrow_mut(), next, &source.assets.catalog);
    if let Some(solids) = &mut source.solids {
        let next = solids.reloaded(source.game.borrow_mut().render_setup(), capacity, &device);
        solids.hand_pictures(&next);
        **solids = next;
    }
    let retained = source.retained.get_mut().emptied();
    source.retained = RefCell::new(retained);
    source.picture = None;
    source.rows.clear();
    source.changes.clear();
    source.reload_generation = source.reload_generation.saturating_add(1);
}
