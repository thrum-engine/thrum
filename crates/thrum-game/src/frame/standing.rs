//! Where an entity stands: its own transform composed through what it is attached to, in 2D and 3D.
//!
//! Everything a screen draws, lights, plays, follows or reports at an entity asks [`Standing`], so
//! a thing attached to another goes where that one goes in all of them. [`Standing::ends`] gives
//! the world's two places, one through this tick's tree and one through the last tick's.
//! [`Showing`] is one picture between them, with what this screen alone does: it predicts the
//! player's character and lays on what frame functions dressed.
//!
//! A parent is worked out before its children and once in each asking, so a long chain costs what
//! its links do. An entity in a world where nothing is attached is read and nothing more.
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
};

use thrum_core::{
    Handle,
    profile::StateEncode as _,
    sim::{PublicationIndex, PublicationPage, PublishedColumn, WorldRead},
};

use crate::{
    Component, Entity, Pose2d, Pose3d, Rot3, Shape2d, Sprite, Transform2d, Transform3d,
    data::Stored,
    definition::column::component,
    entity::family::{Climb, Tree},
    rule::access::Bindings,
    runtime::{EnvironmentState, PauseState, TransformHierarchy},
    transform::Transform,
    vec3,
};

use super::{dressing::Dressings, held::Shrink};

/// Only the state that can change the pose of a placed entity on this screen.
/// It stays borrowed for the full placement walk, including parents.
#[derive(Default)]
pub(crate) struct Poses {
    pub(crate) dressing: Dressings,
    /// What frame functions change about 3D models in the current picture.
    pub(crate) models: super::model::ModelDressings,
    /// How much further round its own up axis this screen shows each figure than the rules have
    /// it, in radians, while its body follows a sharp turn.
    pub(crate) turning: HashMap<Entity, f32>,
    /// Where the figures of the last picture had their hands and heads, in the space of the entity
    /// whose body it is, by the entity that has the [`Socket`](crate::Socket).
    pub(crate) sockets: HashMap<Entity, Carried>,
    /// How far from where the world has it a thing is drawn that a hand has just taken or let go
    /// of, along the world's axes.
    pub(crate) eased: HashMap<Entity, Carried>,
}

/// Which of the world's values a place is worked out from.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    /// A published page, which holds the tick before as well.
    Page(&'a PublicationIndex),
    /// The committed world, with nothing before it. It can be ahead of the last page, and it has
    /// the components no picture asked a page for.
    Committed(&'a Bindings, WorldRead<'a>, u64),
}

/// Where an entity is in the world, and where a picture draws it from on its way there.
#[derive(Clone, Copy)]
pub(crate) struct Ends<T> {
    pub(crate) now: T,
    /// Its place one tick ago, through what it was attached to then. One that is new or jumped
    /// comes from where it would have stood on what it is attached to.
    pub(crate) from: T,
    /// It goes round on something that turned or grew in the tick, so its way is no straight line.
    pub(crate) swings: bool,
}

/// One entity's place in a picture.
#[derive(Clone, Copy)]
pub(crate) struct Stood<T: Placed> {
    pub(crate) pose: T::Pose,
    /// The scale on each of its own axes, which a frame function can make differ.
    pub(crate) scale: T::Axes,
    /// A frame function hid it, or something it is attached to.
    pub(crate) hidden: bool,
    /// The player holds it, or what it is attached to, in front of the eye. This is the vertical
    /// field of view in degrees that it shows through.
    pub(crate) held: Option<f32>,
}

/// A place and a turn that a screen works out for itself, beside the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Carried {
    pub(crate) at: glam::Vec3,
    pub(crate) turn: glam::Quat,
}

/// What one picture has of an entity.
#[derive(Clone, Copy)]
struct Pictured<T: Placed> {
    /// Before anything a frame function did to the entity itself, which is how it is drawn and not
    /// where it is.
    place: Stood<T>,
    shown: Stood<T>,
    /// What is attached to it is somewhere else than between the world's two places.
    carries: bool,
}

/// The place an entity comes from in a tick.
enum Origin<T> {
    /// This place on the parent it has.
    OnParent(T),
    /// This place in the world, on or off what it was attached to then.
    Elsewhere(T),
}

