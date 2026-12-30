//! Typed lobby choices are part of the compiled schedule. The match decides
//! when to open a save or sample the host panel.
use crate::{
    Error, Resource, Result, SaveType, SceneType, Slot,
    data::value::{Value, ValueRef},
    definition::{
        lobby::{Selector, SetupWire},
        restore::Decoder,
    },
    names::registered,
    rule::access::Column,
};
use std::{any::TypeId, sync::Arc};
pub(in crate::game) struct Continue {
    slot: Slot,
    decoder: Decoder,
    spatial: bool,
    columns: Vec<Column>,
    pub(in crate::game) selector: Option<Selector>,
}

impl Continue {
    pub(in crate::game) fn of<T: SaveType>(slot: Slot) -> Self {
        let mut columns = Vec::new();
        T::__kept_columns(&mut columns);
        Self {
            slot,
            decoder: Decoder::of::<T>(),
            spatial: T::__needs_spatial_set() || columns.iter().any(Column::needs_spatial_set),
            columns,
            selector: None,
        }
    }

    pub(in crate::game) const fn needs_spatial_set(&self) -> bool {
        self.spatial
    }

    pub(in crate::game) fn select<T, S, F>(slot: Slot, function: F) -> Self
    where
        T: SaveType,
        S: SceneType,
        F: Fn(&T) -> S + Send + Sync + 'static,
    {
        let mut result = Self::of::<T>(slot);
        result.selector = Some(Selector::new::<T, S, F>(function));
        result
    }

    pub(in crate::game) fn check(
        &self,
        module: Option<crate::definition::registration::RuleSource>,
    ) -> Result {
        self.slot.check()?;
        if let Some(selector) = &self.selector {
            let module = module.ok_or_else(|| {
                Error::invalid(selector.name, "continues_with needs a checked rules module")
            })?;
            module.check(selector.name, selector.named(), "continues_with")?;
        }
        Ok(())
    }

    pub(in crate::game) fn take_selector(&mut self) -> Option<Selector> {
        self.selector.take()
    }

    pub(in crate::game) fn manifest(&self) -> (&str, &str, u128, usize, Option<&str>) {
        (
            self.slot.name(),
            self.decoder.name,
            self.decoder.layout,
            self.decoder.max,
            self.selector.as_ref().map(|selector| selector.name),
        )
    }

    pub(in crate::game) fn register(&self, decoders: &mut Vec<Decoder>, columns: &mut Vec<Column>) {
        if !decoders.iter().any(|known| known.name == self.decoder.name) {
            decoders.push(self.decoder);
        }
        for &column in &self.columns {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(column);
            }
        }
    }

    pub(in crate::game) fn source(&self) -> (Slot, Decoder) {
        (self.slot, self.decoder)
    }
}
type Choose = dyn Fn(&dyn Value) -> Option<ValueRef> + Send + Sync;

pub(in crate::game) struct SetupSelector {
    pub(in crate::game) scene: TypeId,
    pub(in crate::game) setup: SetupWire,
    pub(in crate::game) name: &'static str,
    named: bool,
    choose: Box<Choose>,
}

impl SetupSelector {
    pub(in crate::game) fn of<T, S, F>(choose: F) -> Self
    where
        T: Resource + Default,
        S: SceneType,
        F: Fn(&T) -> S + Send + Sync + 'static,
    {
        Self {
            scene: TypeId::of::<S>(),
            setup: SetupWire::of::<T>(),
            name: registered::<F>(),
            named: crate::rule::RuleIdentity::of::<F>().id().is_some(),
            choose: Box::new(move |value| {
                value
                    .any()
                    .downcast_ref::<T>()
                    .map(|value| -> ValueRef { Arc::new(choose(value)) })
            }),
        }
    }

    pub(in crate::game) fn check(
        &self,
        module: Option<crate::definition::registration::RuleSource>,
    ) -> Result {
        let module = module
            .ok_or_else(|| Error::invalid(self.name, "starts_with needs a checked rules module"))?;
        module.check(self.name, self.named, "starts_with")
    }

    pub(in crate::game) fn pick(&self, value: &dyn Value) -> Option<ValueRef> {
        (self.choose)(value)
    }
}
