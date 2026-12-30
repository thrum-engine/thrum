//! Departures survive one tick. A saved tick can contain more old surface
//! values than today's larger material layout permits us to allocate at load.
//! Keep those values in their checked representation until a caller borrows
//! one. Normal ticks keep reusing their vector.
use super::identity::Player;
use crate::data::{Data, DataReader, DataWriter, InvalidData, archive::SavedRows};
use std::fmt;
use std::sync::{Arc, OnceLock};

type Entry<T> = (Player, T);

pub(super) enum Departures<T: Data> {
    Live(Vec<Entry<T>>),
    Saved(Arc<Saved<T>>),
}

pub(super) struct Saved<T: Data> {
    data: SavedRows,
    count: usize,
    values: OnceLock<Vec<Entry<T>>>,
}

impl<T: Data> Saved<T> {
    const fn overhead() -> usize {
        size_of::<[usize; 2]>() + size_of::<Self>()
    }

    fn iter(&self) -> impl Iterator<Item = Entry<T>> + '_ {
        self.data.iter(self.count, |reader| {
            Entry::<T>::read(reader).expect("same checked bytes, clock and catalog")
        })
    }
}

impl<T: Data> Departures<T> {
    pub(super) fn read(reader: &mut DataReader<'_, '_>, count: usize) -> Result<Self, InvalidData> {
        // Later fields are still unread, so the whole suffix bounds this
        // field from above. Never charge a small row more than keeping it live.
        let actual = count.saturating_mul(size_of::<Entry<T>>());
        let ceiling =
            SavedRows::heap(reader.0.unread().len()).saturating_add(Saved::<T>::overhead());
        let growth = if actual > reader.0.remaining_budget() || ceiling <= actual {
            Entry::<T>::__SURFACE_STORAGE
        } else {
            0
        };
        if let Some(reservation) =
            SavedRows::reserve::<Entry<T>>(reader, count, growth, size_of::<Player>())?
        {
            for _ in 0..count {
                Entry::<T>::read(reader)?;
            }
            return Ok(Self::Saved(Arc::new(Saved {
                data: reservation.retain(reader, Saved::<T>::overhead())?,
                count,
                values: OnceLock::new(),
            })));
        }

        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(Entry::<T>::read(reader)?);
        }
        Ok(Self::Live(values))
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Live(values) => values.len(),
            Self::Saved(saved) => saved.count,
        }
    }

    pub(super) fn values(&self) -> &[Entry<T>] {
        match self {
            Self::Live(values) => values,
            Self::Saved(saved) => saved.values.get_or_init(|| saved.iter().collect()),
        }
    }

    pub(super) fn write(&self, writer: &mut DataWriter<'_, '_>) {
        // The reader validates all fields through this encoder. A check must
        // never force the whole sequence into today's representation.
        if let Self::Saved(saved) = self
            && saved.values.get().is_none()
        {
            for entry in saved.iter() {
                entry.write(writer);
            }
            return;
        }
        for entry in self.values() {
            entry.write(writer);
        }
    }

    pub(super) fn clear(&mut self) {
        match self {
            Self::Live(values) => values.clear(),
            Self::Saved(_) => *self = Self::Live(Vec::new()),
        }
    }

    pub(super) fn push(&mut self, entry: Entry<T>) {
        match self {
            Self::Live(values) => values.push(entry),
            Self::Saved(saved) => {
                let mut values = Vec::with_capacity(saved.count + 1);
                values.extend(saved.iter());
                values.push(entry);
                *self = Self::Live(values);
            }
        }
    }
}

impl<T: Data> Clone for Departures<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Live(values) => Self::Live(values.clone()),
            Self::Saved(saved) => Self::Saved(Arc::clone(saved)),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        match (self, source) {
            (Self::Live(values), Self::Live(source)) => values.clone_from(source),
            (target, source) => *target = source.clone(),
        }
    }
}

