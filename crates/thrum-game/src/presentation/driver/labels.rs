//! Where the labels over things are in one picture. A frame function names the thing, and the camera
//! and every pose are final only when all of them have run.

#[cfg(not(thrum_flat))]
use crate::{Collider3d, Model, Transform3d, frame::shape::DEFAULT_VIEWPORT};
use glam::Vec3 as Point;

use crate::{
    Camera2d, Collider2d, Entity, Num, Shape2d, Transform2d,
    frame::{
        camera3d::{Room, View},
        shape::ShapeView,
        spot::{Spot, Spot3d},
        standing::Showing,
        ui::{Over, Seen, Thing, key_id, toward},
    },
};

/// The part of its distance over which a label fades away.
const FADES: f32 = 0.2;
/// How far past the edge of the picture, in shares of it, a label may still show a part of itself.
const ASIDE: f32 = 0.15;

/// What the camera of one picture sees.
enum Sight<'a> {
    Deep {
        view: View,
        extent: [f32; 2],
        room: Room<'a>,
    },
    Flat(ShapeView),
}

/// A place in the picture, and how far away it is.
struct Found {
    at: [f32; 2],
    depth: f32,
    /// Whether nothing solid is between.
    clear: bool,
}

impl super::FrameDriver<'_> {
    pub(super) fn settle_labels(&mut self, [alpha, dt]: [f32; 2], viewport: Option<[f32; 2]>) {
        let interface = self.presentation.viewers_mut()[self.viewer]
            .interface
            .get_mut();
        if !interface.draft.iter().any(|group| group.over.is_some()) {
            interface.sighted.clear();
            return;
        }
        let mut groups = std::mem::take(&mut interface.draft);
        let before = std::mem::take(&mut interface.sighted);
        let screen = &self.presentation.viewers()[self.viewer];
        let state = &self.presentation.published().current().context;
        #[cfg(not(thrum_flat))]
        let extent = viewport.unwrap_or(DEFAULT_VIEWPORT);
        #[cfg(not(thrum_flat))]
        let view = &self.definition.views()[state.stage.scene];
        let sight = match screen.view3d {
            #[cfg(not(thrum_flat))]
            Some(seen) if view.camera3d().is_some() => Sight::Deep {
                view: seen,
                extent,
                room: Room {
                    ground: view.floor(),
                    level: Some(state.environment.level3d.view(None, Num::ZERO)),
                },
            },
            _ => {
                let camera = screen.value::<Camera2d>().unwrap_or_default();
                Sight::Flat(ShapeView::from_camera(camera, viewport))
            }
        };
        let looks = screen.looks.borrow();
        let standing = screen.standing(state, self.presentation.published().slots());
        let showing = standing.showing(alpha, Some(&looks.poses));
        let mut sighted = std::collections::HashMap::new();
        // One thing may have several, and each fades by itself.
        let mut labels = std::collections::HashMap::<u128, u64>::new();
        groups.retain_mut(|group| {
            let Some(over) = &mut group.over else {
                return true;
            };
            let thing = match over.thing {
                Thing::Entity(entity) => entity.0,
                _ => 0,
            };
            let count = labels.entry(thing).or_default();
            *count += 1;
            let key = key_id((thing, *count));
            let place = self.place_of(showing, over);
            let found = place.and_then(|place| sight.find(place, over));
            // A place that is no number, or too far for one, is nowhere in the picture.
            let Some(found) = found.filter(|found| found.at.iter().all(|side| side.is_finite()))
            else {
                return false;
            };
            let to = if found.clear { found.near(over) } else { 0.0 };
            // One that goes behind a wall fades, and one that is new is as it is.
            let eased = before.get(&key).map_or(to, |at| toward(*at, to, dt));
            let alpha = if (eased - to).abs() < 0.02 || dt <= 0.0 {
                to
            } else {
                eased
            };
            sighted.insert(key, alpha);
            over.seen = Seen {
                at: found.at,
                depth: found.depth,
                alpha,
            };
            alpha > 0.0
        });
        drop(looks);
        let interface = self.presentation.viewers_mut()[self.viewer]
            .interface
            .get_mut();
        interface.draft = groups;
        interface.sighted = sighted;
    }

    /// The point of the world a label stands on. A thing that is gone, hidden or never stood has none.
    fn place_of(&self, showing: Showing<'_>, over: &Over) -> Option<[f32; 3]> {
        let raised = |[x, y, z]: [f32; 3]| [x, y + over.raised, z];
        let entity = match over.thing {
            Thing::Flat([x, y]) => return Some(raised([x, y, 0.0])),
            Thing::Spot(Spot3d(Spot::At(at))) => return Some(raised(at)),
            Thing::Spot(spot @ Spot3d(Spot::On(entity, _))) => {
                self.there(showing, entity)?;
                let events = self.presentation.events();
                return showing.spot(spot, events).map(|spot| raised(spot.at));
            }
            Thing::Entity(entity) => entity,
        };
        let handle = self.there(showing, entity)?;
        let standing = showing.standing;
        #[cfg(not(thrum_flat))]
        if let Some(stood) = showing.shown::<Transform3d>(handle, entity) {
            let [x, y, z] = stood.pose.position;
            let pose = standing.ends::<Transform3d>(handle, entity).now;
            let top = standing
                .read::<Collider3d>(handle)
                .map(|body| body.top(pose));
            let top = top.or_else(|| {
                let model = standing.read::<Model>(handle)?;
                Some((model.centre().y + model.size.y / 2) * pose.scale.abs())
            });
            let top = top.map_or(0.0, Num::float);
            return (!stood.hidden).then(|| raised([x, y + top, z]));
        }
        let stood = showing.shown::<Transform2d>(handle, entity)?;
        let [x, y] = stood.pose.position;
        let scale = standing.ends::<Transform2d>(handle, entity).now.scale.abs();
        let top = standing.read::<Collider2d>(handle).map(|body| {
            let up = body.geometry().reach_along(crate::vec2(0, 1));
            (body.offset_now().y + up) * scale
        });
        let top = top.or_else(|| {
            let shape = standing.read::<Shape2d>(handle)?;
            Some(shape.size.y / 2 * scale)
        });
        let top = top.map_or(0.0, Num::float);
        (!stood.hidden).then(|| raised([x, y + top, 0.0]))
    }

    fn there(&self, showing: Showing<'_>, entity: Entity) -> Option<thrum_core::Handle> {
        let state = &self.presentation.published().current().context;
        let handle = showing.standing.handle(entity)?;
        (!state.hierarchy.tree.is_disabled(entity)).then_some(handle)
    }
}

