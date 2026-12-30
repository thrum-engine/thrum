//! Bind the SDK function items where the game assembles or runs a rule.
//! A game function with the same final word keeps its own random stream.
use std::any::TypeId;

use crate::{definition::steps, execution::Invocation};

pub(crate) fn name<O, Mode>(rule: &mut Invocation<O, Mode>) {
    bind(rule, crate::physics::step, steps::STEP_NAME);
    #[cfg(not(thrum_flat))]
    {
        bind(rule, crate::physics3d::step, steps::STEP3D_NAME);
        bind(rule, crate::walkers3d::step, steps::WALKERS3D_NAME);
        bind(rule, super::doors3d::step, steps::DOORS3D_NAME);
    }
}

fn bind<O, Mode, T: 'static>(rule: &mut Invocation<O, Mode>, _: T, name: &'static str) {
    if rule.identity.id() == Some(TypeId::of::<T>()) {
        rule.is_own::<T>(name);
    }
}
