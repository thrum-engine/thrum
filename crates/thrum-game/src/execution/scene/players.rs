use std::sync::Arc;

use crate::{
    Away, Error, PhaseType, Prefab, Result, Spawn,
    execution::{Invocation, ReadFunction, Rule, ScheduledFunction, params::ParameterList},
    rule::{RuleNames, RuleOrigin, RuleOutput, RuleShape},
    run::edits::Changes,
};

use super::{Plan, SpawnCallback, phase_index};
use crate::definition::scene::Landing;

/// Describe the characters and control functions of a scene.
///
/// ```
/// use thrum::prelude::*;
/// let mut scene = Scene::<()>::default();
/// scene.players().spawn(|| (Transform2d::at(0, 0),));
/// ```
pub struct PlayerLine<'a> {
    scene: &'a mut Plan,
    control: Option<usize>,
}

impl<'a> PlayerLine<'a> {
    pub(crate) fn new(scene: &'a mut Plan) -> Self {
        scene.players = true;
        Self {
            scene,
            control: None,
        }
    }

    /// Supply the prefab or read-only function that spawns each character.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the declaration takes effect even when it ends a chain"
    )]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut scene = Scene::<()>::default();
    /// scene.players().spawn(|| (Transform2d::at(0, 0),));
    /// ```
    pub fn spawn<M>(self, spawn: impl PlayerSpawn<M>) -> Self {
        if self.scene.player_spawn.is_some() {
            self.scene.invalid = Some(Error::refused(
                "T0238",
                self.scene.label,
                "two players().spawn(..) lines are registered",
                "Keep one character spawn line for this scene.",
            ));
        } else {
            self.scene.player_spawn = Some((self.scene.enter.len(), Arc::new(spawn.prepare())));
        }
        self
    }

    /// Run this function once for each character in the current roster, in seat order.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the declaration takes effect even when it ends a chain"
    )]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut scene = Scene::<()>::default();
    /// fn advance(at: &mut Transform2d) { at.position.x += Num::ONE; }
    /// scene.players().control(advance);
    /// ```
    pub fn control<M, O: RuleOutput>(
        mut self,
        function: impl RuleShape<M, O> + ScheduledFunction<M, O>,
    ) -> Self {
        let mut rule = Rule::new(function);
        rule.control = true;
        #[cfg(feature = "dev")]
        self.scene.remember_rule_order(&mut rule);
        self.control = Some(self.scene.main.len());
        self.scene.main.push((None, rule));
        self
    }

    /// Run the control line only in this phase.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the declaration takes effect even when it ends a chain"
    )]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut scene = Scene::<()>::default();
    /// #[derive(Phase)] enum Stage { Playing }
    /// scene.phases(Stage::Playing);
    /// scene.players().control(|| {}).during(Stage::Playing);
    /// ```
    pub fn during(mut self, phase: impl PhaseType) -> Self {
        if let Some(control) = self.control {
            let phase = phase_index(self.scene, phase);
            self.scene.main[control].0 = Some(phase);
        } else {
            self.before_control("during");
        }
        self
    }

    /// Refuse a call that describes a control line before there is one.
    fn before_control(&mut self, call: &str) {
        self.scene.invalid.get_or_insert_with(|| {
            Error::refused(
                "T0239",
                crate::definition::scene::named(self.scene.label),
                format!("scene.players() says .{call}(..) before any control line"),
                format!("Write .control(..) first, then .{call}(..) after it."),
            )
        });
    }

    /// Keep this line's character from being run ahead of the host alone, in a match whose world is too large to
    /// be played ahead whole. It is shown there where the host has confirmed it. In any other match everything is
    /// played ahead, and this changes nothing.
    ///
    /// The line still runs in its written order on every copy of the world.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn steer(_: Query<&Transform2d>) {}
    /// let mut scene = Scene::<()>::default();
    /// scene.players().control(steer).unpredicted();
    /// ```
    #[cfg(feature = "multiplayer")]
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the declaration also ends a control line"
    )]
    pub fn unpredicted(mut self) -> Self {
        if let Some(control) = self.control {
            self.scene.main[control].1.unpredicted = true;
        } else {
            self.before_control("unpredicted");
        }
        self
    }

    /// Choose how to handle characters whose players are away.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "the declaration takes effect even when it ends a chain"
    )]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut scene = Scene::<()>::default();
    /// scene.players().spawn(|| ()).when_away(Away::Remove);
    /// ```
    pub fn when_away(self, away: Away) -> Self {
        self.scene.away = away;
        self
    }
}

