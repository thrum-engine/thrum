//! The figures of a 3D scene: what each did at each tick, and its body on this screen.
//!
//! A [`Figure`](crate::Figure) is world state, and its body belongs to the screen that draws it. At
//! each commit [`TestGame::sample_figures`] notes where every figure went and what is under it. At
//! each picture the host walks each body through the ticks up to the picture's own, so a body
//! depends on the ticks and not on how many pictures were drawn, and poses it between the last
//! two. A body that goes undrawn for more ticks than the host keeps, 16, starts again where it is.
//! The rows of the picture and a test's readings then share that one pose.
//!
//! The host is code that a game without figures does not carry: the generated asset catalog names
//! [`host::LINK`] when it has a model with gaits, and everything else goes through the `Host` trait.
use std::collections::{BTreeMap, BTreeSet};

use super::{TestGame, TestScreen, assets::Assets};
use crate::{
    ClothLook, Entity, Error, FigureLook, Model,
    frame::model::{Name, Solid},
};

mod acting;
pub(super) mod cloths;
mod falling;
mod hands;
pub(super) mod host;
#[cfg(feature = "dev")]
mod lately;
mod stage;
mod tread;

/// The figures of one screen.
#[derive(Default)]
pub(crate) struct Figures {
    host: Option<Box<dyn host::Host>>,
    models: Models,
    /// The tick last noted.
    sampled: Option<u64>,
    /// The models already said to have no gaits.
    told: BTreeSet<u128>,
}

/// What the asset catalog says of its models as figures.
#[derive(Default)]
struct Models {
    host: Option<host::Make>,
    tailor: Option<cloths::Make>,
    /// Each model by its identity: its name, or why it cannot walk.
    known: BTreeMap<u128, Result<String, String>>,
    /// The cloths of those that have some.
    #[cfg(not(target_arch = "wasm32"))]
    cloths: BTreeMap<u128, Vec<String>>,
    /// The clips of those that walk, by their names and identities.
    clips: BTreeMap<u128, Vec<(String, u128)>>,
    /// The identities of those clips, and of the stances and the places on the body.
    own: BTreeMap<u128, BTreeSet<u128>>,
    #[cfg(not(target_arch = "wasm32"))]
    store: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    cache: std::sync::Arc<thrum_animation::AssetCache>,
}

impl Models {
    fn new(assets: &Assets, art: &super::Art) -> Self {
        let known = assets.models.iter().map(|model| {
            let walks = match &model.no_figure {
                None => Ok(model.name.clone()),
                Some(why) => Err(why.clone()),
            };
            (model.id, walks)
        });
        #[cfg(not(target_arch = "wasm32"))]
        let cloths = assets
            .models
            .iter()
            .filter(|model| !model.cloths.is_empty());
        let walks = assets.models.iter().filter(|own| own.no_figure.is_none());
        let clips = walks.map(|model| {
            let clips = model.clips.iter();
            let clips = clips.map(|clip| (clip.name.clone(), clip.id));
            (model.id, clips.collect())
        });
        let walks = assets.models.iter().filter(|own| own.no_figure.is_none());
        let own = walks.map(|model| {
            let all = model.clips.iter().chain(&model.parts);
            (model.id, all.map(|own| own.id).collect())
        });
        Self {
            host: art.figures,
            tailor: art.cloths,
            known: known.collect(),
            clips: clips.collect(),
            own: own.collect(),
            #[cfg(not(target_arch = "wasm32"))]
            cloths: cloths
                .map(|model| (model.id, model.cloths.clone()))
                .collect(),
            #[cfg(not(target_arch = "wasm32"))]
            store: assets.store.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            cache: std::sync::Arc::clone(&assets.cache),
        }
    }
}

impl Figures {
    fn ensure_host(&mut self) {
        if self.host.is_none() {
            self.host = self.models.host.map(|make| (make.0)());
        }
    }

    /// Take the models of a game's catalog.
    pub(super) fn know(&mut self, assets: &Assets, art: &super::Art) {
        self.models = Models::new(assets, art);
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        if let Some(host) = &mut self.host {
            host.renumber(renumbered);
        }
    }

