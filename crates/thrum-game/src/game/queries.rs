//! Queries over one committed world. Both test and bot use the same component
//! permissions and issue the same errors for absent or unread components.

use super::{Queries, WorldRun};
use crate::{
    Component, Data, Entity, Error, Filter, Result,
    names::type_name,
    player::RosterChange,
    rule::{
        access::{self, Column},
        query::matching,
    },
    runtime::collect_entities,
};

impl WorldRun {
    pub(super) fn queries<'a>(&'a self, seats: &'a [RosterChange]) -> Queries<'a> {
        Queries {
            state: &self.authority.state,
            runtime: &self.runtime,
            bindings: self.authority.bindings(),
            program: &self.authority.program,
            seats,
        }
    }
}

#[cfg(not(thrum_flat))]
impl<'a> Queries<'a> {
    pub(super) fn level3d(&self) -> crate::Level3d<'a> {
        let state = self.state;
        state
            .environment
            .level3d
            .view(None, crate::Num::ratio(1, u64::from(self.program.rate())))
    }
}

impl Queries<'_> {
    pub(super) fn character(&self, player: crate::Player) -> Result<Entity> {
        crate::Players(&self.state.players.roster)
            .character(player)
            .ok_or_else(|| {
                let cause = if crate::Players(&self.state.players.roster).status(player)
                    != crate::PlayerStatus::Gone
                {
                    "the player has no character"
                } else if self.seats.iter().any(|change| {
                    matches!(change,
                RosterChange::Join { seat, .. } if *seat == player.seat())
                }) {
                    "the player is still joining"
                } else {
                    "no such player is here"
                };
                Error::refused(
                    "T0507",
                    format!("{player:?}"),
                    cause,
                    "Use a current player with a spawned character.",
                )
            })
    }

    pub(super) fn get<T: Component>(&self, entity: Entity) -> Result<T> {
        let world = self.runtime.read();
        let column = Column::of::<T>();
        if let Some(handle) = world.handle(entity.stable())
            && world.has_component(handle, column.key)
        {
            return world
                .with(self.bindings.read::<T>(), handle, |stored| stored.0.clone())
                .map_err(|error| Error::invalid(format!("entity {entity}"), error.to_string()));
        }
        if self.is_unread(column) {
            let subject = format!("{entity:?} and {}", crate::scene::check::short(column.name));
            return Err(access::never_kept("T0502", subject, column));
        }
        Err(Error::refused(
            "T0502",
            format!("entity {entity} and {}", type_name::<T>()),
            "entity is gone or lacks the component",
            "Use a live entity that holds the requested component.",
        ))
    }

    pub(super) fn resource<T: Data>(&self) -> Result<T> {
        self.state.resource::<T>().cloned().ok_or_else(|| {
            Error::refused(
                "T0201",
                type_name::<T>(),
                "this world does not provide the resource",
                "Register the value with Game::resource or scene.resource.",
            )
        })
    }

    pub(super) fn find<F: Filter>(&self) -> Vec<Entity> {
        let world = self.runtime.read();
        let mut entities = Vec::new();
        collect_entities(&world, &mut entities);
        matching::<F>(&world, &entities, &self.state.hierarchy.tree)
    }

    fn is_unread(&self, column: Column) -> bool {
        let known = &self.program.columns;
        !known.iter().any(|known| known.key == column.key)
    }

    pub(super) fn single<F: Filter>(&self) -> Result<Entity> {
        let entities = self.find::<F>();
        if let [entity] = entities.as_slice() {
            return Ok(*entity);
        }
        let mut asked = access::Projection::default();
        F::describe(&mut asked);
        if let Some(column) = asked.present.iter().find(|column| self.is_unread(**column)) {
            return Err(access::never_kept(
                "T0304",
                type_name::<F>().into_owned(),
                *column,
            ));
        }
        Err(Error::refused(
            "T0304",
            type_name::<F>(),
            format!("Single matched {} entities", entities.len()),
            "Ensure that exactly one entity matches, or use find.",
        ))
    }
}
