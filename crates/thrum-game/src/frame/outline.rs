//! Outlines round 3D things, and the numbers by which a game's picture shader knows them.
use std::{cell::RefCell, collections::BTreeMap};

use crate::{Color, Entity};

use super::{EventCursor, FrameArgument, FrameContext, look::Looks};

/// What one picture draws round one entity's model, and the number that it goes by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Marked {
    pub(crate) outline: Option<Color>,
    pub(crate) tag: u8,
}

/// The marks of one picture.
pub(crate) type MarkedModels = BTreeMap<Entity, Marked>;

/// Draws outlines round the models of a 3D scene in this picture, for a frame function: what can be picked
/// up, who is aimed at, where the next clue lies.
///
/// A line goes round what is seen of a thing, over everything but the interface, as it stands on this
/// screen: in its pose, with its holes. Ask in every picture.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Component)] struct Pickup;
/// #[derive(Resource)] struct Reach { nearest: Option<Entity> }
/// fn show_the_nearest(reach: Res<Reach>, mut outlines: Outlines) {
///     if let Some(thing) = reach.nearest { outlines.draw(thing, Color::GOLD); }
/// }
/// ```
pub struct Outlines<'a>(&'a RefCell<Looks>);

impl Outlines<'_> {
    fn change(&mut self, entity: Entity, change: impl FnOnce(&mut Marked)) {
        change(self.0.borrow_mut().marked.entry(entity).or_default());
    }

    /// Draw a line of this colour round an entity's model. An entity without a model has none. A picture
    /// takes eight colours.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Pickup;
    /// fn show_all(pickups: Query<Entity, With<Pickup>>, mut outlines: Outlines) {
    ///     for pickup in &pickups { outlines.draw(pickup, Color::WHITE); }
    /// }
    /// ```
    pub fn draw(&mut self, entity: Entity, color: Color) {
        self.change(entity, |marked| marked.outline = Some(color));
    }

    /// Give an entity's model a number for the scene's own picture shader, which reads it as `sample.tag`
    /// wherever the model is seen, and 0 everywhere else.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Component)] struct Ghost;
    /// fn tell_ghosts(ghosts: Query<Entity, With<Ghost>>, mut outlines: Outlines) {
    ///     for ghost in &ghosts { outlines.tag(ghost, 1); }
    /// }
    /// ```
    pub fn tag(&mut self, entity: Entity, number: u8) {
        self.change(entity, |marked| marked.tag = number);
    }
}

impl FrameArgument for Outlines<'_> {
    type Scratch = ();
    type Item<'a> = Outlines<'a>;

    fn needs(needs: &mut Vec<super::Need>) {
        needs.push(super::Need::of::<Outlines<'static>>(super::NeedKind::Deep));
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Self::Item<'a>> {
        Ok(Outlines(context.looks))
    }
}

impl super::Need {
    /// Whether what asks for it draws outlines.
    pub(crate) fn outlines(&self) -> bool {
        self.id == std::any::TypeId::of::<Outlines<'static>>()
    }
}
