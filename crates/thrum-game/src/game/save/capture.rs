//! Registration, compilation and encoding of read-only captures.
//! Slot writes and replay policy are decisions for the session.
use crate::{
    Error, Result, SaveType,
    definition::{
        registration::RuleSource,
        restore::{Decoder, RestoredValue},
        save::SlotBytes,
    },
    execution::{Invocation, ReadFunction},
    rule::access::Column,
};
use std::{any::TypeId, sync::Arc};
pub(in crate::game) struct Capture {
    kind: TypeId,
    name: &'static str,
    reader: Arc<Invocation<Captured>>,
    condition: Option<Arc<Invocation<bool>>>,
    decoder: Decoder,
    columns: Vec<Column>,
}

pub(in crate::game) struct Captured {
    value: RestoredValue,
    encode: fn(
        &RestoredValue,
        &crate::content::Catalog,
        &crate::prefab::Catalog,
        crate::Tick,
    ) -> Result<SlotBytes>,
}

impl Capture {
    pub(in crate::game) fn needs_spatial_set(&self) -> bool {
        self.columns.iter().any(Column::needs_spatial_set)
            || self.reader.signature.needs_spatial_set()
            || self
                .condition
                .as_ref()
                .is_some_and(|read| read.signature.needs_spatial_set())
    }

    /// What the capture and its condition read.
    pub(in crate::game) fn signatures(&self) -> Vec<crate::rule::access::Signature> {
        let reader = self.reader.signature.clone();
        let condition = self
            .condition
            .as_ref()
            .map(|condition| condition.signature.clone());
        std::iter::once(reader).chain(condition).collect()
    }

    pub(in crate::game) fn new<M, T: SaveType>(capture: impl ReadFunction<M, T>) -> Self {
        let Invocation {
            name,
            mut signature,
            stream,
            identity,
            invoke: captured,
        } = capture.schedule();
        signature.include_save::<T>();
        let mut columns = Vec::new();
        T::__kept_columns(&mut columns);
        Self {
            kind: TypeId::of::<T>(),
            name: crate::names::registered::<T>(),
            columns,
            reader: Arc::new(Invocation {
                name,
                signature,
                stream,
                identity,
                invoke: Box::new(move |context, parts, mode| {
                    let value = captured(context, parts, mode)?;
                    Ok(Captured {
                        value: Arc::new(value),
                        encode: |value, content, prefabs, tick| {
                            SlotBytes::checked(
                                value.downcast_ref::<T>().expect("typed save"),
                                content,
                                Some(prefabs),
                                tick,
                            )
                        },
                    })
                }),
            }),
            condition: None,
            decoder: Decoder::of::<T>(),
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(in crate::game) fn match_descriptor(
        &self,
    ) -> (&str, u128, usize, &'static str, Option<&'static str>) {
        let reader = self.reader.name;
        let condition = self.condition.as_ref().map(|cond| cond.name);
        (
            self.decoder.name,
            self.decoder.layout,
            self.decoder.max,
            reader,
            condition,
        )
    }
}

pub(in crate::game) fn check_captures(
    captures: &[Capture],
    module: Option<RuleSource>,
    columns: &mut Vec<Column>,
) -> Result<Vec<Decoder>> {
    fn check<O>(
        callback: &Invocation<O>,
        module: Option<RuleSource>,
        route: &str,
        columns: &mut Vec<Column>,
    ) -> Result {
        if let Some(module) = module {
            callback.check_module(module, route)?;
        }
        callback.random_identity()?;
        callback.signature.validate_route(callback.name, route)?;
        for (column, _) in callback.signature.columns() {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(column);
            }
        }
        Ok(())
    }
    let mut decoders = Vec::new();
    for capture in captures {
        if captures
            .iter()
            .filter(|other| other.kind == capture.kind)
            .count()
            != 1
        {
            return Err(Error::invalid(
                capture.name,
                "each save type has exactly one capture",
            ));
        }
        check(&capture.reader, module, "save capture", columns)?;
        if let Some(condition) = &capture.condition {
            check(condition, module, "save condition", columns)?;
        }
        for &column in &capture.columns {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(column);
            }
        }
        decoders.push(capture.decoder);
    }
    Ok(decoders)
}

impl Capture {
    pub(in crate::game) fn when<M>(mut self, condition: impl ReadFunction<M, bool>) -> Self {
        self.condition = Some(Arc::new(condition.schedule()));
        self
    }
    pub(in crate::game) fn kind(&self) -> TypeId {
        self.kind
    }
    pub(in crate::game) fn condition(&self) -> Option<Arc<Invocation<bool>>> {
        self.condition.clone()
    }
    pub(in crate::game) fn reader(&self) -> Arc<Invocation<Captured>> {
        Arc::clone(&self.reader)
    }
    pub(in crate::game) fn decoder(&self) -> Decoder {
        self.decoder
    }
}
impl Captured {
    pub(in crate::game) fn typed<T: SaveType>(self) -> Result<T> {
        Arc::downcast::<T>(self.value)
            .map(|value| (*value).clone())
            .map_err(|_| {
                Error::invalid(
                    crate::names::type_name::<T>(),
                    "capture returned another save type",
                )
            })
    }
    pub(in crate::game) fn encode(
        &self,
        content: &crate::content::Catalog,
        prefabs: &crate::prefab::Catalog,
        tick: crate::Tick,
    ) -> Result<SlotBytes> {
        (self.encode)(&self.value, content, prefabs, tick)
    }
}
