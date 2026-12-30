//! Scene identity, authored values and the callbacks attached to a landing.
use crate::{
    PhaseType, Result, SceneType, Seconds,
    data::value::ValueRef,
    ids::AuthoredField,
    rule::{Invocation, access::Signature},
};
use std::any::TypeId;

#[derive(Default)]
pub(crate) struct Names(pub(crate) Vec<SceneNames>);

pub(crate) struct SceneNames {
    pub(crate) id: TypeId,
    pub(crate) phase_values: Vec<ValueRef>,
    pub(crate) authored: fn(&str) -> Result<ValueRef>,
    pub(crate) fields: fn() -> Vec<AuthoredField>,
    pub(crate) schema: u128,
    pub(crate) former_schema: u128,
    #[cfg(feature = "dev")]
    pub(crate) shape: fn() -> crate::ids::FieldValue,
    pub(crate) saved: u128,
    pub(crate) portable: PortableScene,
    pub(crate) image: crate::data::image::ReadValue,
}

type PortableScene = crate::data::value::DecodeValue;

impl Names {
    pub(crate) fn phase_at(
        &self,
        scene: usize,
        phase: Option<usize>,
    ) -> Option<&dyn std::any::Any> {
        phase.map(|index| self.0[scene].phase_values[index].any())
    }

    pub(crate) fn scene<S: SceneType>(&self) -> Option<usize> {
        self.0
            .iter()
            .position(|definition| definition.id == TypeId::of::<S>())
    }

    pub(crate) fn phase<P: PhaseType>(&self, scene: usize, value: &P) -> Option<usize> {
        self.0
            .get(scene)?
            .phase_values
            .iter()
            .position(|known| known.any().downcast_ref() == Some(value))
    }

    pub(crate) fn phase_value<P: PhaseType>(&self, scene: usize, phase: usize) -> Option<&P> {
        self.0
            .get(scene)?
            .phase_values
            .get(phase)?
            .any()
            .downcast_ref()
    }
}

/// Prepared phase duration.
///
/// ```
/// use thrum::__derive::Duration;
/// let _ = Duration::Fixed(thrum::seconds(2));
/// ```
#[doc(hidden)]
pub enum Duration {
    /// A fixed phase duration.
    /// ```
    /// let _ = thrum::__derive::Duration::Fixed(thrum::seconds(2));
    /// ```
    Fixed(
        /// The fixed interval.
        /// ```
        /// let _ = thrum::__derive::Duration::Fixed(thrum::seconds(2));
        /// ```
        Seconds,
    ),
    /// A duration calculated from the world on phase entry.
    /// ```
    /// use thrum::{__derive::{Duration, RuleFunction}, seconds};
    /// let _ = Duration::Read((|| seconds(2)).compile());
    /// ```
    Read(
        /// The function prepared for entry.
        /// ```
        /// use thrum::{__derive::{Duration, RuleFunction}, seconds};
        /// let _ = Duration::Read((|| seconds(2)).compile());
        /// ```
        Invocation<Seconds>,
    ),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Landing {
    Rules,
    LeavingScene,
    LeavingPhase,
    EnteringScene,
    EnteringPhase,
}

/// Prepared character spawn, used by the scene schedule.
#[doc(hidden)]
///
/// ```
/// use thrum::__derive::{PlayerSpawn, SpawnCallback};
/// let _spawn: SpawnCallback = (|| ()).prepare();
/// ```
pub struct SpawnCallback {
    pub(crate) name: &'static str,
    pub(crate) signature: Signature,
    pub(crate) invoke: Invocation<()>,
    pub(crate) prefab: Option<u128>,
}
