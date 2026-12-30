//! The lobby's typed setting. Rendering edits a copy and sends only a change.

use std::{any::TypeId, sync::Arc};

use super::{Lobby, Panel};
use crate::{
    Content, ContentType, Error, Res, Resource, Result, Scene, SceneType, Screen, Ui,
    data::value::{DecodeValue, Value, ValueRef},
    names::registered,
};

/// The screen function supplying a standard lobby's host panel.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Resource, Default)] struct Setup(u32);
/// fn panel(ui: &mut Ui<'_>, setup: &mut Setup) {
///     if ui.button("Hard").clicked() { setup.0 = 2; }
/// }
/// let _lobby = Lobby::standard().host_panel(panel);
/// ```
#[doc(hidden)]
pub trait HostPanel<T, M> {
    /// Register this screen function on the lobby.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn panel(_: &mut Ui<'_>, _: &mut Score) {}
    /// #[derive(Resource, Default)] struct Score(u32);
    /// let _lobby = Lobby::standard().host_panel(panel);
    /// ```
    fn add_to(self, scene: &mut Scene<Lobby>);
}

impl<T, F> HostPanel<T, ()> for F
where
    T: Resource + Default,
    F: Fn(&mut Ui<'_>, &mut T) + Send + Sync + 'static,
{
    fn add_to(self, scene: &mut Scene<Lobby>) {
        scene.each_frame(
            move |mut ui: Ui<'_>, value: Res<'_, T>, mut panel: Screen<'_, Panel>| {
                edit::<T>(&mut panel, &value, |value| self(&mut ui, value));
            },
        );
    }
}

impl<T, C, F> HostPanel<T, (C,)> for F
where
    T: Resource + Default,
    C: ContentType,
    F: Fn(&mut Ui<'_>, &mut T, Content<'_, C>) + Send + Sync + 'static,
{
    fn add_to(self, scene: &mut Scene<Lobby>) {
        scene.each_frame(
            move |mut ui: Ui<'_>,
                  value: Res<'_, T>,
                  content: Content<'_, C>,
                  mut panel: Screen<'_, Panel>| {
                edit::<T>(&mut panel, &value, |value| self(&mut ui, value, content));
            },
        );
    }
}

fn edit<T: Resource>(panel: &mut Panel, value: &T, edit: impl FnOnce(&mut T)) {
    if !panel.can_configure {
        return;
    }
    let shown = panel
        .setup
        .value()
        .and_then(|held| held.any().downcast_ref::<T>())
        .unwrap_or(value);
    let mut draft = shown.clone();
    edit(&mut draft);
    if !shown.same_encoding(&draft) && !panel.setup.offer(draft) {
        // The standard panel runs before the author's panel. A Start pressed
        // in this picture must not outlive a choice we cannot send.
        panel.enter = None;
    }
}

/// The screen edits the latest local choice. The replicated resource trails
/// that choice until the ordered setup returns on this player's frame.
#[derive(Clone, Default)]
pub(super) struct Draft {
    choice: Choice,
    outstanding: usize,
}

#[derive(Clone, Default)]
enum Choice {
    #[default]
    Committed,
    Pending {
        value: ValueRef,
        order: Arc<super::Sample>,
    },
    Sent(ValueRef),
    TooLarge(ValueRef),
}

impl Draft {
    pub(super) fn value(&self) -> Option<&ValueRef> {
        match &self.choice {
            Choice::Committed => None,
            Choice::Sent(value) | Choice::TooLarge(value) | Choice::Pending { value, .. } => {
                Some(value)
            }
        }
    }

    pub(super) fn offer<T: Resource>(&mut self, value: T) -> bool {
        let value: ValueRef = Arc::new(value);
        self.choice = match super::Sample::lobby_setup(&value) {
            Some(order) => Choice::Pending {
                value,
                order: Arc::new(order),
            },
            None => Choice::TooLarge(value),
        };
        !self.blocked()
    }

    pub(super) fn blocked(&self) -> bool {
        matches!(self.choice, Choice::TooLarge(_))
    }

    pub(super) fn send(&mut self) -> Option<super::Sample> {
        let Choice::Pending { value, order } = &self.choice else {
            return None;
        };
        let order = order.as_ref().clone();
        self.choice = Choice::Sent(Arc::clone(value));
        self.outstanding += 1;
        Some(order)
    }

    pub(super) fn confirm(&mut self, count: usize) {
        // Confirm by order, not value. The host can choose A, B and A again.
        self.outstanding = self.outstanding.saturating_sub(count);
        if self.outstanding == 0 && matches!(self.choice, Choice::Sent(_)) {
            self.choice = Choice::Committed;
        }
    }

    pub(super) fn take_solo(&mut self) -> Option<ValueRef> {
        let value = self.value().cloned()?;
        *self = Self::default();
        Some(value)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SetupWire {
    pub(crate) kind: TypeId,
    pub(crate) name: &'static str,
    pub(crate) decode: DecodeValue,
    pub(crate) schema: u128,
}

impl SetupWire {
    pub(super) fn of<T: Resource>() -> Self {
        Self {
            kind: TypeId::of::<T>(),
            name: registered::<T>(),
            schema: T::SCHEMA_ID,
            decode: crate::data::value::decode::<T>,
        }
    }
}

type Choose = dyn Fn(&dyn Value) -> Option<ValueRef> + Send + Sync;

pub(in crate::game) struct SetupSelector {
    pub(super) scene: TypeId,
    pub(in crate::game) setup: SetupWire,
    pub(in crate::game) name: &'static str,
    named: bool,
    choose: Box<Choose>,
}

impl SetupSelector {
    pub(super) fn of<T, S, F>(choose: F) -> Self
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

    pub(in crate::game) fn check(&self, module: Option<crate::RulesModule>) -> Result {
        let module = module
            .ok_or_else(|| Error::invalid(self.name, "starts_with needs a checked rules module"))?;
        module.check(self.name, self.named, "starts_with")
    }

    pub(super) fn pick(&self, value: &dyn Value) -> Option<ValueRef> {
        (self.choose)(value)
    }
}
