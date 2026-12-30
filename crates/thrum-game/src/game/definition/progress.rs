//! A game declares one value type, codec and ownership rule for each progress slot.
//! The caller brings the resources or roster that belong to its committed endpoint.
#[cfg(feature = "multiplayer")]
use crate::definition::profile;
use crate::{
    Data, Error, Loaded, PerPlayer, Player, Players, Resource, Result, SaveType, Slot,
    data::value::{Value, ValueRef},
    definition::{
        resources::{ResourceLayout, Resources},
        restore::initial,
        save::SlotBytes,
    },
    player::Roster,
};
use std::{any::TypeId, collections::BTreeSet, sync::Arc};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::game) enum Owner {
    Game,
    Player,
}

type ConfirmedValue = fn(&Resources, Player) -> Option<&dyn Value>;
#[cfg(all(feature = "multiplayer", thrum_play))]
type Bring = fn(&mut Resources, &dyn Value);
type InitialValue = fn(
    Option<&SlotBytes>,
    &crate::content::Catalog,
    &Roster,
) -> (ValueRef, Result<SlotBytes>, Unread);
/// Why a slot that holds something could not be read.
type Unread = Option<String>;

pub(in crate::game) struct Persisted {
    slot: Slot,
    owner: Owner,
    kind: TypeId,
    /// The save type itself, which `kind` holds for each player in a profile.
    saves: TypeId,
    spatial: bool,
    name: &'static str,
    reserve: fn(&mut ResourceLayout) -> Result,
    initial: InitialValue,
    confirmed: ConfirmedValue,
    /// Put the value of the player on this machine into their solo world.
    #[cfg(all(feature = "multiplayer", thrum_play))]
    bring: Bring,
    encode: fn(&dyn Value, &crate::content::Catalog) -> Result<SlotBytes>,
    matches: fn(&SlotBytes, &crate::content::Catalog) -> bool,
    is_former: fn(&SlotBytes) -> bool,
    #[cfg(feature = "multiplayer")]
    profile: Option<profile::Spec>,
    #[cfg(feature = "multiplayer")]
    layout: u128,
}

/// Validate all scenes before opening any slot, including scenes entered only after startup.
pub(in crate::game) fn check_progress<'a>(
    persisted: &[Persisted],
    resources: impl Iterator<Item = &'a ValueRef>,
    mut globals: ResourceLayout,
) -> Result {
    if persisted.is_empty() {
        return Ok(());
    }
    let mut names = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    let declared = resources.map(|value| value.id()).collect::<BTreeSet<_>>();
    for entry in persisted {
        entry.slot.check()?;
        if !names.insert(entry.slot.name().to_ascii_lowercase())
            || !kinds.insert(entry.kind)
            || declared.contains(&entry.kind)
            || declared.contains(&entry.saves)
        {
            return Err(Error::invalid(
                entry.name,
                "duplicate saved slot or world resource",
            ));
        }
        (entry.reserve)(&mut globals)?;
    }
    Ok(())
}

#[cfg(feature = "multiplayer")]
pub(in crate::game) fn profiles(persisted: &[Persisted]) -> Vec<profile::Spec> {
    persisted.iter().filter_map(|entry| entry.profile).collect()
}

impl Persisted {
    pub(in crate::game) const fn has_spatial_data(&self) -> bool {
        self.spatial
    }

    pub(in crate::game) const fn kind(&self) -> TypeId {
        self.kind
    }

    /// The type of the value the slot keeps.
    pub(in crate::game) const fn saves(&self) -> TypeId {
        self.saves
    }

