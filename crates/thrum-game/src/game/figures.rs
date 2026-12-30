//! The figures of a 3D scene: what each did at each tick, and its body on this screen.
//!
//! A [`Figure`](crate::Figure) is world state, and its body belongs to the screen that draws it. At
//! each commit `TestGame::sample_figures` notes where every figure went and what is under it. At
//! each picture the host walks each body through the ticks up to the picture's own, so a body
//! depends on the ticks and not on how many pictures were drawn, and poses it between the last
//! two. A body that goes undrawn for more ticks than the host keeps, 16, starts again where it is.
//! The rows of the picture and a test's readings then share that one pose.
//!
//! The host is code that a game without figures does not carry: the generated asset catalog names
//! [`host::LINK`] when it has a model with gaits, and everything else goes through the `Host` trait.
use std::collections::BTreeSet;

use super::assets::Assets;
mod driver;
mod models;
use crate::{
    ClothLook, Entity, Error, FigureLook, Model,
    definition::{clip::Name, model::Solid},
};
use models::Models;

mod acting;
pub(super) mod cloths;
mod falling;
mod hands;
pub(super) mod host;
#[cfg(feature = "dev")]
mod lately;
mod stage;
mod tread;

/// A figure can use its viewer's poses and published positions. It cannot
/// select another viewer, replace an endpoint or operate the display.
pub(crate) struct FigureFrame<'a> {
    standing: crate::frame::standing::Standing<'a>,
    figures: &'a mut Figures,
    looks: &'a mut crate::frame::look::Looks,
    diagnostics: &'a mut Vec<String>,
    view: Option<crate::frame::camera3d::View>,
}

/// The figures of one screen.
#[derive(Default)]
pub(crate) struct Figures {
    host: Option<Box<dyn host::Host>>,
    make: Option<host::Make>,
    models: Models,
    /// The publication last noted, including corrections at the same tick.
    sampled: Option<thrum_core::sim::PublicationStamp>,
    /// The models already said to have no gaits.
    told: BTreeSet<u128>,
}

impl Figures {
    pub(crate) fn frame<'a>(
        &'a mut self,
        standing: crate::frame::standing::Standing<'a>,
        looks: &'a mut crate::frame::look::Looks,
        diagnostics: &'a mut Vec<String>,
        view: Option<crate::frame::camera3d::View>,
    ) -> FigureFrame<'a> {
        FigureFrame {
            standing,
            figures: self,
            looks,
            diagnostics,
            view,
        }
    }

    fn ensure_host(&mut self) {
        if self.host.is_none() {
            self.host = self.make.map(|make| (make.0)());
        }
    }

    /// Take the models of a game's catalog.
    pub(super) fn know(
        &mut self,
        assets: &Assets,
        host: Option<host::Make>,
        tailor: Option<cloths::Make>,
    ) {
        self.make = host;
        self.models = Models::new(assets, tailor);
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

impl Figures {
    pub(crate) fn has_no_host(&self) -> bool {
        self.host.is_none()
    }
    #[cfg(any(feature = "dev", debug_assertions))]
    pub(super) fn copy_bodies(&self) -> Bodies {
        Bodies(self.host.as_ref().map(|host| host.copy()))
    }
    #[cfg(any(feature = "dev", debug_assertions))]
    pub(super) fn take_bodies(&mut self, bodies: &Bodies) {
        self.host = bodies.0.as_ref().map(|host| host.copy());
    }
    pub(super) fn cloth(&mut self, entity: Entity, part: crate::ClothPart) -> Option<ClothLook> {
        self.host.as_mut()?.cloth(entity, part)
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
