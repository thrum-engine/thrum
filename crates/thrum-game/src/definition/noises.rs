//! The rule's pending noises, in the order listeners hear them.
//! The queue owns its bound and wire format. Listeners borrow each report.
mod entry;
#[cfg(test)]
mod tests;

use crate::{
    Data, Entity, Num, Seconds, Vec3,
    data::{DataReader, DataWriter, InvalidData},
};
use entry::Noise;

/// The most noises a tick takes in.
const NOISES: usize = 1_024;

/// The noises that nobody has heard yet. A rule makes one, and whoever has [`Senses3d`](crate::Senses3d) and is near enough
/// hears it in the walkers' [`step`](crate::walkers3d::step), through walls too.
/// ```
/// use thrum::prelude::*;
/// const GROUND: Layer = Layer::new("ground");
/// #[derive(Component)] struct Bell;
/// fn ring(bells: Query<&Transform3d, With<Bell>>, tick: Tick, mut noises: ResMut<Noises3d>) {
///     for at in &bells {
///         if tick.every(seconds(5)) { noises.make(at.position, 30); }
///     }
/// }
/// fn square(scene: &mut Scene) {
///     scene.ground(Ground::flat().on(GROUND));
///     scene.rules((ring, walkers3d::step));
/// }
/// Game::new("Square").scene(square).test().unwrap().step().unwrap();
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Noises3d(Vec<Noise>);

impl crate::Resource for Noises3d {}

impl Noises3d {
    /// Make a noise that carries so many metres. Everybody within them hears it. For the steps of one who
    /// listens himself, use [`make_by`](Self::make_by).
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Runs(bool);
    /// fn footsteps(walkers: Query<(&Transform3d, &Runs)>, tick: Tick, mut noises: ResMut<Noises3d>) {
    ///     for (at, runs) in &walkers {
    ///         if runs.0 && tick.every(seconds(0.3)) { noises.make(at.position, 12); }
    ///     }
    /// }
    /// ```
    pub fn make(&mut self, place: Vec3, carries: impl Into<Num>) {
        self.push(Noise {
            place,
            carries: carries.into().max(0),
            by: None,
            tells: None,
        });
    }

    /// As [`make`](Self::make), for a noise that somebody makes himself and so does not hear.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Guard;
    /// fn boots(guards: Query<(Entity, &Transform3d), With<Guard>>, tick: Tick, mut noises: ResMut<Noises3d>) {
    ///     for (guard, at) in &guards {
    ///         if tick.every(seconds(0.5)) { noises.make_by(guard, at.position, 6); }
    ///     }
    /// }
    /// ```
    pub fn make_by(&mut self, who: Entity, place: Vec3, carries: impl Into<Num>) {
        self.push(Noise {
            place,
            carries: carries.into().max(0),
            by: Some(who),
            tells: None,
        });
    }

    pub(crate) fn report(
        &mut self,
        place: Vec3,
        carries: Num,
        who: Option<Entity>,
        target: Vec3,
        ago: Seconds,
    ) {
        self.push(Noise {
            place,
            carries: carries.max(0),
            by: None,
            tells: Some((who, target, ago)),
        });
    }

    /// The caller last observed the news before this tick began.
    pub(crate) fn age_reports(&mut self, passed: Seconds) {
        for (.., ago) in self.0.iter_mut().filter_map(|noise| noise.tells.as_mut()) {
            *ago += passed;
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn sounds(&self) -> impl ExactSizeIterator<Item = Sound<'_>> {
        self.0.iter().map(Sound)
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    fn push(&mut self, noise: Noise) {
        if self.0.len() < NOISES {
            self.0.push(noise);
        }
    }
}

impl Data for Noises3d {
    fn provided() -> Option<Self> {
        Some(Self::default())
    }

    const SPATIAL: bool = true;
    const SCHEMA: &'static str = "thrum::Noises3d";
    const FORMER_SCHEMA: &'static str = "thrum::walkers3d::Noises3d(place, carries, by, tells)";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;

    fn same_encoding(&self, other: &Self) -> bool {
        let mut pairs = self.0.iter().zip(&other.0);
        self.0.len() == other.0.len() && pairs.all(|(one, two)| one.same_encoding(two))
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        u32::try_from(self.0.len()).unwrap_or(0).write(writer);
        for noise in &self.0 {
            noise.write(writer);
        }
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        let count = u32::read(reader)?;
        if usize::try_from(count).map_or(true, |count| count > NOISES) {
            return Err(InvalidData);
        }
        let noises = (0..count).map(|_| Noise::read(reader));
        noises.collect::<Result<_, _>>().map(Self)
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        self.0.iter().map(Data::dev_read).collect()
    }
}

/// A listener cannot reorder a tie or alter another listener's report.
#[derive(Clone, Copy)]
pub(crate) struct Sound<'a>(&'a Noise);

impl Sound<'_> {
    pub(crate) const fn place(self) -> Vec3 {
        self.0.place
    }

    pub(crate) const fn carries(self) -> Num {
        self.0.carries
    }

    pub(crate) const fn by(self) -> Option<Entity> {
        self.0.by
    }

    pub(crate) const fn tells(self) -> Option<(Option<Entity>, Vec3, Seconds)> {
        self.0.tells
    }
}
