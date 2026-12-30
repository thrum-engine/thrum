//! Contact history belongs to the world. The dev readings show the last completed step.
use crate::{
    Data,
    data::{DataReader, DataWriter, InvalidData},
};
use thrum_core::profile::{StateDecode, StateEncode};
use thrum_dynamics3d::{Contacts, StepStats};

#[cfg(feature = "dev")]
use {
    super::{body::whose, cars, joints},
    crate::Num,
    thrum_dynamics3d::ContactPartner,
};

/// Every pair's contact, the level's included: the step's own world state. Beside it is what
/// the last step did, for a person or an agent to read, which is not part of the world.
/// ```
/// fn kept(contacts: &thrum::physics3d::PhysicsContacts3d) -> bool {
///     *contacts == thrum::physics3d::PhysicsContacts3d::default()
/// }
/// ```
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct PhysicsContacts3d {
    pub(super) contacts: Contacts,
    pub(super) last: StepStats,
    /// The joints as the last step left them.
    #[cfg(feature = "dev")]
    pub(super) joints: Vec<thrum_dynamics3d::JointEntry>,
    /// The cars as the last step left them.
    #[cfg(feature = "dev")]
    pub(super) cars: Vec<thrum_dynamics3d::CarEntry>,
    /// Where the bodies that the last step moved pressed something.
    #[cfg(feature = "dev")]
    pub(super) presses: Vec<thrum_dynamics3d::Press>,
}

#[cfg(all(feature = "dev", thrum_play))]
impl PhysicsContacts3d {
    pub(crate) fn joints(&self) -> &[thrum_dynamics3d::JointEntry] {
        &self.joints
    }

    pub(crate) fn cars(&self) -> &[thrum_dynamics3d::CarEntry] {
        &self.cars
    }

    pub(crate) fn presses(&self) -> &[thrum_dynamics3d::Press] {
        &self.presses
    }
}

impl PartialEq for PhysicsContacts3d {
    fn eq(&self, other: &Self) -> bool {
        self.contacts == other.contacts
    }
}

impl Data for PhysicsContacts3d {
    fn provided() -> Option<Self> {
        Some(Self::default())
    }

    const SPATIAL: bool = true;
    const SCHEMA: &'static str = "thrum::PhysicsContacts3d";
    const FORMER_SCHEMA: &'static str =
        "thrum::physics3d::PhysicsContacts3d(thrum-dynamics3d contacts)";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;

    fn same_encoding(&self, other: &Self) -> bool {
        let digest = |contacts: &Self| {
            let mut digest = thrum_core::profile::Digest::default();
            contacts.contacts.encode(&mut digest);
            digest.finish()
        };
        digest(self) == digest(other)
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.contacts.encode(writer.digest);
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        // A body at rest is kept with its shape.
        if let Some(catalog) = reader.content() {
            let hulls = std::sync::Arc::clone(catalog.scenery().hulls());
            reader.0.give(hulls);
        }
        let contacts = Contacts::decode(reader.0).map_err(|_| InvalidData)?;
        Ok(Self {
            contacts,
            ..Self::default()
        })
    }

    /// What the last step did, each touching pair, the hardest pressed first, and each joint, the
    /// most loaded first.
    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        let last = &self.last;
        let mut pairs: Vec<crate::physics::Resting> = Vec::new();
        for entry in self
            .contacts
            .entries()
            .iter()
            .filter(|entry| entry.touching())
        {
            let (a, partner) = entry.key.partner();
            let b = match partner {
                ContactPartner::Body(b) => Some(whose(b)),
                ContactPartner::LevelPiece(_) => None,
            };
            let impulse = f32::from_bits(entry.solved_impulse.to_bits());
            crate::physics::Resting::add(&mut pairs, (whose(a), b), entry.kept().len(), impulse);
        }
        let sensors = self.contacts.sensors().iter();
        let sensors: Vec<_> = sensors
            .map(|overlap| [overlap.a, overlap.b].map(|id| crate::physics::Resting::id(whose(id))))
            .collect();
        serde_json::json!({
            "last_step": {
                "awake": last.awake, "asleep": last.asleep, "woke": last.woke, "slept": last.slept,
                "pairs_tested": last.pairs, "contacts": last.active_constraints,
                "contact_points": last.solved, "events": last.events, "joints": last.joints,
                "deepest_overlap": Num(last.deepest).dev_read(),
            },
            "resting": crate::physics::Resting::read(pairs),
            "sensors": sensors,
            "joints": joints::seen(&self.joints),
            "cars": cars::seen(&self.cars),
        })
    }
}
impl crate::Resource for PhysicsContacts3d {}