    pub(in crate::game) fn new<T: SaveType + Resource + Default>(slot: Slot, owner: Owner) -> Self {
        let (initial, confirmed): (InitialValue, ConfirmedValue) = if owner == Owner::Player {
            (player_value::<T>, |resources, player| {
                let profile = resources.get::<PerPlayer<T>>()?;
                Some(profile.get(player)?)
            })
        } else {
            (game_value::<T>, |resources, _| Some(resources.get::<T>()?))
        };
        Self {
            slot,
            owner,
            kind: if owner == Owner::Game {
                TypeId::of::<T>()
            } else {
                TypeId::of::<PerPlayer<T>>()
            },
            reserve: if owner == Owner::Game {
                ResourceLayout::reserve::<T>
            } else {
                ResourceLayout::reserve::<PerPlayer<T>>
            },
            saves: TypeId::of::<T>(),
            spatial: crate::data::needs_spatial_set::<T>() || T::__needs_spatial_set(),
            name: crate::names::registered::<T>(),
            initial,
            confirmed,
            #[cfg(all(feature = "multiplayer", thrum_play))]
            bring: if owner == Owner::Player {
                |resources, value| {
                    if let Some(profile) = resources.get_mut::<PerPlayer<T>>()
                        && let Some(own) = profile.get_mut(Player::FIRST)
                    {
                        value.copy_to(own);
                    }
                }
            } else {
                |resources, value| {
                    if let Some(saved) = resources.get_mut::<T>() {
                        value.copy_to(saved);
                    }
                }
            },
            encode: |value, content| {
                SlotBytes::checked(
                    value.any().downcast_ref::<T>().expect("typed progress"),
                    content,
                    None,
                    crate::Tick::test(0),
                )
            },
            matches: |bytes, content| matches!(bytes.read::<T>(content), Loaded::Ready(_)),
            is_former: SlotBytes::is_former::<T>,
            #[cfg(feature = "multiplayer")]
            profile: (owner == Owner::Player).then(|| profile::Spec::of::<T>(slot)),
            #[cfg(feature = "multiplayer")]
            layout: T::LAYOUT,
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(in crate::game) fn match_descriptor(&self) -> (&str, &str, u128, bool) {
        (
            self.slot.name(),
            self.name,
            self.layout,
            self.owner == Owner::Player,
        )
    }
}

fn game_value<T: SaveType + Resource + Default>(
    bytes: Option<&SlotBytes>,
    content: &crate::content::Catalog,
    _: &Roster,
) -> (ValueRef, Result<SlotBytes>, Unread) {
    let (value, unread) = initial::<T>(bytes, content);
    let bytes = SlotBytes::encode(&value);
    (Arc::new(value), bytes, unread)
}

fn player_value<T: SaveType + Resource + Default>(
    bytes: Option<&SlotBytes>,
    content: &crate::content::Catalog,
    roster: &Roster,
) -> (ValueRef, Result<SlotBytes>, Unread) {
    let (value, unread) = initial::<T>(bytes, content);
    let bytes = SlotBytes::encode(&value);
    let mut profile = PerPlayer::<T>::default();
    Data::update_players(&mut profile, Players(roster), true);
    if let Some(local) = profile.get_mut(Player::FIRST) {
        *local = value;
    }
    (Arc::new(profile), bytes, unread)
}

impl Persisted {
    pub(in crate::game) fn slot(&self) -> Slot {
        self.slot
    }
    pub(in crate::game) fn owner(&self) -> Owner {
        self.owner
    }
    pub(in crate::game) fn name(&self) -> &'static str {
        self.name
    }
    pub(in crate::game) fn read(
        &self,
        bytes: Option<&SlotBytes>,
        content: &crate::content::Catalog,
        roster: &Roster,
    ) -> (ValueRef, Result<SlotBytes>, Unread) {
        (self.initial)(bytes, content, roster)
    }
    pub(in crate::game) fn confirmed<'a>(
        &self,
        resources: &'a Resources,
        player: Player,
    ) -> Option<&'a dyn Value> {
        (self.confirmed)(resources, player)
    }
    pub(in crate::game) fn encode(
        &self,
        value: &dyn Value,
        content: &crate::content::Catalog,
    ) -> Result<SlotBytes> {
        (self.encode)(value, content)
    }
    pub(in crate::game) fn matches(
        &self,
        bytes: &SlotBytes,
        content: &crate::content::Catalog,
    ) -> bool {
        (self.matches)(bytes, content)
    }
    pub(in crate::game) fn is_former(&self, bytes: &SlotBytes) -> bool {
        (self.is_former)(bytes)
    }
    #[cfg(all(feature = "multiplayer", thrum_play))]
    pub(in crate::game) fn bring(&self, resources: &mut Resources, value: &dyn Value) {
        (self.bring)(resources, value);
    }
}
