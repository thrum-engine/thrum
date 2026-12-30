//! Ease a value from a picture function.
use super::{Ui, key_id, nest::sound};
impl Ui<'_> {
    /// A number on its way to `to`, for something that slides, fades or grows: it starts there and,
    /// when `to` is another, takes about a third of a second to follow, quick at first. The name
    /// tells it from others. It is only for the picture, so the rules never wait for it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn bag(mut ui: Ui, open: Screen<bool>) {
    ///     let out = ui.ease("bag", if *open { 1.0 } else { 0.0 });
    ///     if out > 0.0 {
    ///         ui.at([1.0, 0.5], |ui| ui.text("Bag")).alpha(out).offset([80.0 * (1.0 - out), 0.0]);
    ///     }
    /// }
    /// ```
    pub fn ease(&mut self, name: impl std::fmt::Debug, to: f32) -> f32 {
        let to = sound(to, 0.0);
        let key = key_id(("ease", format!("{name:?}")));
        self.state.borrow_mut().eased.ask(key, to, to)
    }

    /// How far something new has come in: 0 in the first picture that asks, and 1 about a third of a
    /// second later. It starts again when a picture has not asked.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn title(mut ui: Ui) {
    ///     let new = ui.arriving("title");
    ///     ui.at([0.5, 0.2], |ui| ui.banner("Rollaway")).alpha(new).offset([0.0, 24.0 * (new - 1.0)]);
    /// }
    /// ```
    pub fn arriving(&mut self, name: impl std::fmt::Debug) -> f32 {
        let key = key_id(("arriving", format!("{name:?}")));
        self.state.borrow_mut().eased.ask(key, 0.0, 1.0)
    }
}
