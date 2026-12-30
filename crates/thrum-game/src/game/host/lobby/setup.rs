//! Register the author's panel using the same staged choice as the standard controls.
use crate::{
    Content, ContentType, Lobby, Res, Resource, Scene, Screen, Ui, game::multiplayer::lobby::Panel,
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
                panel.edit::<T>(&value, |value| self(&mut ui, value));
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
                panel.edit::<T>(&value, |value| self(&mut ui, value, content));
            },
        );
    }
}
