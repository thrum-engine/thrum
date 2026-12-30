//! A callback can change the player's saved controls and options, and ask a pad to shake.
//! A later callback may read an accepted edit immediately. Refuse only the current one's work.
use super::input::ScreenInput;
use crate::{input::remap::Remap, settings::Local};
use smallvec::SmallVec;
use std::{
    any::{Any, TypeId},
    cell::{OnceCell, RefCell, RefMut},
};

type Previous = (TypeId, Box<dyn Any + Send>);

#[derive(Default)]
pub(super) struct ChoiceDraft {
    controls: OnceCell<Remap>,
    locals: RefCell<Vec<Previous>>,
    pulses: OnceCell<SmallVec<[usize; 4]>>,
}

/// A Screen can be borrowed just to read it. Capture a registered option on its
/// first write, while the callback still holds the old value.
pub(super) struct LocalWrite<'a, T> {
    draft: &'a ChoiceDraft,
    setting: &'a Local,
    value: fn(&T) -> &dyn Any,
}

impl<T> LocalWrite<'_, T> {
    pub(super) fn remember(self, before: &T) {
        self.draft.local(*self.setting, (self.value)(before));
    }
}

impl ChoiceDraft {
    pub(super) fn on_write<'a, T: 'static>(
        &'a self,
        local: &'a [Local],
    ) -> Option<LocalWrite<'a, T>> {
        let setting = local.iter().find(|entry| entry.kind == TypeId::of::<T>())?;
        Some(LocalWrite {
            draft: self,
            setting,
            value: |value| value,
        })
    }

    /// Remember the controls only on an edit. A previous callback may still need its edit saved.
    pub(super) fn controls<'a>(&self, input: &'a ScreenInput) -> RefMut<'a, Remap> {
        let current = input.remap.borrow_mut();
        self.controls.get_or_init(|| Remap {
            changed: current.changed,
            ..current.shared()
        });
        current
    }

    /// The menu and a direct Screen borrow can touch the same registered choice.
    pub(super) fn local(&self, setting: Local, current: &dyn Any) {
        let mut locals = self.locals.borrow_mut();
        if !locals.iter().any(|(kind, _)| *kind == setting.kind) {
            locals.push((setting.kind, setting.snapshot(current)));
        }
    }

    /// Each player may be addressed in a shared picture. Their queues are append-only.
    pub(super) fn pads(&self, input: &ScreenInput) {
        self.pulses.get_or_init(|| {
            std::iter::once(input)
                .chain(input.friends.iter().map(|friend| &friend.input))
                .map(|each| each.remap.borrow().rumble.len())
                .collect()
        });
    }

    pub(super) fn rollback(self, input: &mut ScreenInput) -> Vec<Previous> {
        if let Some(mut before) = self.controls.into_inner() {
            let current = input.remap.get_mut();
            before.rumble = std::mem::take(&mut current.rumble);
            *current = before;
        }
        if let Some(pulses) = self.pulses.into_inner() {
            for (place, count) in pulses.into_iter().enumerate() {
                input.at(place).remap.get_mut().rumble.truncate(count);
            }
        }
        self.locals.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{frame::Screen, settings::For};

    #[derive(crate::Settings)]
    struct View {
        #[toggle(default = true)]
        shake: bool,
    }

    #[test]
    fn reading_a_setting_needs_no_copy_and_two_writes_keep_only_the_original() {
        let choices = ChoiceDraft::default();
        let registered = [Local::of::<View>(For::Player)];
        let value = RefCell::new(View::default());
        let mut screen = Screen {
            value: value.borrow_mut(),
            choice: choices.on_write(&registered),
            #[cfg(feature = "dev")]
            trace: None,
        };
        assert!(screen.shake);
        assert!(choices.locals.borrow().is_empty());
        screen.shake = false;
        choices.local(registered[0], &*screen);
        assert_eq!(choices.locals.borrow().len(), 1);
        assert!(
            choices.locals.borrow()[0]
                .1
                .downcast_ref::<View>()
                .unwrap()
                .shake
        );
    }
}
