pub(crate) mod edit;

#[cfg(not(thrum_flat))]
use crate::{Transform3d, Vec3};
use std::{
    any::Any,
    sync::{Arc, Mutex, MutexGuard},
};

use smallvec::SmallVec;

use super::trajectory::{Path, Paths, Position, Traced, Tracked};
use crate::{Entity, Transform2d, Vec2};

/// The only stores a movement can reach in this invocation. The writer
/// is borrowed while preparing and returning a projection. The authored
/// callback and parallel workers receive only the individual edits.
#[derive(Clone, Copy)]
pub(crate) struct Writer<'a> {
    tracking: bool,
    two: &'a Mutex<<Vec2 as Point>::Rows>,
    #[cfg(not(thrum_flat))]
    three: &'a Mutex<<Vec3 as Point>::Rows>,
}

impl<'a> Writer<'a> {
    pub(crate) const fn new(
        tracking: bool,
        two: &'a Mutex<super::SpaceRows>,
        #[cfg(not(thrum_flat))] three: &'a Mutex<crate::space3d::SpaceRows>,
    ) -> Self {
        Self {
            tracking,
            two,
            #[cfg(not(thrum_flat))]
            three,
        }
    }
}

/// A position a path runs through, in the plane or in space, with the transform that holds it.
pub(crate) trait Point: Position + 'static {
    type Transform: Any;
    type Rows: Tracked<Self>;

    fn of(at: &Self::Transform) -> Self;
    fn set(self, at: &mut Self::Transform);
    fn rows(writer: Writer<'_>) -> MutexGuard<'_, Self::Rows>;
}

impl Point for Vec2 {
    type Transform = Transform2d;
    type Rows = super::SpaceRows;

    fn of(at: &Transform2d) -> Self {
        at.position
    }
    fn set(self, at: &mut Transform2d) {
        at.position = self;
    }
    fn rows(writer: Writer<'_>) -> MutexGuard<'_, Self::Rows> {
        writer.two.lock().expect("transform paths")
    }
}

#[cfg(not(thrum_flat))]
impl Point for Vec3 {
    type Transform = Transform3d;
    type Rows = crate::space3d::SpaceRows;

    fn of(at: &Transform3d) -> Self {
        at.position
    }
    fn set(self, at: &mut Transform3d) {
        at.position = self;
    }
    fn rows(writer: Writer<'_>) -> MutexGuard<'_, Self::Rows> {
        writer.three.lock().expect("transform paths")
    }
}

pub(crate) struct Update<P> {
    prior: P,
    replace: bool,
    path: Path<P>,
}

/// A single snapshot for the projection. Every row on every crew sees
/// the same paths from earlier rules. It is dropped before the write pass.
pub(crate) struct Prior<P> {
    tracking: bool,
    paths: Option<Arc<Paths<P>>>,
}

impl<P: Point> Prior<P> {
    pub(crate) fn new(writer: Writer<'_>) -> Self {
        let tracking = writer.tracking;
        let paths = if tracking {
            let mut rows = P::rows(writer);
            let paths = rows.paths();
            (!paths.is_empty()).then(|| Arc::clone(paths))
        } else {
            None
        };
        Self { tracking, paths }
    }

    pub(crate) fn edits(&self, entity: Entity) -> Edits<P> {
        if !self.tracking {
            Edits::Off
        } else if self
            .paths
            .as_ref()
            .is_some_and(|paths| paths.contains_key(&entity))
        {
            Edits::Earlier
        } else {
            Edits::Straight
        }
    }
}

/// A mutable transform keeps its own exceptional movements. A plain move
/// spends no allocation and no worker ever needs to lock another's row.
pub(crate) enum Edits<P> {
    Off,
    Straight,
    Earlier,
    Changed(Box<SmallVec<[Update<P>; 1]>>),
}

impl<P: Point> Edits<P> {
    fn record(&mut self, prior: P, path: &Path<P>, replace: bool) {
        match self {
            Self::Off => return,
            Self::Straight if !replace && prior == path.start && path.bends.is_empty() => return,
            Self::Changed(updates) => {
                updates.push(Update {
                    prior,
                    path: path.clone(),
                    replace,
                });
                return;
            }
            Self::Straight | Self::Earlier => {}
        }
        *self = Self::Changed(Box::new(smallvec::smallvec![Update {
            prior,
            path: path.clone(),
            replace
        }]));
    }

    pub(crate) fn follow(&mut self, at: &mut P::Transform, path: &Path<P>, position: P) {
        self.record(P::of(at), path, false);
        position.set(at);
    }

    pub(crate) fn teleport(&mut self, at: &mut P::Transform, point: P) {
        self.record(P::of(at), &Path::straight(point, point), true);
        point.set(at);
    }
}

/// One lock, taken lazily during the existing column write pass. Only
/// rows with edits or a path from an earlier rule enter the path store.
pub(crate) struct Batch<'a, P: Point> {
    writer: Writer<'a>,
    rows: Option<MutexGuard<'a, P::Rows>>,
}

impl<'a, P: Point> Batch<'a, P> {
    pub(crate) const fn new(writer: Writer<'a>) -> Self {
        Self { writer, rows: None }
    }

