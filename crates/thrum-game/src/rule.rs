//! Author-facing rule shapes and the canonical function identities recorded
//! in a world. No callback here can borrow a live world or invocation scratch.
use std::{
    any::{Any, TypeId},
    borrow::Cow,
    collections::BTreeMap,
};

use crate::{Error, Result};

pub(crate) mod access;

#[derive(Clone, Copy)]
pub(crate) struct RuleIdentity(Option<TypeId>);

impl RuleIdentity {
    /// An SDK step uses a concrete type even when its written label changes.
    pub(crate) fn sdk<T: 'static>() -> Self {
        Self(Some(TypeId::of::<T>()))
    }

    pub(crate) fn id(self) -> Option<TypeId> {
        self.0
    }
    pub(crate) fn of<F: 'static>() -> Self {
        // A named function item has its own zero-sized type. Closures and
        // function pointers cannot supply a distinct, portable name.
        let named =
            size_of::<F>() == 0 && !crate::names::registered::<F>().ends_with("::{{closure}}");
        Self(named.then(TypeId::of::<F>))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RuleOrigin {
    Scene(&'static str, u32),
    Manual,
}

impl std::fmt::Display for RuleOrigin {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scene(scene, slot) => write!(out, "scene {scene}, callback {slot}"),
            Self::Manual => out.write_str("game.run"),
        }
    }
}

struct RegisteredRule {
    identity: TypeId,
    origin: RuleOrigin,
    key: &'static str,
}

#[derive(Default)]
pub(crate) struct RuleNames(BTreeMap<Cow<'static, str>, RegisteredRule>);

impl RuleNames {
    pub(crate) fn check(&self, name: &str, identity: TypeId, origin: RuleOrigin) -> Result {
        if let Some(known) = self.0.get(crate::names::presented(name).as_ref())
            && known.identity != identity
        {
            let first = known.origin;
            return Err(Error::refused(
                "T0206",
                name,
                format!("two functions taking Random share this name at {first} and {origin}"),
                "Give one of the two functions another name.",
            ));
        }
        Ok(())
    }

    pub(crate) fn remember(&mut self, name: &'static str, identity: TypeId, origin: RuleOrigin) {
        self.0
            .entry(crate::names::presented(name))
            .or_insert(RegisteredRule {
                identity,
                origin,
                key: name,
            });
    }

    /// The portable names in the exact order used by a world image.
    pub(crate) fn counter_names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(AsRef::as_ref)
    }

    pub(crate) fn run_counters(&self) -> Vec<(&'static str, u64)> {
        // The serialized counter order is by the name the game sees.
        self.0.values().map(|rule| (rule.key, 0)).collect()
    }
}

/// Marker used to infer rule parameter types.
/// ```
/// use thrum::{Rules, Tick, __derive::Function};
/// fn require_rule(_: impl Rules<Function<((Tick,), ())>>) {}
/// require_rule(|_: Tick| {});
/// ```
#[doc(hidden)]
pub struct Function<M>(std::marker::PhantomData<M>);

/// Marker used to infer a tuple of rules.
/// ```
/// use thrum::{Rules, __derive::{Function, Group}};
/// type NoArgs = Function<((), ())>;
/// fn require_pair(_: impl Rules<Group<(NoArgs, NoArgs)>>) {}
/// require_pair((|| {}, || {}));
/// ```
#[doc(hidden)]
pub struct Group<M>(std::marker::PhantomData<M>);

/// The parameter types a function is written with, whether or not a rule can take them.
///
/// Asked first, so that the compiler knows each type and names the one that is wrong.
/// ```
/// use thrum::{Tick, __derive::RuleShape};
/// fn shaped<M>(_: impl RuleShape<M, ()>) {}
/// shaped(|_: Tick| {});
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this is not one plain function",
    note = "Give one function, not a tuple. It takes up to eight parameters of `thrum docs rules`. One can be a `#[derive(Params)]` struct that holds more."
)]
pub trait RuleShape<M, O> {}

impl<F: FnMut() -> O, O> RuleShape<(), O> for F {}

/// An ordinary rule returns nothing or a Thrum result.
/// ```
/// use thrum::__derive::RuleOutput;
/// fn require_output(_: impl RuleOutput) {}
/// require_output(());
/// require_output(thrum::Result::Ok(()));
/// ```
#[doc(hidden)]
pub trait RuleOutput: 'static {
    /// Resolve the outcome of the rule.
    /// ```
    /// use thrum::__derive::RuleOutput;
    /// assert!(().result().is_ok());
    /// let refused: thrum::Result = Err(thrum::Error::invalid("score", "overflow"));
    /// assert_eq!(refused.result().unwrap_err().code(), "T0401");
    /// ```
    /// # Errors
    /// A rule can refuse a tick.
    fn result(self) -> Result;
}

impl RuleOutput for () {
    fn result(self) -> Result {
        Ok(())
    }
}

impl RuleOutput for Result {
    fn result(self) -> Result {
        self
    }
}

#[doc(hidden)]
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Phase)] enum Stage { Play }
/// fn needs_phases(_: impl thrum::__derive::PhaseSelection) {}
/// needs_phases(Stage::Play);
/// ```
pub trait PhaseSelection: Send + Sync + 'static {
    ///
    /// ```
    /// use thrum::prelude::*;
    /// use thrum::__derive::PhaseSelection;
    /// #[derive(Phase)] enum Stage { Play, Rest }
    /// assert!(Stage::Play.has(&Stage::Play));
    /// ```
    fn has(&self, phase: &dyn Any) -> bool;

    /// The type and value of the first phase here that is none of the declared ones.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// use thrum::__derive::PhaseSelection;
    /// #[derive(Phase)] enum Stage { Play, Rest }
    /// assert!(Stage::Play.missing(&[&Stage::Play]).is_none());
    /// assert!((Stage::Play, Stage::Rest).missing(&[&Stage::Play]).is_some());
    /// ```
    fn missing(&self, declared: &[&dyn Any]) -> Option<(&'static str, String)>;
}

impl<P: crate::PhaseType> PhaseSelection for P {
    fn has(&self, phase: &dyn Any) -> bool {
        phase.downcast_ref() == Some(self)
    }

    fn missing(&self, declared: &[&dyn Any]) -> Option<(&'static str, String)> {
        let known = declared.iter().any(|phase| self.has(*phase));
        (!known).then(|| (crate::names::registered::<P>(), format!("{self:?}")))
    }
}

macro_rules! phase_selections {
    ($(($($phase:ident $index:tt),+)),+ $(,)?) => {$(
        impl<P: crate::PhaseType> PhaseSelection for ($(phase_selections!(@type P, $phase),)+) {
            fn has(&self, phase: &dyn Any) -> bool {
                let Some(phase) = phase.downcast_ref::<P>() else { return false; };
                $(phase == &self.$index)||+
            }

            fn missing(&self, declared: &[&dyn Any]) -> Option<(&'static str, String)> {
                None$(.or_else(|| self.$index.missing(declared)))+
            }
        }
    )+};
    (@type $ty:ty, $phase:ident) => { $ty };
}
phase_selections!((A 0, B 1), (A 0, B 1, C 2), (A 0, B 1, C 2, D 3));