/// Endpoint transforms stay fixed across all readings of one published
/// pair. A live read and each dressed picture still get fresh answers.
#[derive(Default)]
pub(crate) struct Kept {
    endpoint: u64,
    final_picture: Option<(u32, u64)>,
    asked: Cell<u64>,
    two: Answers<Transform2d>,
    three: Answers<Transform3d>,
}

pub(crate) struct Answers<T: Placed> {
    ends: RefCell<Asked<Ends<T>>>,
    last: RefCell<Asked<Option<T>>>,
    pictured: RefCell<Asked<Pictured<T>>>,
}

impl<T: Placed> Default for Answers<T> {
    fn default() -> Self {
        Self {
            ends: RefCell::default(),
            last: RefCell::default(),
            pictured: RefCell::default(),
        }
    }
}

struct Asked<R> {
    by: u64,
    climb: Climb<R>,
}

impl<R> Default for Asked<R> {
    fn default() -> Self {
        Self {
            by: 0,
            climb: Climb::default(),
        }
    }
}

impl<R> Asked<R> {
    /// The answers of this asking alone.
    fn by(&mut self, asking: u64) -> &mut Climb<R> {
        if self.by != asking {
            self.by = asking;
            self.climb.clear();
        }
        &mut self.climb
    }
}

impl Kept {
    pub(super) fn next_page(&mut self) {
        self.endpoint = self.ask();
        self.final_picture = None;
    }

    pub(super) fn seal_picture(&mut self, alpha: f32) {
        self.final_picture = Some((alpha.to_bits(), self.ask()));
    }

    fn ask(&self) -> u64 {
        self.asked.set(self.asked.get() + 1);
        self.asked.get()
    }
}

/// A transform a picture can place, with what this screen does to it.
pub(crate) trait Placed: Transform {
    type Pose: Copy;
    type Axes: Copy;

    fn answers(kept: &Kept) -> &Answers<Self>;
    fn selected(standing: Standing<'_>) -> Option<PublishedColumn<'_, Stored<Self>>>;
    /// The pose this screen predicts for an entity.
    #[cfg(feature = "multiplayer")]
    fn predicted(
        prediction: &crate::game::multiplayer::prediction::Presentation,
        entity: Entity,
    ) -> Option<Self::Pose>;
    /// Where the screen has an entity that was put right, for its place in the world.
    #[cfg(feature = "multiplayer")]
    fn eased(
        whole: &crate::game::multiplayer::prediction::whole::Whole,
        entity: Entity,
        pose: Self::Pose,
    ) -> Option<Self::Pose>;
    fn sample(at: Self, from: Self, alpha: f32) -> Self::Pose;
    /// What stands at `own` on a parent as it is shown, in the world.
    fn stand(parent: Option<&Stood<Self>>, own: Self::Pose) -> Stood<Self>;
    /// That place with what frame functions did to the entity laid on it, or `None` when they did
    /// nothing that moves, turns, scales or hides it.
    fn dress(
        showing: Showing<'_>,
        handle: Handle,
        entity: Entity,
        parent: Option<&Stood<Self>>,
        own: Self::Pose,
    ) -> Option<Stood<Self>>;
    /// Whether this screen eases the entity to what it is attached to now by itself.
    fn eases(_: Showing<'_>, _: Entity) -> bool {
        false
    }
}

/// Placement needs the two attachment trees and the pause boundary.
/// Committed tools can provide the same facts without a frame context.
#[derive(Clone, Copy)]
pub(crate) struct Placement<'a> {
    pub(crate) hierarchy: &'a TransformHierarchy,
    pub(crate) environment: &'a EnvironmentState,
    pub(crate) pause: Option<&'a PauseState>,
}

impl<'a> Placement<'a> {
    fn tree_before(self) -> &'a std::sync::Arc<Tree> {
        self.hierarchy
            .tree_before
            .as_ref()
            .unwrap_or(&self.hierarchy.tree)
    }
    fn way_through(self, alpha: f32) -> f32 {
        if self.pause.is_some_and(|p| p.stood) {
            1.0
        } else {
            alpha
        }
    }
    pub(crate) fn tick_number(self, tick: u64) -> u64 {
        self.pause.map_or(tick, |p| p.game_tick)
    }
}

