//! A bot reads the last commit and writes only its own next sample.

use crate::{BotTurn, Component, Data, Entity, Event, Filter, Player, Random, Result, TestPlayer};

impl<'a> BotTurn<'a> {
    /// The number of commits so far.
    ///
    /// ```
    /// fn first(turn: &thrum::BotTurn<'_>) -> bool { turn.committed_tick() == 0 }
    /// ```
    pub fn committed_tick(&self) -> u64 {
        self.queries.committed_tick()
    }

    /// The controls of the local player for the next tick.
    ///
    /// ```
    /// fn move_player(turn: &mut thrum::BotTurn<'_>) {
    ///     let _input = turn.controls();
    /// }
    /// ```
    pub fn controls(&mut self) -> &mut TestPlayer<'a> {
        &mut self.controls
    }

    /// Draw chances from the bot's own stream for this seed.
    ///
    /// ```
    /// fn roll(turn: &mut thrum::BotTurn<'_>) -> u32 { turn.random().below(6) }
    /// ```
    pub fn random(&mut self) -> &mut Random {
        self.random
    }

    /// Take what the previous tick sent, or what the first scene sent at entry.
    /// This does not consume any playtest count or screen event.
    ///
    /// ```
    /// #[derive(thrum::Event)]
    /// struct Bell;
    /// fn heard(turn: &mut thrum::BotTurn<'_>) -> bool { !turn.events::<Bell>().is_empty() }
    /// ```
    pub fn events<E: Event>(&mut self) -> Vec<E> {
        self.inbox.take::<E>()
    }

    /// Read one active resource.
    ///
    /// # Errors
    /// The resource is absent.
    ///
    /// ```
    /// #[derive(thrum::Resource)]
    /// struct Coins(u32);
    /// fn coins(turn: &thrum::BotTurn<'_>) -> thrum::Result<Coins> { turn.resource() }
    /// ```
    pub fn resource<T: Data>(&self) -> Result<T> {
        self.queries.resource()
    }

    /// Find a player's current character.
    ///
    /// # Errors
    /// The player or character is absent.
    ///
    /// ```
    /// fn hero(turn: &thrum::BotTurn<'_>) -> thrum::Result<thrum::Entity> {
    ///     turn.character(thrum::Player::FIRST)
    /// }
    /// ```
    pub fn character(&self, player: Player) -> Result<Entity> {
        self.queries.character(player)
    }

    /// Read one component from the committed tick.
    ///
    /// # Errors
    /// The entity or component is absent.
    ///
    /// ```
    /// fn place(turn: &thrum::BotTurn<'_>, id: thrum::Entity) -> thrum::Result<thrum::Transform2d> {
    ///     turn.get(id)
    /// }
    /// ```
    pub fn get<T: Component>(&self, entity: Entity) -> Result<T> {
        self.queries.get(entity)
    }

    /// Find all entities matching a filter, in spawn order.
    ///
    /// ```
    /// fn actors(turn: &thrum::BotTurn<'_>) -> Vec<thrum::Entity> {
    ///     turn.find::<thrum::With<thrum::Transform2d>>()
    /// }
    /// ```
    pub fn find<F: Filter>(&self) -> Vec<Entity> {
        self.queries.find::<F>()
    }

    /// Inspect fixed collision in the current 3D level.
    ///
    /// ```
    /// fn ground(turn: &thrum::BotTurn<'_>) -> Option<thrum::Num> {
    ///     turn.level3d().ground_height(0, 0)
    /// }
    /// ```
    #[cfg(not(thrum_flat))]
    pub fn level3d(&self) -> crate::Level3d<'a> {
        self.queries.level3d()
    }
}
