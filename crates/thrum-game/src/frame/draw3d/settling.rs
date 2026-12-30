//! One frame's settled places, time limits and notices for independent 3D drawings.
#[cfg(not(thrum_flat))]
use super::roof;
use crate::{
    Seconds, Spot3d,
    frame::{
        camera3d::View,
        events::EventRing,
        particle::EffectSpec,
        sight::{Shapes, Sight},
        spot::{Spot, Spotted},
        standing::Showing,
    },
};
use std::{collections::BTreeMap, panic::Location};
/// The line of a frame function that asked for something.
pub(super) type Caller = &'static Location<'static>;

/// How long a drawn thing shows, on the screen's clock. One with no time shows in one picture.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Lasting {
    pub(super) time: Option<f64>,
    pub(super) since: Option<f64>,
}

pub(super) fn length(time: Seconds) -> f64 {
    f64::from(time.num().float().max(0.0))
}

impl Lasting {
    /// Whether it still shows. It does in the first picture, however short it lasts.
    pub(super) fn shows(&mut self, now: f64) -> bool {
        let Some(since) = self.since else {
            self.since = Some(now);
            return true;
        };
        self.time.is_some_and(|time| now < since + time)
    }

    pub(super) fn age(&self, now: f64) -> f64 {
        self.since.map_or(0.0, |since| now - since)
    }
}

/// What a picture settles its drawings with, once its view and poses are final.
pub(crate) struct Settling<'a> {
    pub(crate) now: f64,
    pub(crate) dt: f32,
    pub(crate) eye: [f32; 3],
    pub(crate) showing: Showing<'a>,
    pub(crate) events: Option<&'a EventRing>,
    pub(crate) most_particles: usize,
    pub(crate) amount: f32,
    pub(crate) effects: &'a BTreeMap<u128, EffectSpec>,
    /// What the picture shows, for a host that draws no more than that.
    pub(crate) sight: Option<Sight>,
    /// How tall the sprites are, for a host that has read their sheets.
    pub(crate) shapes: &'a Shapes,
    #[cfg(not(thrum_flat))]
    pub(crate) level: crate::Level3d<'a>,
    /// What hides the sky, for a host that lights what it draws.
    #[cfg(not(thrum_flat))]
    pub(crate) roofs: Option<roof::Roofs<'a>>,
}

impl Settling<'_> {
    pub(super) fn place(&self, spot: Spot3d) -> Option<Spotted> {
        let place = self.showing.spot(spot, self.events)?;
        place
            .at
            .iter()
            .all(|part| part.is_finite())
            .then_some(place)
    }

    pub(crate) fn sight(view: View, extent: [f32; 2]) -> Sight {
        Sight::new(view, extent)
    }
}

pub(super) fn finite(place: [f32; 3]) -> [f32; 3] {
    place.map(|part| if part.is_finite() { part } else { 0.0 })
}

#[derive(Default)]
pub(super) struct Notices {
    lost: Vec<Caller>,
    pub(super) messages: Vec<String>,
}

impl Notices {
    /// A spot that this picture has no place for draws nothing.
    pub(super) fn lost(&mut self, what: &str, spot: Spot3d, caller: Caller) {
        if self.lost.contains(&caller) {
            return;
        }
        self.lost.push(caller);
        let why = match spot.0 {
            Spot::At(_) => "whose place is no number",
            Spot::On(..) => {
                "on an entity that never had a Transform3d, or that went more than a second ago"
            }
        };
        self.messages.push(format!(
            "Draw3d::{what} at {}:{}: the spot is one {why}, so nothing is drawn. Take it from an entity of this picture or from an event that was just sent.",
            caller.file(),
            caller.line()
        ));
    }
}