/// The world a picture is drawn from, for asking where things in it stand.
#[derive(Clone, Copy)]
pub(crate) struct Standing<'a> {
    state: Placement<'a>,
    source: Source<'a>,
    planar: Option<PublishedColumn<'a, Stored<Transform2d>>>,
    spatial: Option<PublishedColumn<'a, Stored<Transform3d>>>,
    #[cfg(feature = "multiplayer")]
    prediction: &'a crate::game::multiplayer::prediction::Presentation,
    kept: &'a Kept,
    asking: u64,
    /// Something is or was attached to something else.
    families: bool,
}

impl<'a> Standing<'a> {
    pub(crate) fn new(
        state: Placement<'a>,
        source: Source<'a>,
        #[cfg(feature = "multiplayer")]
        prediction: &'a crate::game::multiplayer::prediction::Presentation,
        kept: &'a Kept,
    ) -> Self {
        let page = match source {
            Source::Page(index) => Some(index.page()),
            Source::Committed(_, _, _) => None,
        };
        Self {
            state,
            source,
            planar: page.map(PublicationPage::bind),
            spatial: page.map(PublicationPage::bind),
            #[cfg(feature = "multiplayer")]
            prediction,
            kept,
            asking: if page.is_some() {
                kept.endpoint
            } else {
                kept.ask()
            },
            families: state.hierarchy.tree.attached() || state.tree_before().attached(),
        }
    }

