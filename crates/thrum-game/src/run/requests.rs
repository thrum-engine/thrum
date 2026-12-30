//! Requests made within a rule and the transition admitted at its barrier.
use crate::{Data, Error, PhaseClock, data::value::ValueRef, definition::restore::SaveRequest};
use std::{
    any::TypeId,
    collections::HashMap,
    sync::{Arc, Mutex},
};
use thrum_core::profile::{Digest, StateEncode};

#[derive(Clone)]
pub(crate) struct SceneIntent {
    /// None for input already admitted on a recording's own timeline.
    pub(crate) from: Option<crate::Player>,
    pub(crate) target: ValueRef,
    pub(crate) restore: Option<SaveRequest>,
}

impl From<ValueRef> for SceneIntent {
    fn from(target: ValueRef) -> Self {
        Self {
            from: None,
            target,
            restore: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct SceneValues(HashMap<TypeId, SceneRing>);

#[derive(Default)]
struct SceneRing {
    entries: Vec<ValueRef>,
    next: usize,
}

impl SceneValues {
    pub(crate) fn store<T: Data>(&mut self, value: T) -> ValueRef {
        let pool = self.0.entry(TypeId::of::<T>()).or_default();
        for _ in 0..pool.entries.len() {
            let index = pool.next;
            pool.next = (index + 1) % pool.entries.len();
            let entry = &mut pool.entries[index];
            if let Some(stored) = Arc::get_mut(entry) {
                *stored
                    .any_mut()
                    .downcast_mut::<T>()
                    .expect("typed scene value pool") = value;
                return Arc::clone(entry);
            }
        }
        let value: ValueRef = Arc::new(value);
        pool.entries.push(Arc::clone(&value));
        value
    }
}

#[derive(Clone)]
pub(crate) enum Transition {
    Scene(usize, ValueRef),
    Phase(usize),
}

impl PartialEq for Transition {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Scene(index, value), Self::Scene(rhs, other)) => {
                index == rhs && value.equals(other.as_ref())
            }
            (Self::Phase(index), Self::Phase(rhs)) => index == rhs,
            _ => false,
        }
    }
}

impl Transition {
    pub(crate) fn encode(&self, digest: &mut Digest<'_>) {
        match self {
            Self::Scene(index, value) => {
                0_u8.encode(digest);
                (*index as u64).encode(digest);
                value.encode_value(digest);
            }
            Self::Phase(index) => {
                1_u8.encode(digest);
                (*index as u64).encode(digest);
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct SceneValue(pub(crate) ValueRef);

impl PartialEq for SceneValue {
    fn eq(&self, other: &Self) -> bool {
        self.0.equals(other.0.as_ref())
    }
}

#[derive(Default)]
pub(crate) struct Requests {
    pub(crate) next: Option<Transition>,
    pub(crate) resume: Option<(usize, PhaseClock)>,
    /// The ticks a blow asks the world to stand still.
    pub(crate) still: u16,
    pub(crate) error: Option<Error>,
}

impl crate::space::requests::Refuse for Mutex<Requests> {
    fn refuse(&self, error: Error) {
        self.lock()
            .expect("spatial request")
            .error
            .get_or_insert(error);
    }
}
