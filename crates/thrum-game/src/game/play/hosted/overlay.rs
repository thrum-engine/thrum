//! What the tools draw over a game: what is solid, and over a 3D one what its characters have in mind and
//! what holds and carries its bodies. In mind they have the ground they know, their ways, what each one
//! sees of the scene and the places he remembers.
//!
//! What they have in mind stands still between ticks, so it is worked out as a frame begins. What
//! holds a body moves with it, and so does its collider, so those are worked out for each picture,
//! where the picture shows the body.
mod physics;
pub(super) mod solid;

use std::sync::{Arc, Mutex, PoisonError};

use thrum_core::profile::Number;
use thrum_nav::OverlayPolygon;
use thrum_nav_overlay::{NavOverlay, OverlayFeed, OverlayLayers, OverlaySolid, OverlayStyle};
use thrum_render::{contribution::SceneContribution, extract::SourceTick};

use super::{DevFrames, Source, World};
use crate::{
    TestGame,
    dev::{Connection, Layers},
    walkers3d::{WalkersGround3d, words::Around},
};

/// The colours of the minds: a cone is yellow, and red while he sees somebody.
const CONE: u8 = 4;
const LOST: [f32; 4] = [0.95, 0.3, 0.05, 1.0];
const HEARD: [f32; 4] = [0.1, 0.6, 0.95, 1.0];

#[derive(Clone)]
pub(super) struct Overlay {
    /// What draws in the scene of a 3D game, and is hidden by what stands in front of it.
    feed: Option<OverlayFeed>,
    frames: Arc<DevFrames>,
    /// What the interface paints over this picture of what is solid.
    solid: Arc<Mutex<solid::Shown>>,
}

/// What the tools can ask to see, to be drawn over the scene, when there are tools to ask.
pub(super) fn over(game: &TestGame, world: &mut World) -> Option<Box<dyn SceneContribution>> {
    world.overlay = None;
    let frames = world.dev_frames.as_ref()?;
    let mut made = Overlay {
        feed: None,
        frames: Arc::clone(frames),
        solid: Arc::default(),
    };
    if !game.is_3d() {
        world.overlay = Some(made);
        return None;
    }
    let overlay = NavOverlay::new(OverlayStyle {
        // As wide as a hand, so that the ways of many can be told apart.
        path_half_m: 0.05,
        path_half_px: 1.5,
        corner_m: 0.1,
        corner_px: 3.0,
        ..OverlayStyle::default()
    });
    let feed = overlay.feed();
    feed.set_visible(false);
    made.feed = Some(feed);
    world.overlay = Some(made);
    Some(Box::new(overlay))
}

impl Overlay {
    /// Begin a frame with what the tools want to see now. Returns whether the picture that they
    /// asked for can be taken of it, or has to wait for the ground to be on its way.
    pub(super) fn begin(&self, game: &mut TestGame) -> crate::Result<bool> {
        let link = game.session.dev_link.as_deref();
        let wanted = link.map_or_default(Connection::shows);
        let Some(feed) = &self.feed else {
            return Ok(true);
        };
        feed.set_visible(wanted != Layers::default());
        feed.set_layers(OverlayLayers {
            mesh: wanted.minds,
            portals: wanted.minds,
            path: wanted.minds,
            solids: wanted.minds,
            marks: wanted.physics || wanted.solid,
            ..OverlayLayers::default()
        });
        if !wanted.minds {
            return Ok(true);
        }
        #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
        game.step_for_minds()?;
        Ok(Self::show_minds(feed, game))
    }