    /// One picture, `alpha` of the way to this tick, as frame functions have dressed it so far.
    pub(crate) fn showing(self, alpha: f32, poses: Option<&'a Poses>) -> Showing<'a> {
        Showing {
            asking: self.kept.ask(),
            standing: self,
            alpha: self.state.way_through(alpha),
            poses,
        }
    }

    /// After frame callbacks finish, lights, sound and sprites see the same
    /// pose on this screen. Reads during dressing still get their own answers.
    pub(crate) fn dressed(self, alpha: f32, poses: &'a Poses) -> Showing<'a> {
        let mut showing = self.showing(alpha, Some(poses));
        if let Some((at, key)) = self.kept.final_picture
            && at == alpha.to_bits()
        {
            showing.asking = key;
        }
        showing
    }

    pub(crate) fn animation_tick(self) -> u64 {
        self.state.tick_number(self.tick())
    }

    /// The runtime's tick these places are of.
    pub(crate) fn tick(self) -> u64 {
        match self.source {
            Source::Page(index) => index.page().id().tick,
            Source::Committed(_, _, tick) => tick,
        }
    }

    /// Whether any entity is attached to another at this tick or was at the last.
    pub(crate) const fn families(self) -> bool {
        self.families
    }

    /// What the entity is attached to at this tick.
    pub(crate) fn parent(self, entity: Entity) -> Option<Entity> {
        self.families
            .then(|| self.state.hierarchy.tree.parent(entity))
            .flatten()
    }

    /// The entity's place in the world's rows, or `None` once it is gone.
    pub(crate) fn handle(self, entity: Entity) -> Option<Handle> {
        match self.source {
            Source::Page(index) => index.handle(entity.stable()),
            Source::Committed(_, world, _) => world.handle(entity.stable()),
        }
    }

    fn transform<T: Placed>(self, handle: Handle) -> Option<T> {
        if let Some(column) = T::selected(self) {
            column.current(handle).map(|value| value.0)
        } else {
            self.read(handle)
        }
    }

    /// One component of an entity at this tick.
    pub(crate) fn read<C: Component>(self, handle: Handle) -> Option<C> {
        match self.source {
            Source::Page(index) => index
                .page()
                .component::<Stored<C>>(handle)
                .map(|value| value.0.clone()),
            Source::Committed(bindings, world, _) => component(&world, bindings, handle),
        }
    }

    /// Where the world has the entity now and a picture draws it from. One with no transform is at
    /// its parent.
    pub(crate) fn ends<T: Placed>(self, handle: Handle, entity: Entity) -> Ends<T> {
        if self.alone(entity) {
            return self.hang(entity, Some(handle), None);
        }
        T::answers(self.kept)
            .ends
            .borrow_mut()
            .by(self.asking)
            .answer(&self.state.hierarchy.tree, entity, |entity, parent| {
                self.hang(entity, self.handle(entity), parent)
            })
    }

    /// Where the world has the entity, or `None` when it is gone or has no such transform.
    pub(crate) fn stands<T: Placed>(self, entity: Entity) -> Option<T> {
        let handle = self.handle(entity)?;
        self.transform::<T>(handle)?;
        Some(self.ends(handle, entity).now)
    }

    fn ends_of<T: Placed>(self, entity: Entity) -> Ends<T> {
        match self.handle(entity) {
            Some(handle) => self.ends(handle, entity),
            None => self.hang(entity, None, None),
        }
    }

    /// Nothing carries the entity in this tick or did in the last.
    fn alone(self, entity: Entity) -> bool {
        !self.families
            || self.state.hierarchy.tree.parent(entity).is_none()
                && self.state.tree_before().parent(entity).is_none()
    }

    /// The ends of an entity on a parent with these.
    fn hang<T: Placed>(
        self,
        entity: Entity,
        handle: Option<Handle>,
        parent: Option<Ends<T>>,
    ) -> Ends<T> {
        let (own, origin) = self.origin(entity, handle);
        let now = parent.map_or(own, |parent| parent.now.compose(own));
        match (origin, parent) {
            (Origin::OnParent(from), Some(parent)) => Ends {
                now,
                from: parent.from.compose(from),
                swings: parent.swings || !parent.now.keeps_frame(parent.from),
            },
            (Origin::OnParent(from) | Origin::Elsewhere(from), _) => Ends {
                now,
                from,
                swings: false,
            },
        }
    }

    /// An entity's own transform now, and where it comes from.
    fn origin<T: Placed>(self, entity: Entity, handle: Option<Handle>) -> (T, Origin<T>) {
        let read = handle.and_then(|handle| self.transform::<T>(handle));
        let own = read.unwrap_or(T::ORIGIN);
        let (Source::Page(page), Some(handle)) = (self.source, handle) else {
            return (own, Origin::OnParent(own));
        };
        if !page.page().pair_valid(handle.slot) || self.state.hierarchy.cuts.contains(entity) {
            return (own, Origin::OnParent(own));
        }
        let previous = T::selected(self)
            .and_then(|column| column.previous(handle))
            .map(|previous| previous.0);
        if !self.families
            || self.state.tree_before().parent(entity) == self.state.hierarchy.tree.parent(entity)
        {
            return (own, Origin::OnParent(previous.unwrap_or(own)));
        }
        // Just attached or let go: it comes from where it stood on what held it then. One given its
        // transform in the same tick stood nowhere, and what held it can be gone or have jumped.
        // Neither can say where it was, so it is where it is.
        let given = read.is_some() && previous.is_none();
        let last = (!given).then(|| self.last(entity)).flatten();
        (own, last.map_or(Origin::OnParent(own), Origin::Elsewhere))
    }

    /// Where the world had the entity one tick ago, through the last tick's tree alone. Two
    /// entities can change places in one tick, so a walk up both trees would go round for ever.
    pub(crate) fn last<T: Placed>(self, entity: Entity) -> Option<T> {
        let Source::Page(page) = self.source else {
            return None;
        };
        let work = |entity: Entity, parent: Option<Option<T>>| {
            let handle = self
                .handle(entity)
                .filter(|handle| page.page().pair_valid(handle.slot))?;
            if self.state.hierarchy.cuts.contains(entity) {
                return None;
            }
            let own = T::selected(self)
                .and_then(|column| column.previous(handle))
                .map_or(T::ORIGIN, |own| own.0);
            match parent {
                None => Some(own),
                Some(parent) => Some(parent?.compose(own)),
            }
        };
        T::answers(self.kept)
            .last
            .borrow_mut()
            .by(self.asking)
            .answer(self.state.tree_before(), entity, work)
    }

    /// What is attached to what at this tick, and one tick ago.
    pub(crate) fn trees(self) -> [&'a Tree; 2] {
        [self.state.hierarchy.tree.as_ref(), self.state.tree_before()]
    }

    /// An entity's own transform one tick ago, on what it was attached to then.
    pub(crate) fn own_before<T: Placed>(self, entity: Entity) -> T {
        let Source::Page(_) = self.source else {
            return T::ORIGIN;
        };
        let handle = self.handle(entity);
        let own =
            handle.and_then(|handle| T::selected(self).and_then(|column| column.previous(handle)));
        own.map_or(T::ORIGIN, |own| own.0)
    }

    /// Whether the entity, or anything it is or was attached to, jumped at this tick.
    pub(crate) fn cut(self, entity: Entity) -> bool {
        self.state.hierarchy.cuts.contains(entity)
    }

    /// Everything attached to these entities and to that, each once and in order. An entity of
    /// theirs is in it only when it is attached to another.
    pub(crate) fn carried_by(self, entities: impl IntoIterator<Item = Entity>) -> Vec<Entity> {
        if self.families {
            hanging(&[self.state.hierarchy.tree.as_ref()], entities)
        } else {
            Vec::new()
        }
    }

    /// What this screen shows elsewhere than between the world's two ticks: in a match, the player's own
    /// character when it alone is played ahead, or what was put right in a world that all is.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(clippy::unused_self, reason = "only a match predicts")
    )]
    pub(crate) fn predicted(self) -> impl Iterator<Item = Entity> + use<'a> {
        #[cfg(feature = "multiplayer")]
        return self.prediction.places();
        #[cfg(not(feature = "multiplayer"))]
        std::iter::empty()
    }

    /// What this screen calls the entity, for keeping something of it from picture to picture: its number, or a name
    /// that stays when the number of a thing that a guess made does not.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(clippy::unused_self, reason = "only a match guesses")
    )]
    pub(crate) fn called(self, entity: Entity) -> u128 {
        #[cfg(feature = "multiplayer")]
        return self.prediction.whole.births.names.of(entity);
        #[cfg(not(feature = "multiplayer"))]
        entity.0
    }

    /// Whether this screen, and not the match, says when the entity moves.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            unused_variables,
            clippy::unused_self,
            reason = "only a match predicts"
        )
    )]
    pub(crate) fn leads(self, entity: Entity) -> bool {
        #[cfg(feature = "multiplayer")]
        return self.prediction.whole.on() || self.prediction.entity() == Some(entity);
        #[cfg(not(feature = "multiplayer"))]
        false
    }

    /// How this screen runs a character ahead of its match.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn runs(
        self,
        handle: Handle,
        entity: Entity,
        alpha: f32,
    ) -> Option<crate::game::multiplayer::prediction::presentation::Run> {
        let whole = &self.prediction.whole;
        if whole.on() {
            // It is walked as the screen has it, and what was put right is a longer or a shorter way to go.
            let ends = self.ends::<Transform3d>(handle, entity);
            let [from, to] = whole.ends(entity, [ends.from, ends.now]);
            return Some(crate::game::multiplayer::prediction::presentation::Run {
                tick: self.tick(),
                from,
                to,
                alpha,
                cut: self.cut(entity),
                corrections: 0,
            });
        }
        let (own, run) = self.prediction.run()?;
        (own == entity).then_some(run)
    }

    pub(crate) const fn state(self) -> Placement<'a> {
        self.state
    }

    /// Where this screen has an entity that a world played ahead was put right about, for its place in the world.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            unused_variables,
            clippy::unused_self,
            reason = "only a match predicts"
        )
    )]
    fn eases<T: Placed>(self, entity: Entity, pose: T::Pose) -> Option<T::Pose> {
        #[cfg(feature = "multiplayer")]
        return T::eased(&self.prediction.whole, entity, pose);
        #[cfg(not(feature = "multiplayer"))]
        None
    }

    /// The pose this screen runs the entity to, ahead of the world.
    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            unused_variables,
            clippy::unused_self,
            reason = "only a match predicts"
        )
    )]
    fn predicts<T: Placed>(self, entity: Entity) -> Option<T::Pose> {
        #[cfg(feature = "multiplayer")]
        return T::predicted(self.prediction, entity);
        #[cfg(not(feature = "multiplayer"))]
        None
    }
}