    /// Return the number of row visits and fresh locks for this submission.
    pub(crate) fn submit(
        &mut self,
        entity: Entity,
        at: &P::Transform,
        edits: Edits<P>,
    ) -> (usize, usize) {
        let updates = match edits {
            Edits::Off | Edits::Straight => return (0, 0),
            Edits::Earlier => None,
            Edits::Changed(updates) => Some(*updates),
        };
        let mut locks = 0;
        let rows = self.rows.get_or_insert_with(|| {
            locks += 1;
            P::rows(self.writer)
        });
        if updates.is_none() && !rows.paths().contains_key(&entity) {
            return (1, locks);
        }
        let baseline = rows.start_position(entity);
        let position = P::of(at);
        let paths = Arc::make_mut(rows.paths());
        apply(paths, entity, baseline, position, updates);
        (1, locks)
    }
}

/// A character can still take a raw transform to write ordinary fields.
/// Such a write can shorten an earlier path, but never records a new one.
pub(crate) fn overwrite<T: Any>(writer: Writer<'_>, entity: Entity, value: &T) {
    if !writer.tracking {
        return;
    }
    let value: &dyn Any = value;
    if let Some(at) = value.downcast_ref::<Transform2d>() {
        Batch::<Vec2>::new(writer).submit(entity, at, Edits::Earlier);
    }
    #[cfg(not(thrum_flat))]
    if let Some(at) = value.downcast_ref::<Transform3d>() {
        Batch::<Vec3>::new(writer).submit(entity, at, Edits::Earlier);
    }
}

fn apply<P: Point>(
    paths: &mut Paths<P>,
    entity: Entity,
    baseline: Option<P>,
    position: P,
    updates: Option<SmallVec<[Update<P>; 1]>>,
) {
    let previous = paths.remove(&entity);
    let Some(updates) = updates else {
        if let Some(previous) = previous {
            keep_path(paths, entity, previous, baseline, position);
        }
        return;
    };
    let mut cut = previous.as_ref().is_some_and(|trace| trace.cut);
    let mut path = previous.map(|trace| trace.path);
    for Update {
        prior,
        path: next,
        replace,
    } in updates
    {
        path = Some(if !replace && prior == next.start {
            let earlier = match path {
                Some(earlier) if earlier.end == prior => earlier,
                Some(earlier) => Path::straight(earlier.start, prior),
                None => Path::straight(baseline.unwrap_or(prior), prior),
            };
            earlier.add(next)
        } else {
            cut = true;
            next
        });
    }
    let path = path.expect("a recorded transform update");
    let pose = path.end;
    keep_path(
        paths,
        entity,
        Traced { path, pose, cut },
        baseline,
        position,
    );
}

fn keep_path<P: Point>(
    paths: &mut Paths<P>,
    entity: Entity,
    mut trace: Traced<P>,
    baseline: Option<P>,
    position: P,
) {
    if trace.pose != position {
        trace.path = Path::straight(trace.path.start, position);
        trace.pose = position;
    }
    trace.path.compact();
    if trace.cut || trace.path.start != baseline.unwrap_or(position) || !trace.path.bends.is_empty()
    {
        paths.insert(entity, trace);
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    const SOLID: Layer = Layer::new("solid");

    #[derive(Resource)]
    struct Case(u32);

    #[expect(clippy::needless_pass_by_value, reason = "rules take Res by value")]
    fn prepare(case: Res<'_, Case>, mut level: LevelMut2d<'_>, mut entities: Entities<'_>) {
        let start = match case.0 {
            1 => {
                level.add_rect(Rect::new(vec2(-5, -1), vec2(5, 0)), SOLID);
                vec2(0, 0.1)
            }
            3 | 4 => {
                level.add_rect(Rect::new(vec2(1.1, -5), vec2(2, 5)), SOLID);
                Vec2::ZERO
            }
            _ => Vec2::ZERO,
        };
        entities.spawn((Transform2d::at(start.x, start.y), Collider2d::circle(0.1)));
    }

    #[expect(clippy::needless_pass_by_value, reason = "rules take Res by value")]
    fn step(
        case: Res<'_, Case>,
        level: Level2d<'_>,
        mover: Single<'_, (&mut Transform2d, &Collider2d)>,
    ) {
        let (at, body) = mover.into_inner();
        if case.0 == 2 {
            let carry = level.move_shape(at.position, body, vec2(2, 0)).on(SOLID);
            at.follow(&carry);
        }
        let delta = match case.0 {
            1 => vec2(2, -1),
            3 => vec2(3, 3),
            4 => vec2(4, 0),
            _ => vec2(0, 1),
        };
        let moved = level.move_shape(at.position, body, delta).on(SOLID);
        at.follow(&moved);
    }

    #[expect(clippy::needless_pass_by_value, reason = "rules take Res by value")]
    fn last_rule(case: Res<'_, Case>, space: Space2d<'_>) {
        let paths = &space.view.rows.paths;
        let legs = paths
            .values()
            .map(|trace| 1 + trace.path.bends.len())
            .sum::<usize>();
        let expected = if case.0 >= 3 { (1, 2) } else { (0, 0) };
        assert_eq!((paths.len(), legs), expected);
        println!(
            "case={} last_rule paths={} legs={legs}",
            case.0,
            paths.len()
        );
    }

    #[test]
    fn path_work_depends_on_edits_and_locks_once_per_column() {
        use super::{Batch, Prior};
        use crate::runtime::Candidate;

        for (tracking, changed, expected) in [
            (false, 1024, (0, 0)),
            (true, 0, (0, 0)),
            (true, 1, (1, 1)),
            (true, 1024, (1024, 1)),
        ] {
            let mut candidate = Candidate::default();
            candidate.state.presentation = tracking;
            let writer = candidate.path_writer();
            let prior = Prior::<Vec2>::new(writer);
            let mut batch = Batch::new(writer);
            let mut work = (0, 0);
            for i in 0..1024 {
                let entity = Entity(i);
                let mut pose = Transform2d::ORIGIN;
                let mut edits = prior.edits(entity);
                if i < changed {
                    edits.teleport(&mut pose, vec2(3, 4));
                }
                pose.position.x += 1;
                let (visits, locks) = batch.submit(entity, &pose, edits);
                work.0 += visits;
                work.1 += locks;
            }
            assert_eq!(work, expected);
            drop(batch);
            let prior = Prior::<Vec2>::new(writer);
            let paths = prior.paths.as_deref();
            assert_eq!(paths.map_or(0, super::Paths::len), expected.0);
            for trace in paths.into_iter().flat_map(super::Paths::values) {
                assert!(trace.cut);
                assert_eq!(trace.path.start, vec2(3, 4));
                assert_eq!(trace.path.end, vec2(4, 4));
            }
        }
    }

    #[derive(Component)]
    struct Walker(u32);

    fn ordinary_helper(at: &mut Transform2d) {
        at.position.x += 1;
    }

    fn advance(at: &mut Moving2d, walker: u32) {
        ordinary_helper(at);
        if walker == 918 {
            at.teleport(vec2(7, 8));
            let mut pose = at.pose();
            pose.position.y += 1;
            at.replace(pose);
        }
    }

    fn verify_cut(space: Space2d<'_>) {
        let paths = &space.view.rows.paths;
        assert_eq!(paths.len(), 1);
        let trace = paths.values().next().expect("one cut");
        assert!(trace.cut);
        assert_eq!(trace.path.start, vec2(7, 8));
        assert_eq!(trace.path.end, vec2(7, 9));
        assert_eq!(trace.pose, trace.path.end);
    }

    #[test]
    fn parallel_edits_belong_to_one_projection_and_replay() -> Result {
        fn scene(parallel: bool) -> Result<crate::TestGame> {
            Game::new("Movement")
                .max_entities(1024)
                .scene(move |scene: &mut Scene| {
                    scene.on_enter(|mut entities: Entities<'_>| {
                        for i in 0..1024 {
                            entities.spawn((
                                Transform2d::ORIGIN,
                                Collider2d::circle(0.1),
                                Walker(i),
                            ));
                        }
                    });
                    scene.rules(move |mut rows: Query<'_, (&mut Transform2d, &Walker)>| {
                        if parallel {
                            rows.par_each(|(at, walker)| advance(at, walker.0));
                        } else {
                            for (at, walker) in &mut rows {
                                advance(at, walker.0);
                            }
                        }
                    });
                    scene.rules(verify_cut);
                })
                .test()
        }

        let mut serial = scene(false)?;
        let mut crew = scene(true)?;
        serial.step()?;
        crew.step()?;
        assert_eq!(serial.digest(), crew.digest());
        assert_eq!(crew.stored_paths(), 0);
        crew.rewind(1)?;
        assert_eq!(crew.stored_paths(), 0);
        assert!(crew.replay_next()?);
        assert_eq!(serial.digest(), crew.digest());
        assert_eq!(crew.stored_paths(), 0);
        Ok(())
    }

    #[test]
    fn follow_storage_record() -> Result {
        println!("Transform2d bytes: {}", size_of::<Transform2d>());
        assert_eq!(size_of::<Transform2d>(), 16);
        for case in 0_u32..5 {
            let mut game = Game::new("Follow storage")
                .tick_rate(1)
                .resource(Case(case))
                .scene(|scene: &mut Scene| {
                    scene.on_enter(prepare);
                    scene.rules((step, last_rule));
                })
                .test()?;
            game.step()?;
            assert_eq!(game.stored_paths(), 0);
            println!("case={case} after_commit paths=0 legs=0");
            let endpoint = game.digest();
            game.rewind(1)?;
            assert_eq!(game.stored_paths(), 0);
            assert!(game.replay_next()?);
            assert_eq!(game.digest(), endpoint);
            assert_eq!(game.stored_paths(), 0);
        }
        Ok(())
    }
}