    /// Ticks were played again, and `rows` says where each entity's values are now.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn find(&mut self, rows: &dyn Fn(Entity) -> Option<thrum_core::Handle>) {
        if let Some(host) = &mut self.host {
            host.find(rows);
        }
    }

    /// Take a model's gaits, cloths and clips from the renderer, which holds them already.
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn take_gaits(
        &mut self,
        model: u128,
        gaits: &std::sync::Arc<thrum_animation::Locomotion>,
        garments: &[std::sync::Arc<thrum_animation::cloth::Garment>],
        clips: &[std::sync::Arc<thrum_asset::animation::Clip>],
    ) {
        self.ensure_host();
        if let Some(host) = &mut self.host {
            if host.has_gaits(model, gaits) {
                return;
            }
            let names = self.models.clips.get(&model).map_or(&[][..], Vec::as_slice);
            let able = acting::Able::new(model, gaits, names, clips);
            let cooked = host::Cooked {
                tailor: self.models.tailor,
                gaits: std::sync::Arc::clone(gaits),
                garments: garments.to_vec(),
                able: std::sync::Arc::new(able),
            };
            host.gaits(model, cooked);
        }
    }

    /// How the last picture has a figure's body.
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn drawn(&self, entity: Entity) -> Option<host::Drawn<'_>> {
        self.host.as_ref()?.drawn(entity)
    }

    /// Whether a figure's gaits have yet to load. Until then it is not drawn, as its model was not
    /// before it loaded: at rest it would face the way its file does.
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn waits(&self, entity: Entity) -> bool {
        let model = self.host.as_ref().and_then(|host| host.waits(entity));
        model.is_some_and(|model| self.models.known.get(&model).is_some_and(Result::is_ok))
    }

    /// How the last picture had a figure.
    #[cfg(feature = "dev")]
    pub(super) fn look(&self, entity: Entity) -> Option<FigureLook> {
        self.host.as_ref()?.look(entity)
    }

    /// The worst steps of the last seconds, of one figure or of all.
    #[cfg(feature = "dev")]
    pub(super) fn worst(&self, who: Option<Entity>, most: usize) -> Vec<lately::Step> {
        let host = self.host.as_ref();
        host.map_or_else(Vec::new, |host| host.worst(who, most))
    }

    /// T0626: something that a figure is told to do or to hold with that is another model's, each
    /// once.
    fn stray(&mut self, model: &Model, named: &[(&'static str, Name)]) -> Option<Error> {
        let Solid::Asset(asset) = model.solid else {
            return None;
        };
        let id = asset.name.id();
        let own = self.models.own.get(&id)?;
        let mut strays = named.iter().filter(|(_, name)| !own.contains(&{ name.id }));
        let &(kind, name) = strays.next()?;
        self.told.insert(id ^ name.id).then(|| {
            Error::refused(
                "T0626",
                format!("a Figure with model {:?}", asset.name),
                format!("the {kind} {name:?} is of another model"),
                "Use the constants in its own model's module of the generated asset catalog. Until then the figure does without.",
            )
        })
    }

    /// T0626: a `Ragdoll` with nobody to fall, each model once.
    fn nobody(&mut self, limbs: Name) -> Option<Error> {
        self.told.insert(limbs.id).then(|| {
            Error::refused(
                "T0626",
                format!("a Ragdoll of model {limbs:?}"),
                "its entity has no Figure, so its limbs fall and nothing is drawn of them",
                "Put a Figure beside the Ragdoll and the Model it is of.",
            )
        })
    }

    /// T0624: a figure whose model cannot walk, each model once.
    fn fault(&mut self, model: &Model) -> Option<Error> {
        let (id, object, why) = match model.solid {
            Solid::Asset(asset) => {
                let id = asset.name.id();
                let why = self.models.known.get(&id)?.as_ref().err()?.clone();
                (id, format!("model {:?}", asset.name), why)
            }
            _ => (
                0,
                "a built-in shape".to_owned(),
                "it has no legs".to_owned(),
            ),
        };
        self.told.insert(id).then(|| {
            Error::refused(
                "T0624",
                object,
                format!("a Figure cannot walk it: {why}"),
                "Give the entity a rigged glTF with legs, a clip named Idle and one named Walk or Run. Until then it stands still.",
            )
        })
    }
}

/// The bodies of a screen's figures at one tick, to go back to. A tool asks for them, and so do
/// tests. An exported game holds none of this.
#[cfg(any(feature = "dev", debug_assertions))]
pub(super) struct Bodies(Option<Box<dyn host::Host>>);

impl TestGame {
    /// A copy of the figures' bodies.
    #[cfg(any(feature = "dev", debug_assertions))]
    pub(super) fn copy_bodies(&self) -> Bodies {
        Bodies(
            self.screens
                .active()
                .primary()
                .figures
                .host
                .as_ref()
                .map(|host| host.copy()),
        )
    }

    /// Give the figures bodies that were copied at the tick this world stands at, so that each goes
    /// on in the same stride and what it wears in the same folds.
    #[cfg(any(feature = "dev", debug_assertions))]
    pub(super) fn take_bodies(&mut self, bodies: &Bodies) {
        self.screens.active_mut().primary_mut().figures.host =
            bodies.0.as_ref().map(|host| host.copy());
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
    pub(super) fn start_bodies(&mut self) {
        if cfg!(target_arch = "wasm32") {
            self.sample_figures();
        }
    }

    pub(super) fn sample_figures(&mut self) {
        if self.session.world().runtime().has_current_publication() {
            self.observe_publication();
        } else if self.screens.active().primary().figures.host.is_none()
            || !self.publish_screen_page()
        {
            return;
        }
        let mut driver = self.driver();
        for viewer in 0..driver.presentation.viewers().len() {
            driver.viewer = viewer;
            driver.sample_figures();
        }
    }
}

impl super::Authority {
    pub(crate) fn collect_bodies(
        &self,
        runtime: &super::GameRuntime<Self>,
        bodies: &mut Vec<crate::ids::model::BodyPose>,
        page: &thrum_core::sim::PublicationPage,
    ) {
        let Some(permit) = self.bindings().try_read::<crate::Ragdoll>() else {
            return;
        };
        let world = runtime.read();
        let column = world.column(permit).expect("bound body column");
        page.visit(|handle, stable| {
            if let Some(doll) = column.at_slot(handle.slot) {
                let name = doll.0.name();
                bodies.push(crate::ids::model::BodyPose {
                    handle,
                    stable: stable.0,
                    limbs: name.id,
                    label: name.label,
                    shown: doll.0.shown(),
                });
            }
        });
        bodies.sort_unstable_by_key(|fall| fall.stable);
    }
}

impl super::FrameDriver<'_> {
    /// Note what every figure did at the tick just committed.
    pub(super) fn sample_figures(&mut self) {
        self.presentation.viewers_mut()[self.viewer].figures.sampled =
            Some(self.presentation.published().current().page.id().tick);
        let mut found = self.all_with::<crate::Figure>();
        found.sort_unstable_by_key(|row| row.1);
        let sockets = if found.is_empty() {
            Vec::new()
        } else {
            self.all_with::<crate::Socket>()
        };
        self.tell_figures(&found, &sockets);
        {
            let solids = if found.is_empty() {
                Vec::new()
            } else {
                self.all_with::<crate::Collider3d>()
            };
            let fallen = if found.is_empty() {
                Vec::new()
            } else {
                self.fallen()
            };
            self.walk_figures(&found, &solids, &sockets, &fallen);
        }
    }

    fn fallen(&self) -> Vec<(Entity, crate::physics3d::Shown)> {
        self.presentation
            .published()
            .current()
            .context
            .bodies
            .iter()
            .filter(|f| f.shown != crate::physics3d::Shown::Up)
            .map(|f| (Entity(f.stable), f.shown.clone()))
            .collect()
    }

    fn tell_figures(
        &mut self,
        found: &[(thrum_core::Handle, Entity, crate::Figure)],
        sockets: &[(thrum_core::Handle, Entity, crate::Socket)],
    ) {
        let mut faults = Vec::new();
        for (handle, _, figure) in found {
            let Some(model) = self.placed().read::<Model>(*handle) else {
                continue;
            };
            faults.extend(
                self.presentation.viewers_mut()[self.viewer]
                    .figures
                    .fault(&model),
            );
            let named = figure.does().named();
            if !named.is_empty() {
                faults.extend(
                    self.presentation.viewers_mut()[self.viewer]
                        .figures
                        .stray(&model, &named),
                );
            }
        }
        let context = std::sync::Arc::clone(&self.presentation.published().current().context);
        for body in &context.bodies {
            let entity = Entity(body.stable);
            let handle = body.handle;
            let limbs = Name {
                id: body.limbs,
                label: body.label,
            };
            if found.binary_search_by_key(&entity, |row| row.1).is_err() {
                faults.extend(
                    self.presentation.viewers_mut()[self.viewer]
                        .figures
                        .nobody(limbs),
                );
            } else if let Some(model) = self.placed().read::<Model>(handle) {
                let named = [("LIMBS of a Ragdoll", limbs)];
                faults.extend(
                    self.presentation.viewers_mut()[self.viewer]
                        .figures
                        .stray(&model, &named),
                );
            }
        }
        for (_, entity, socket) in sockets {
            let standing = self.placed();
            let figure = standing.parent(*entity);
            let handle = figure.and_then(|figure| standing.handle(figure));
            if let Some(model) = handle.and_then(|handle| standing.read::<Model>(handle)) {
                let named = [("socket", socket.name)];
                faults.extend(
                    self.presentation.viewers_mut()[self.viewer]
                        .figures
                        .stray(&model, &named),
                );
            }
        }
        for fault in faults {
            let line = fault.to_string();
            if self.hosted {
                crate::notice::say(&line);
            }
            self.presentation.viewers_mut()[self.viewer]
                .diagnostics
                .push(line);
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
        self.0
            .screens
            .active()
            .primary()
            .figures
            .host
            .as_ref()?
            .look(entity)
    }

    /// Read how a cloth of an entity's [`Model`] hung in the last picture. `None`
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
            .host
            .as_mut()?
            .cloth(entity, part)
    }
}

#[cfg(test)]
mod registration {
    use crate::{__derive::link_figures, __library_load_scope, Game, Scene, TestGame};

    fn shows_figures(game: &mut TestGame) -> bool {
        game.screens
            .active_mut()
            .primary_mut()
            .figures
            .ensure_host();
        game.screens.active().primary().figures.host.is_some()
    }

    #[test]
    fn a_rejected_library_cannot_enable_figures_in_a_neighbour() {
        let open = || {
            Game::new("Instruments")
                .scene(|_: &mut Scene| {})
                .test()
                .expect("game")
        };
        let mut playing = __library_load_scope(open);
        let mut changed = __library_load_scope(|| {
            link_figures();
            open()
        });
        assert!(shows_figures(&mut changed));
        drop(changed);
        assert!(!shows_figures(&mut playing));
        assert!(!shows_figures(&mut __library_load_scope(open)));
    }
}
