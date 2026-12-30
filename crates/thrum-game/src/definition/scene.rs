//! Scene identities, phases and allowed transitions.
use crate::{Error, PhaseType, Result, SceneType, data::value::ValueRef, ids::AuthoredField};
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
    pub(crate) saved: [u128; 2],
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Landing {
    Rules,
    LeavingScene,
    LeavingPhase,
    EnteringScene,
    EnteringPhase,
}

/// What a phase name says that no scene can hear.
pub(crate) const PHASE: &str = "T0219";

/// The phases one scene goes through: one type, and every value of it the scene can be in.
#[derive(Default)]
pub(crate) struct Phases {
    /// The type the scene's first phase named.
    pub(crate) kind: Option<TypeId>,
    /// Every value of that type which takes no fields.
    pub(crate) plain: Vec<ValueRef>,
}

/// The name a refusal gives a scene.
pub(crate) fn named(label: &'static str) -> &'static str {
    // A scene that no type names is the only one of its game.
    match label {
        "()" => "the game's one scene",
        label => label,
    }
}

pub(crate) use crate::names::short;

/// A phase as its writer spells it: `Stage::Play`, or `Wave(3)` for a struct.
pub(crate) fn spelled(kind: &str, value: &str) -> String {
    let kind = short(kind);
    let fields = value.strip_prefix(kind);
    if fields.is_some_and(|rest| rest.is_empty() || rest.starts_with(['(', ' '])) {
        value.to_owned()
    } else {
        format!("{kind}::{value}")
    }
}

/// Refuse a move to a phase the running scene doesn't have.
pub(crate) fn unknown_phase<P: PhaseType>(
    phase: &P,
    call: &str,
    scene: Option<&SceneNames>,
) -> Error {
    let kind = crate::names::registered::<P>();
    let value = spelled(kind, &format!("{phase:?}"));
    let has_phases = scene.is_some_and(|scene| {
        scene
            .phase_values
            .first()
            .is_some_and(|known| known.id() == TypeId::of::<P>())
    });
    if has_phases {
        Error::refused(
            PHASE,
            format!("phase.{call}({value})"),
            "the scene never declares that phase",
            format!("Declare it in the scene with scene.phase({value})."),
        )
    } else {
        Error::refused(
            PHASE,
            format!("phase.{call}({value})"),
            format!("the scene has no phases of type {}", short(kind)),
            format!(
                "Name its first phase in the scene with scene.phases({}::..).",
                short(kind)
            ),
        )
    }
}

/// Refuse a function that reads a phase its scene never goes through.
pub(crate) fn no_phase(rule: &str, parameter: &str, kind: &str) -> Error {
    let kind = short(kind);
    Error::refused(
        PHASE,
        format!("{rule}, {parameter}"),
        format!("the scene has no phases of type {kind}"),
        format!("Name the scene's first phase with scene.phases({kind}::..)."),
    )
}