/// Everything attached to these entities in any of the trees, each once and in order.
fn hanging(trees: &[&Tree], entities: impl IntoIterator<Item = Entity>) -> Vec<Entity> {
    let children = |entity: Entity| {
        let trees = trees.iter();
        trees.flat_map(move |tree| tree.children(entity).iter().copied())
    };
    let mut found: Vec<Entity> = entities.into_iter().flat_map(children).collect();
    found.sort_unstable();
    found.dedup();
    let mut seen: BTreeSet<Entity> = found.iter().copied().collect();
    let mut next = 0;
    while let Some(&entity) = found.get(next) {
        next += 1;
        found.extend(children(entity).filter(|child| seen.insert(*child)));
    }
    found.sort_unstable();
    found
}

/// One picture of the world, for asking where it shows things.
#[derive(Clone, Copy)]
pub(crate) struct Showing<'a> {
    pub(crate) standing: Standing<'a>,
    pub(crate) alpha: f32,
    pub(crate) poses: Option<&'a Poses>,
    asking: u64,
}

impl Showing<'_> {
    /// Where the entity is, on what it is attached to as this screen shows that, or `None` when it
    /// has no such transform. What frame functions did to the entity itself is not in it.
    pub(crate) fn place<T: Placed>(self, handle: Handle, entity: Entity) -> Option<Stood<T>> {
        Some(self.pictured(handle, entity)?.place)
    }

    /// The entity's place with what frame functions did to it.
    pub(crate) fn shown<T: Placed>(self, handle: Handle, entity: Entity) -> Option<Stood<T>> {
        Some(self.pictured(handle, entity)?.shown)
    }

    /// How a thing held through a field of view of its own is drawn.
    pub(crate) fn shrink(self, held: Option<f32>) -> Option<Shrink> {
        Some(self.poses?.models.hand()?.shrink(held?))
    }

    /// Whether this screen, ahead of the world, runs the entity itself.
    pub(crate) fn predicts<T: Placed>(self, entity: Entity) -> bool {
        self.standing.predicts::<T>(entity).is_some()
    }

    fn pictured<T: Placed>(self, handle: Handle, entity: Entity) -> Option<Pictured<T>> {
        let standing = self.standing;
        standing.transform::<T>(handle)?;
        if standing.alone(entity) {
            return Some(self.picture(entity, Some(handle), None));
        }
        let mut answers = T::answers(standing.kept).pictured.borrow_mut();
        let climb = answers.by(self.asking);
        Some(
            climb.answer(&standing.state.hierarchy.tree, entity, |entity, parent| {
                let handle = standing.handle(entity);
                self.picture(entity, handle, parent)
            }),
        )
    }

    /// An entity in this picture, on a parent as the picture has that.
    fn picture<T: Placed>(
        self,
        entity: Entity,
        handle: Option<Handle>,
        parent: Option<Pictured<T>>,
    ) -> Pictured<T> {
        let standing = self.standing;
        let mut on = parent.as_ref().map(|parent| &parent.shown);
        let mut carries = parent.as_ref().is_some_and(|parent| parent.carries);
        let own = if let Some(pose) = standing.predicts::<T>(entity) {
            carries = true;
            pose
        } else {
            let (own, origin) = standing.origin::<T>(entity, handle);
            let own = match origin {
                Origin::OnParent(from) => T::sample(own, from, self.alpha),
                Origin::Elsewhere(_) if on.is_some() && T::eases(self, entity) => {
                    T::sample(own, own, self.alpha)
                }
                Origin::Elsewhere(from) if carries => {
                    // It comes on to its parent as the screen shows that, from the same place there.
                    let from = standing
                        .parent(entity)
                        .map_or(T::ORIGIN, |parent| standing.ends_of(parent).from)
                        .local(from);
                    let known = Stored(from).is_finite();
                    T::sample(own, if known { from } else { own }, self.alpha)
                }
                Origin::Elsewhere(from) => {
                    // Its two places are on different things, and it goes straight between them.
                    let now = on.map_or(own, |_| standing.ends_of(entity).now);
                    on = None;
                    T::sample(now, from, self.alpha)
                }
            };
            match standing.eases::<T>(entity, own) {
                Some(eased) => {
                    carries = true;
                    eased
                }
                None => own,
            }
        };
        let place = T::stand(on, own);
        let dressed = handle.and_then(|handle| T::dress(self, handle, entity, on, own));
        Pictured {
            // A thing in the hand is there and not where the world has it.
            place: dressed
                .filter(|stood| stood.held.is_some())
                .unwrap_or(place),
            shown: dressed.unwrap_or(place),
            carries: carries || dressed.is_some(),
        }
    }
}

