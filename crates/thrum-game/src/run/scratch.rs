//! The reusable argument and edit storage for one simulation.
use crate::definition::column::Loans;
use std::{
    any::{Any, TypeId},
    collections::HashMap,
};

/// This belongs to one world and never follows a history entry or a page.
#[derive(Default)]
pub(crate) struct ExecutionScratch {
    #[cfg(feature = "dev")]
    diagnostics: Option<crate::fault::Diagnostics>,
    arguments: Arguments,
    changes: Option<Box<crate::run::edits::Changes>>,
    conditions: HashMap<usize, (bool, bool)>,
}

#[derive(Default)]
pub(crate) struct Arguments(HashMap<TypeId, (Loans, Box<dyn Any + Send>)>);

impl Arguments {
    pub(crate) fn get<F: 'static, S: Send + Default + 'static>(
        &mut self,
        family: bool,
    ) -> (&mut Loans, &mut S) {
        let (loans, state) = self
            .0
            .entry(TypeId::of::<F>())
            .or_insert_with(|| (Loans::new(family), Box::new(S::default())));
        (
            loans,
            state
                .downcast_mut()
                .expect("one parameter layout per rule type"),
        )
    }
}

impl ExecutionScratch {
    pub(crate) fn take_arguments(&mut self) -> Arguments {
        std::mem::take(&mut self.arguments)
    }

    pub(crate) fn return_arguments(&mut self, arguments: Arguments) {
        self.arguments = arguments;
    }

    pub(super) fn take_changes(&mut self) -> Box<crate::run::edits::Changes> {
        self.changes.take().unwrap_or_default()
    }

    pub(super) fn return_changes(&mut self, changes: Box<crate::run::edits::Changes>) {
        self.changes = Some(changes);
    }

    #[cfg(feature = "dev")]
    pub(crate) fn observe(&mut self, diagnostics: crate::fault::Diagnostics) {
        self.diagnostics = Some(diagnostics);
    }

    #[cfg(feature = "dev")]
    pub(crate) fn diagnostics(&self) -> crate::fault::Diagnostics {
        self.diagnostics
            .clone()
            .unwrap_or_else(crate::fault::Diagnostics::here)
    }

    pub(crate) fn begin(&mut self) {
        self.conditions.clear();
    }

    pub(super) fn saved(&self, key: usize) -> Option<(bool, bool)> {
        self.conditions.get(&key).copied()
    }

    pub(super) fn remember(&mut self, key: usize, decision: (bool, bool)) {
        // Conditions shared by a group are immutable and live for the entire
        // schedule. Their addresses are only lookup keys for this attempt.
        self.conditions.insert(key, decision);
    }
}