impl Sight<'_> {
    /// Where a point of the world is in the picture, or none where its label is not shown.
    fn find(&self, place: [f32; 3], over: &Over) -> Option<Found> {
        match self {
            Self::Deep { view, extent, room } => {
                let [from, to] = [view.eye, place].map(Point::from_array);
                let pixel = view.pixel(place, *extent);
                let share = pixel.map(|[x, y]| [x / extent[0], y / extent[1]]);
                let inside = share.is_some_and(inside);
                let at = match share {
                    Some(share) if inside || !over.kept => share,
                    _ if over.kept => view.way_off(place),
                    _ => return None,
                };
                if !inside && !over.kept {
                    return None;
                }
                // What it stands on is a little in front of the wall behind it.
                let clear = !over.walls || !inside || room.clear_way(from, to, 0.02) > 0.98;
                Some(Found {
                    at,
                    depth: from.distance(to),
                    clear,
                })
            }
            Self::Flat(view) => {
                let share = [0, 1].map(|axis| {
                    (place[axis] - view.min[axis]) / (view.max[axis] - view.min[axis]).max(1e-6)
                });
                let at = [share[0], 1.0 - share[1]];
                let inside = inside(at);
                let off =
                    [0, 1].map(|axis| place[axis] - f32::midpoint(view.min[axis], view.max[axis]));
                (inside || over.kept).then(|| Found {
                    at,
                    depth: off[0].hypot(off[1]),
                    clear: true,
                })
            }
        }
    }
}

fn inside(at: [f32; 2]) -> bool {
    at.iter().all(|side| (-ASIDE..=1.0 + ASIDE).contains(side))
}

impl Found {
    /// How clear it is for how far away it is.
    fn near(&self, over: &Over) -> f32 {
        over.within.map_or(1.0, |most| {
            let fades = (most * FADES).max(1e-4);
            ((most - self.depth) / fades).clamp(0.0, 1.0)
        })
    }
}
