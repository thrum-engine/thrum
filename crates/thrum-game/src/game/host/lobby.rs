//! Register the standard lobby and its optional host panel.
mod setup;
pub use setup::HostPanel;

use crate::{
    Game, Lobby, NewGame, Scene, SceneType,
    data::value::ValueRef,
    game::{
        multiplayer::lobby::{Continue, LobbyCheckpoint, ReadyMarks, SetupSelector, SetupWire},
        screen::lobby::picture,
    },
};
use std::sync::Arc;

type PanelRegistration = Box<dyn FnOnce(&mut Scene<Lobby>) + Send>;

/// The starting scene configuration for the SDK's standard lobby.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Scene)] struct Arena;
/// let _lobby: thrum::StandardLobby = Lobby::standard().starts(Arena);
/// ```
#[derive(Default)]
#[must_use]
pub struct StandardLobby {
    start: Option<ValueRef>,
    ready: bool,
    checkpoint: Option<Continue>,
    setup: Option<(SetupWire, ValueRef)>,
    panel: Option<PanelRegistration>,
    selector: Option<SetupSelector>,
}

impl Lobby {
    /// Choose the built-in lobby screen and match controls.
    ///
    /// ```
    /// let _lobby = thrum::Lobby::standard();
    /// ```
    pub fn standard() -> StandardLobby {
        StandardLobby::default()
    }
}

impl StandardLobby {
    /// Let each seated player share their ready mark with the lobby.
    ///
    /// ```
    /// let _lobby = thrum::Lobby::standard().ready_up();
    /// ```
    pub const fn ready_up(mut self) -> Self {
        self.ready = true;
        self
    }

    /// Offer Continue from a compatible checkpoint in the host's slot.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Journey(u32);
    /// let _lobby = Lobby::standard().continues::<Journey>(Slot::AUTO);
    /// ```
    pub fn continues<T: crate::SaveType>(mut self, slot: crate::Slot) -> Self {
        self.checkpoint = Some(Continue::of::<T>(slot));
        self
    }

    /// Select the scene from a validated checkpoint using a named rule function.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Journey(u32);
    /// #[derive(Scene)] struct Region(u32);
    /// fn where_to(save: &Journey) -> Region { Region(save.0) }
    /// let _lobby = Lobby::standard().continues_with(Slot::AUTO, where_to);
    /// ```
    pub fn continues_with<T, S, F>(mut self, slot: crate::Slot, select: F) -> Self
    where
        T: crate::SaveType,
        S: SceneType,
        F: Fn(&T) -> S + Send + Sync + 'static,
    {
        self.checkpoint = Some(Continue::select::<T, S, F>(slot, select));
        self
    }

    /// Draw a panel whose changes are sent as the host's ordered setup choice.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Resource, Default)] struct Setup(u32);
    /// fn panel(ui: &mut Ui<'_>, setup: &mut Setup) {
    ///     if ui.button("Hard").clicked() { setup.0 = 2; }
    /// }
    /// let _lobby = Lobby::standard().host_panel(panel);
    /// ```
    pub fn host_panel<T, M>(mut self, panel: impl HostPanel<T, M> + Send + 'static) -> Self
    where
        T: crate::Resource + Default,
    {
        self.setup = Some((SetupWire::of::<T>(), Arc::new(T::default())));
        self.panel = Some(Box::new(move |scene| panel.add_to(scene)));
        self
    }

    /// Select the fresh starting scene from the lobby setup using a named rule function.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Resource, Default)] struct Setup(u32);
    /// #[derive(Scene)] struct Arena(u32);
    /// fn choose(setup: &Setup) -> Arena { Arena(setup.0) }
    /// let _lobby = Lobby::standard().starts_with(choose);
    /// ```
    pub fn starts_with<T, S, F>(mut self, choose: F) -> Self
    where
        T: crate::Resource + Default,
        S: SceneType,
        F: Fn(&T) -> S + Send + Sync + 'static,
    {
        self.setup
            .get_or_insert_with(|| (SetupWire::of::<T>(), Arc::new(T::default())));
        self.selector = Some(SetupSelector::of::<T, S, F>(choose));
        self.start = None;
        self
    }

    /// Choose the scene entered when play starts afresh.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Scene)] struct Arena;
    /// let _lobby = Lobby::standard().starts(Arena);
    /// ```
    pub fn starts(mut self, scene: impl SceneType) -> Self {
        self.start = Some(Arc::new(scene));
        self.selector = None;
        self
    }
}

impl NewGame {
    /// Install the standard lobby as the first scene.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Scene)] struct Arena;
    /// let _game = Game::new("Swarm").lobby(Lobby::standard().starts(Arena))
    ///     .scene(|_: &mut Scene<Arena>| {});
    /// ```
    pub fn lobby(self, lobby: StandardLobby) -> Game {
        let start = lobby.start;
        let ready = lobby.ready;
        let has_checkpoint = lobby.checkpoint.is_some();
        let continued = lobby
            .checkpoint
            .as_ref()
            .and_then(|save| save.selector.as_ref())
            .map(|select| select.scene);
        let scene_start = start.clone();
        let selected = lobby.selector.as_ref().map(|selector| selector.scene);
        let panel = lobby.panel;
        let mut game = self.scene(move |scene: &mut Scene<Lobby>| {
            if let Some(start) = scene_start {
                scene.accepts_kind(start.id(), start.label());
            }
            if ready {
                scene.resource(ReadyMarks::default());
            }
            if let Some(scene_id) = continued {
                scene.accepts_kind(scene_id, "the lobby's scene");
            }
            if has_checkpoint {
                scene.resource(LobbyCheckpoint::default());
            }
            if let Some(scene_id) = selected {
                scene.accepts_kind(scene_id, "the lobby's scene");
            }
            scene.each_frame(picture);
            if let Some(panel) = panel {
                panel(scene);
            }
        });
        game.description.lobby_start = start;
        game.description.lobby_checkpoint = lobby.checkpoint;
        game.description.lobby_selector = lobby.selector;
        if let Some((wire, default)) = lobby.setup {
            game.description.resources.push(default);
            game.description.lobby_setup = Some(wire);
        }
        game
    }
}
