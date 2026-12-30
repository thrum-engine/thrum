//! Model readings and continuity across a live program change.
#[cfg(any(feature = "dev", debug_assertions))]
use crate::game::figures::Bodies;
use crate::{
    ClothLook, Entity, FigureLook,
    game::{TestGame, TestScreen},
};
impl TestGame {
    /// A copy of the figures' bodies.
    #[cfg(any(feature = "dev", debug_assertions))]
    pub(in crate::game) fn copy_bodies(&self) -> Bodies {
        self.screens.active().primary().figures.copy_bodies()
    }

    /// Give the figures bodies that were copied at the tick this world stands at, so that each goes
    /// on in the same stride and what it wears in the same folds.
    #[cfg(any(feature = "dev", debug_assertions))]
    pub(in crate::game) fn take_bodies(&mut self, bodies: &Bodies) {
        self.screens
            .active_mut()
            .primary_mut()
            .figures
            .take_bodies(bodies);
        self.sample_figures();
    }

    /// Go on with the bodies of the game that runs, whose world this build of it has taken over.
    /// Its window calls this at a save.
    ///
    /// ```
    /// let room = || thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {});
    /// let running = room().test().unwrap();
    /// let handoff = running.__take_reload_handoff().unwrap();
    /// let (mut next, ..) = room().__start_for_reload(&handoff).unwrap();
    /// next.__walk_on_from(&running);
    /// ```
    #[doc(hidden)]
    #[cfg(any(feature = "dev", debug_assertions))]
    pub fn __walk_on_from(&mut self, running: &Self) {
        let taken = self.session.record().initial_image.is_some()
            && self.session.world().tick() == running.session.world().tick();
        if taken && self.definition.program().rate() == running.definition.program().rate() {
            self.take_bodies(&running.copy_bodies());
        }
    }

    /// A turn starts here that will be compared with the same one after a save. In a browser new
    /// code comes with a new page, where every body begins anew, so there each begins anew now too.
    #[cfg(feature = "dev")]
    pub(in crate::game) fn start_bodies(&mut self) {
        if cfg!(target_arch = "wasm32") {
            self.sample_figures();
        }
    }

    pub(in crate::game) fn sample_figures(&mut self) {
        if self.session.world().runtime().has_current_publication() {
            self.observe_publication();
        } else if self.screens.active().primary().figures.has_no_host()
            || !self.publish_screen_page()
        {
            return;
        }
        let viewers = self.screens.active().viewers().len();
        let mut driver = self.driver();
        for viewer in 0..viewers {
            driver.select(viewer);
            driver.sample_figures();
        }
    }
}

impl TestScreen<'_> {
    /// Read how a [`Figure`](crate::Figure) stood in the last picture: its clip, its speed and each
    /// foot. `None` before a picture, or for an entity whose model does not walk.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn never_skates(game: &mut thrum::TestGame, hero: Entity) -> Result {
    ///     for _ in 0..120 {
    ///         game.step()?;
    ///         game.screen().picture(true)?;
    ///         let look = game.screen().figure(hero).expect("the hero walks");
    ///         assert!(look.planted().all(|foot| foot.slide < 0.01), "{look:?}");
    ///     }
    ///     Ok(())
    /// }
    /// ```
    pub fn figure(&self, entity: Entity) -> Option<FigureLook> {
        self.0.screens.active().primary().figures.look(entity)
    }

    /// Read how a cloth of an entity's [`Model`](crate::Model) hung in the last picture. `None`
    /// before a picture, and for one that follows the bones: far from the camera, or while a clip
    /// has the whole body.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const CLOAK: thrum::ClothPart = thrum::ClothPart::new("person", "Cloak");
    /// fn stays_out_of_the_legs(game: &mut thrum::TestGame, hero: Entity) -> Result {
    ///     for _ in 0..240 {
    ///         game.step()?;
    ///         game.screen().picture(true)?;
    ///         let cloak = game.screen().cloth(hero, CLOAK).expect("the hero wears it");
    ///         assert!(cloak.inside < 0.01, "{cloak:?}");
    ///     }
    ///     Ok(())
    /// }
    /// ```
    pub fn cloth(&mut self, entity: Entity, part: crate::ClothPart) -> Option<ClothLook> {
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .figures
            .cloth(entity, part)
    }
}