/// A turn in radians, between minus and plus half a circle.
fn wrapped(turn: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (turn + PI).rem_euclid(TAU) - PI
}

impl Placed for Transform2d {
    type Pose = Pose2d;
    type Axes = [f32; 2];

    fn selected(standing: Standing<'_>) -> Option<PublishedColumn<'_, Stored<Self>>> {
        standing.planar
    }
    fn answers(kept: &Kept) -> &Answers<Self> {
        &kept.two
    }

    #[cfg(feature = "multiplayer")]
    fn predicted(
        prediction: &crate::game::multiplayer::prediction::Presentation,
        entity: Entity,
    ) -> Option<Pose2d> {
        prediction.pose2d(entity)
    }

    #[cfg(feature = "multiplayer")]
    fn eased(
        whole: &crate::game::multiplayer::prediction::whole::Whole,
        entity: Entity,
        pose: Pose2d,
    ) -> Option<Pose2d> {
        whole.pose2d(entity, pose)
    }

    fn sample(at: Self, from: Self, alpha: f32) -> Pose2d {
        Pose2d::sample(at, Some(from), alpha, false, false)
    }

    fn stand(parent: Option<&Stood<Self>>, own: Pose2d) -> Stood<Self> {
        let Some(parent) = parent else {
            return Stood {
                pose: own,
                scale: [own.scale; 2],
                hidden: false,
                held: None,
            };
        };
        let [across, up] = parent.scale;
        let (sin, cos) = parent.pose.turn.sin_cos();
        let [x, y] = [own.position[0] * across, own.position[1] * up];
        // A parent squashed on one axis would shear a part that is turned on it. The part keeps
        // each of its axes' length and its own right angle.
        let (part_sin, part_cos) = own.turn.sin_cos();
        let along = [part_cos * across, part_sin * up];
        let mut scale = [
            own.scale * along[0].hypot(along[1]),
            own.scale * (part_sin * across).hypot(part_cos * up),
        ];
        let mut turn = own.turn;
        if (across - up).abs() > 0.0 {
            turn = if across < 0.0 {
                scale[0] = -scale[0];
                (-along[1]).atan2(-along[0])
            } else {
                along[1].atan2(along[0])
            };
            if up < 0.0 {
                scale[1] = -scale[1];
            }
        } else {
            scale = [own.scale * across; 2];
        }
        Stood {
            pose: Pose2d {
                position: [
                    parent.pose.position[0] + x * cos - y * sin,
                    parent.pose.position[1] + x * sin + y * cos,
                ],
                turn: wrapped(parent.pose.turn + turn),
                scale: scale[0],
                cut: parent.pose.cut || own.cut,
            },
            scale,
            hidden: parent.hidden,
            held: parent.held,
        }
    }

    fn dress(
        showing: Showing<'_>,
        handle: Handle,
        entity: Entity,
        parent: Option<&Stood<Self>>,
        own: Pose2d,
    ) -> Option<Stood<Self>> {
        let dressing = showing.poses?.dressing.get(&entity)?;
        // A sprite is dressed. An entity that shows only a shape takes nothing from it.
        let standing = showing.standing;
        if !dressing.carries()
            || standing.read::<Shape2d>(handle).is_some()
                && standing.read::<Sprite>(handle).is_none()
        {
            return None;
        }
        let mut stood = Self::stand(parent, own);
        if let Some([x, y]) = dressing.offset {
            stood.pose.position[0] += x;
            stood.pose.position[1] += y;
        }
        stood.pose.turn += dressing.turn.unwrap_or(0.0);
        if let Some([x, y]) = dressing.scale {
            stood.scale[0] *= x;
            stood.scale[1] *= y;
        }
        stood.hidden |= dressing.hidden;
        Some(stood)
    }
}

impl Placed for Transform3d {
    type Pose = Pose3d;
    type Axes = [f32; 3];