/// A prefab or a read-only function that supplies a character.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "T0240: `{Self}` cannot supply a character spawn",
    note = "A spawn function cannot take a parameter that is not a read-only rule parameter. Move writes to an ordinary rule and return an owned Spawn. A function that borrows a parameter, such as Level3d, returns `impl Spawn + use<>`."
)]
///
/// ```
/// use thrum::__derive::{PlayerSpawn, SpawnCallback};
/// let _spawn: SpawnCallback = (|| ()).prepare();
/// ```
pub trait PlayerSpawn<M> {
    /// Prepare this character description for the scene.
    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::__derive::{PlayerSpawn, SpawnCallback};
    /// let _spawn: SpawnCallback = (|| ()).prepare();
    /// ```
    fn prepare(self) -> SpawnCallback;
}

impl<F, M, O: Spawn> PlayerSpawn<(M, O)> for F
where
    F: ReadFunction<M, O>,
{
    fn prepare(self) -> SpawnCallback {
        SpawnCallback::new(self.schedule(), None)
    }
}

impl PlayerSpawn<()> for Prefab {
    fn prepare(self) -> SpawnCallback {
        SpawnCallback::new((move || self.at(0, 0)).schedule(), Some(self.kept_key()))
    }
}

impl SpawnCallback {
    fn new<O: Spawn>(function: Invocation<O>, prefab: Option<u128>) -> Self {
        let Invocation {
            name,
            signature,
            stream,
            identity,
            invoke,
        } = function;
        let mut structural = ParameterList(signature);
        structural.0.include_spatial(O::needs_spatial_set());
        structural.writer::<crate::rule::access::EntityWrites>("character landing");
        let signature = structural.0;
        let callback = Invocation {
            name,
            signature: signature.clone(),
            stream,
            identity,
            invoke: Box::new(move |context, parts, mode| {
                let (player, old) = parts.player.expect("scheduled spawn player");
                let spawn = invoke(context, parts, mode)?;
                context.changes.prepare_player_edits(
                    context.candidate,
                    parts.entities,
                    context
                        .world
                        .as_ref()
                        .expect("authoritative rule")
                        .read()
                        .capacity(),
                );
                if let Some(old) = old {
                    context.changes.retire(old);
                }
                let character = context.changes.character(player, spawn);
                Changes::finish_player_edits(context)?;
                let state = &mut context.candidate.state;
                let occupant = state
                    .players
                    .roster
                    .get_mut(player)
                    .expect("current player");
                occupant.character = Some(character);
                occupant.spawn_pending = false;
                let event = crate::CharacterSpawned { player, character };
                if matches!(parts.stage, Landing::EnteringScene | Landing::EnteringPhase)
                    && matches!(
                        context.candidate.transition,
                        Some(crate::runtime::Transition::Scene(..))
                    )
                {
                    state.players.entry_characters.push(event);
                }
                context.candidate.events.extend(std::iter::once(event));
                Ok(())
            }),
        };
        Self {
            name,
            signature,
            invoke: callback,
            prefab,
        }
    }

    pub(crate) fn register(
        &self,
        names: &mut RuleNames,
        origin: RuleOrigin,
        module: Option<crate::definition::registration::RuleSource>,
    ) -> Result {
        let callback = &self.invoke;
        callback.signature.validate_route(callback.name, "spawn")?;
        if let Some(module) = module
            && self.prefab.is_none()
        {
            callback.check_module(module, "scene.players().spawn")?;
        }
        callback.register(names, origin)
    }
}