    /// Show what everybody has in mind as the world stands. Returns whether the next frame draws it so.
    fn show_minds(feed: &OverlayFeed, game: &TestGame) -> bool {
        let ground = game
            .session
            .world
            .authority
            .state
            .resource::<WalkersGround3d>();
        let (mut mesh, mut ways) = (thrum_nav::OverlayGeometry::default(), Vec::new());
        let around = Around::new(
            game.dev_things(false),
            &game.session.world.authority.state.tree,
        );
        if let Some(ground) = ground {
            mesh = ground.shown();
            ways.extend(around.things.iter().filter_map(|thing| {
                let walker = thing.walker.as_ref()?;
                walker.way(ground, thing.collider.as_ref()?, &thing.at)
            }));
        }
        let stage = game.dev_stage(&around);
        let mut places = Vec::new();
        for thing in &around.things {
            let Some(looks) = stage.looks_at(thing) else {
                continue;
            };
            mesh.polygons.push(OverlayPolygon {
                poly: thrum_nav::PolyRef {
                    tile: [0; 2],
                    poly: 0,
                },
                corners: looks.cone,
                area: CONE,
                gate: looks.sees.then_some(0),
            });
            places.extend(looks.remembers.into_iter().map(|(base, somebody)| {
                let (height, radius, colour) = if somebody {
                    (1.8, 0.12, LOST)
                } else {
                    (0.6, 0.12, HEARD)
                };
                OverlaySolid::Capsule {
                    base,
                    height: Number::literal(height),
                    radius: Number::literal(radius),
                    colour,
                }
            }));
        }
        feed.set_mesh(&mesh.polygons, &mesh.portals);
        feed.set_paths(&ways);
        feed.set_solids(&places);
        // The marks of the bodies are not known until the picture is.
        let (drawn, asked) = (feed.stats().drawn, feed.revisions());
        drawn[..4] == asked[..4]
    }

    /// Show what is solid, and what holds and carries the bodies, each where this picture has it.
    fn show_bodies(&self, game: &TestGame, source: SourceTick, alpha: f32, extent: [u32; 2]) {
        let wanted = game
            .session
            .dev_link
            .as_deref()
            .map_or_default(Connection::shows);
        let mut painted = self.solid.lock().unwrap_or_else(PoisonError::into_inner);
        if !(wanted.physics || wanted.solid) {
            painted.clear();
            return;
        }
        let Some(page) = game.session.world.runtime.latest() else {
            return;
        };
        if page.id().tick != source.tick || page.timeline() != source.timeline {
            return;
        }
        let looks = game.presentation.screen.looks.borrow();
        let showing = game.standing(&page).showing(alpha, Some(&looks));
        let mut marks = Vec::new();
        let mut told = Vec::new();
        let asked = self.frames.pictures.lock().expect("dev pictures").asked();
        if wanted.physics && self.feed.is_some() {
            let seen = physics::Seen::of(game, &page, showing);
            if let Some(view) = game.presentation.screen.view3d.filter(|_| asked) {
                told.push(("physics", seen.named(view, extent)));
            }
            marks = seen.marks;
        }
        if wanted.solid {
            let solid = game.dev_solid(&page, showing);
            let through = solid::Through::of(game, extent);
            painted.show(
                game,
                &solid,
                through,
                self.feed.is_some().then_some(&mut marks),
            );
            if asked {
                let pixel = |at, height| through.pixel_in_sight(at, height);
                let mut words = game.dev_solid_told(&solid, through.middle(), pixel);
                painted.tell_left_out(&mut words);
                told.push(("solid", words));
            }
        } else {
            painted.clear();
        }
        if let Some(feed) = &self.feed {
            feed.set_marks(&marks);
        }
        let mut pictures = self.frames.pictures.lock().expect("dev pictures");
        for (name, told) in told {
            pictures.name(name, told);
        }
    }

    /// What the interface paints of it.
    #[cfg(thrum_ui)]
    pub(super) fn painted(&self) -> std::sync::MutexGuard<'_, solid::Shown> {
        self.solid.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Source {
    /// Show over this picture what the tools want to see of it.
    pub(super) fn show_overlay(&self, source: SourceTick, alpha: f32, extent: [u32; 2]) {
        if let Some(overlay) = &self.overlay {
            overlay.show_bodies(&self.game.borrow_mut(), source, alpha, extent);
        }
    }
}
