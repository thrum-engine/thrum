//! The names a scene registers and the settings each named step brings.
//! The live solver binds its function item to the same name.
use std::{any::TypeId, sync::Arc};

#[cfg(test)]
mod tests;

pub(crate) mod flat;
#[cfg(not(thrum_flat))]
pub(crate) mod spatial;

/// The names the rigid-body steps are registered by.
pub(crate) const STEP_NAME: &str = "thrum::physics::step";
pub(crate) const STEP3D_NAME: &str = "thrum::physics3d::step";
/// The name the walkers' step is registered by.
#[cfg(not(thrum_flat))]
pub(crate) const WALKERS3D_NAME: &str = "thrum::walkers3d::step";

/// The name the doors' step is registered by.
#[cfg(not(thrum_flat))]
pub(crate) const DOORS3D_NAME: &str = "thrum::doors3d::step";

/// Whether a rule is one of the SDK's rigid-body steps.
pub(crate) fn is_step(rule: &str) -> bool {
    rule == STEP_NAME || rule == STEP3D_NAME
}

#[cfg(not(thrum_flat))]
pub(crate) fn step_for(settings: TypeId) -> &'static str {
    if settings == TypeId::of::<spatial::Physics3d>() {
        STEP3D_NAME
    } else {
        STEP_NAME
    }
}

/// Whether a rule is one of the SDK's own that a scene names.
#[cfg(not(thrum_flat))]
pub(crate) fn is_own(rule: &str) -> bool {
    is_step(rule) || rule == WALKERS3D_NAME || rule == DOORS3D_NAME || rule == BRING_NAME
}

#[cfg(thrum_flat)]
pub(crate) fn step_for(_: TypeId) -> &'static str {
    STEP_NAME
}

#[cfg(thrum_flat)]
pub(crate) fn is_own(rule: &str) -> bool {
    rule == STEP_NAME
}

#[cfg(thrum_flat)]
pub(crate) fn step_defaults() -> [StepDefault; 1] {
    [(STEP_NAME, || Arc::new(flat::Physics2d::default()), PLACE)]
}

/// The rule that brings in what a level file holds.
pub(crate) const BRING_NAME: &str = "thrum::level3d::bring_in";

/// Where a rigid-body step goes among a scene's rules.
const PLACE: &str =
    "Name the step once, between the rules that apply forces and the rules that read contacts.";

/// A step's settings are constructed only when the scene actually names it.
type StepDefault = (
    &'static str,
    fn() -> crate::data::value::ValueRef,
    &'static str,
);

#[cfg(not(thrum_flat))]
pub(crate) fn step_defaults() -> [StepDefault; 4] {
    [
        (STEP_NAME, || Arc::new(flat::Physics2d::default()), PLACE),
        (
            STEP3D_NAME,
            || Arc::new(spatial::Physics3d::default()),
            PLACE,
        ),
        (
            WALKERS3D_NAME,
            || Arc::new(spatial::Walkers3d::default()),
            "Name the step once, after the rules that give orders and before physics3d::step.",
        ),
        (
            DOORS3D_NAME,
            || Arc::new(spatial::Hung),
            "Name the step once, after the rules that open doors and before walkers3d::step.",
        ),
    ]
}