impl<T: Data> PartialEq for Departures<T> {
    fn eq(&self, other: &Self) -> bool {
        self.values() == other.values()
    }
}

impl<T: Data> fmt::Debug for Departures<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.values().fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::{Departures, Entry, Player};
    use crate::{definition::save::SlotBytes, prelude::*};

    type Pack = Option<[Material; 48]>;

    #[derive(Save)]
    #[save(max_kib = 1)]
    struct Checkpoint(PerPlayer<Pack>);

    #[test]
    fn a_departed_players_materials_keep_the_original_slot_budget() -> Result {
        // Written by 59c219a after the second player left with an empty pack.
        const BEFORE: &[u8] = b"THRUMSV1\
            \x01\x00\x00\x00\x74\x66\x67\xa5\xa7\x1d\xfb\x93\xca\x27\xd4\x19\
            \x48\x47\x24\xd0\xa0\xf2\x08\x73\x25\x87\xe4\x43\x01\x00\x01\x00\
            \x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\
            \x00\x01\x01\x00\x00\x00\x00";
        assert_eq!(size_of::<Departures<Pack>>(), size_of::<Vec<Entry<Pack>>>());
        let game = Game::new("Packing")
            .scene(|_: &mut Scene| {})
            .test_setup()
            .with_save_bytes(Slot::AUTO, BEFORE.to_vec())
            .start()?;
        let Loaded::Ready(value) = game.slot::<Checkpoint>(Slot::AUTO) else {
            panic!("a previously readable departure")
        };
        drop(game);
        assert_eq!(SlotBytes::encode(&value)?.0, BEFORE);
        let Departures::Saved(saved) = &value.0.departed else {
            panic!("the expanded pack exceeds the slot's heap allowance")
        };
        assert!(saved.values.get().is_none());
        let seat = Player { seat: 1, stay: 1 };
        assert_eq!(value.0.departed(seat), Some(&None));
        assert_eq!(SlotBytes::encode(&value)?.0, BEFORE);
        let mut too_many = value;
        too_many.0.departed.push((Player::FIRST, None));
        let other = Game::new("Packing")
            .scene(|_: &mut Scene| {})
            .test_setup()
            .with_save(Slot::AUTO, too_many)
            .start()?;
        assert!(matches!(
            other.slot::<Checkpoint>(Slot::AUTO),
            Loaded::Failed(_)
        ));
        Ok(())
    }

    #[test]
    fn a_departure_uses_the_slot_catalog_until_the_value_is_reencoded() -> Result {
        #[derive(Content)]
        struct Region;

        #[derive(Data, Default)]
        struct Gear(Option<Id<Region>>, Option<[Material; 2]>);

        #[derive(Save)]
        struct Gearbox(PerPlayer<Gear>);

        let mut items = Gearbox(PerPlayer::default());
        let gear = Gear(
            Some(test_id("ridge")),
            Some([Material::matte(Color::RED); 2]),
        );
        items.0.departed.push((Player::FIRST, gear.clone()));
        let bytes = SlotBytes::encode(&items)?.0;
        let setup = || Game::new("Packing").scene(|_: &mut Scene| {}).test_setup();
        let game = setup()
            .with_content("ridge", Region)
            .with_save_bytes(Slot::AUTO, bytes.clone())
            .start()?;
        let Loaded::Ready(value) = game.slot::<Gearbox>(Slot::AUTO) else {
            panic!("the saved record exists")
        };
        drop(game);
        let other = setup()
            .with_content("lake", Region)
            .with_save_bytes(Slot::AUTO, bytes.clone())
            .start()?;
        assert!(matches!(
            other.slot::<Gearbox>(Slot::AUTO),
            Loaded::Failed(_)
        ));
        assert_eq!(value.0.departed(Player::FIRST), Some(&gear));
        assert_eq!(SlotBytes::encode(&value)?.0, bytes);
        Ok(())
    }
}