    fn selected(standing: Standing<'_>) -> Option<PublishedColumn<'_, Stored<Self>>> {
        standing.spatial
    }
    fn answers(kept: &Kept) -> &Answers<Self> {
        &kept.three
    }

    #[cfg(feature = "multiplayer")]
    fn predicted(
        prediction: &crate::game::multiplayer::prediction::Presentation,
        entity: Entity,
    ) -> Option<Pose3d> {
        prediction.pose3d(entity)
    }

    #[cfg(feature = "multiplayer")]
    fn eased(
        whole: &crate::game::multiplayer::prediction::whole::Whole,
        entity: Entity,
        pose: Pose3d,
    ) -> Option<Pose3d> {
        whole.pose3d(entity, pose)
    }

    fn sample(at: Self, from: Self, alpha: f32) -> Pose3d {
        Pose3d::sample(at, Some(from), alpha, false, false)
    }

    fn stand(parent: Option<&Stood<Self>>, own: Pose3d) -> Stood<Self> {
        let Some(parent) = parent else {
            return Stood {
                pose: own,
                scale: [own.scale; 3],
                hidden: false,
                held: None,
            };
        };
        let scale = stretch(parent.scale, own.rotation).map(|axis| axis * own.scale);
        let [x, y, z] = std::array::from_fn(|axis| own.position[axis] * parent.scale[axis]);
        let away = parent.pose.rotation.rotate(vec3(x, y, z)).f32();
        Stood {
            pose: Pose3d {
                position: std::array::from_fn(|axis| parent.pose.position[axis] + away[axis]),
                rotation: parent.pose.rotation * own.rotation,
                scale: scale[0],
                cut: parent.pose.cut || own.cut,
            },
            scale,
            hidden: parent.hidden,
            held: parent.held,
        }
    }

    fn dress(
        showing: Showing<'_>,
        _: Handle,
        entity: Entity,
        parent: Option<&Stood<Self>>,
        own: Pose3d,
    ) -> Option<Stood<Self>> {
        let looks = showing.poses?;
        let turning = looks.turning.get(&entity).copied();
        let socket = looks.sockets.get(&entity).filter(|_| parent.is_some());
        let eased = looks.eased.get(&entity);
        let dressing = looks.models.get(entity);
        let dressing = dressing.filter(|dressing| dressing.moves() || dressing.hides());
        let mut own = turning.map_or(own, |turn| Pose3d {
            rotation: Rot3::turned([0.0, turn, 0.0]) * own.rotation,
            ..own
        });
        if let Some(socket) = socket {
            own.position = socket.at.to_array();
            own.rotation = turned(socket.turn);
        }
        let ease = |mut stood: Stood<Self>| {
            if let Some(eased) = eased {
                for (own, more) in stood.pose.position.iter_mut().zip(eased.at.to_array()) {
                    *own += more;
                }
                stood.pose.rotation = turned(eased.turn) * stood.pose.rotation;
            }
            stood
        };
        let Some(dressing) = dressing else {
            let moved = turning.is_some() || socket.is_some() || eased.is_some();
            return moved.then(|| ease(Self::stand(parent, own)));
        };
        let hand = looks.models.hand();
        let held = hand.and_then(|hand| dressing.held(hand, own.scale));
        let mut stood = if let Some((pose, fov)) = held {
            Stood {
                held: Some(fov),
                ..Self::stand(None, pose)
            }
        } else {
            ease(Self::stand(parent, dressing.posed(own)))
        };
        dressing.lay_on(&mut stood.pose.position, &mut stood.scale);
        stood.hidden |= dressing.hides();
        Some(stood)
    }

    fn eases(showing: Showing<'_>, entity: Entity) -> bool {
        showing
            .poses
            .is_some_and(|looks| looks.eased.contains_key(&entity))
    }
}

fn turned(turn: glam::Quat) -> Rot3 {
    let [x, y, z, real] = turn.to_array();
    Rot3::from_quaternion(vec3(x, y, z), crate::num(real))
}

/// How much larger a part that is turned so within its parent is on each of its own axes. A part
/// under an uneven scale grows as far as its parent does that way, and is never skewed.
fn stretch(parent: [f32; 3], turn: Rot3) -> [f32; 3] {
    let [x, y, z] = parent;
    if (x, x) == (y, z) {
        return parent;
    }
    [vec3(1, 0, 0), vec3(0, 1, 0), vec3(0, 0, 1)].map(|axis| {
        let along = turn.rotate(axis).f32();
        let scaled = std::array::from_fn(|axis| along[axis] * parent[axis]);
        glam::Vec3::from_array(scaled).length()
    })
}
