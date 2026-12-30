//! Gather poses and bodies for the doors, then write each decision to its own entity.
use crate::{
    Body3d, Collider3d, Emit, Entity, Error, Family, Level3d, Num, Params, Players, Query, Result,
    Seconds, Tick, Transform3d, Walker3d, Without,
    definition::{
        door::{
            Door3d, DoorUsed3d,
            leaf::{Near, Reach, Row, What, prepare},
        },
        steps::spatial::Hung,
    },
    space3d::Solid,
    vec3,
};
use thrum_sim3d::Shape;

/// One tick of the doors.
pub(super) fn step(
    leaves: &mut Leaves<'_, '_, '_, '_>,
    bodies: &Bodies<'_, '_, '_, '_, '_>,
    posts: Doorposts<'_>,
) -> Result {
    let Doorposts {
        _hung,
        level,
        family,
        players,
        tick,
        mut used,
    } = posts;
    let mut rows = Vec::new();
    for (entity, door, at, collider) in &*leaves {
        let Some(collider) = collider else {
            return Err(bare(entity));
        };
        let tree = family.tree();
        let parent = tree.parent(entity).map(|parent| family.world3d(parent));
        let whole = tree.ancestors(entity).last().unwrap_or(entity);
        rows.push(Row::new(entity, *door, *at, collider, whole, parent));
    }
    if rows.is_empty() {
        return Ok(());
    }
    prepare(&mut rows);
    let characters: Vec<Entity> = players
        .iter()
        .filter_map(|player| players.character(player))
        .collect();
    let dt = Seconds::lit(1.0) * tick.dt();
    let wall = |at, part: &Collider3d| level.touching(at, part).any();
    // Give each order its answer in leaf order, even a refusal by a
    // resting leaf. Movement reports follow all the orders of this tick.
    let mut movement = smallvec::SmallVec::<[DoorUsed3d; 4]>::new();
    for row in &mut rows {
        if let Some(reach) = row.reach() {
            let near = near(&reach, bodies, &family, &characters);
            row.turn(&near, &wall, dt, &mut |event| movement.push(event));
        }
        if let Some(answer) = row.answer() {
            used.send(answer);
        }
    }
    for event in movement {
        used.send(event);
    }
    for (row, (_, door, at, collider)) in rows.into_iter().zip(leaves.iter_mut()) {
        let placed = row.placement();
        if at.pose() != placed.pose {
            at.replace(placed.pose);
        }
        if let (Some(collider), Some(solid)) = (collider, placed.solid) {
            collider.set_solid(solid);
        }
        if *door != placed.door {
            *door = placed.door;
        }
    }
    Ok(())
}

/// The step's leaves, whose references each have a lifetime of their own.
pub(super) type Leaves<'t, 'a, 'b, 'c> = Query<
    't,
    (
        Entity,
        &'a mut Door3d,
        &'b mut Transform3d,
        Option<&'c mut Collider3d>,
    ),
>;

/// Everything else that a leaf can meet.
pub(super) type Bodies<'t, 'a, 'b, 'c, 'd> = Query<
    't,
    (
        Entity,
        &'a Transform3d,
        &'b Collider3d,
        Option<&'c Body3d>,
        Option<&'d Walker3d>,
    ),
    Without<Door3d>,
>;

/// What the step reads and says besides the leaves and the bodies.
/// ```
/// use thrum::prelude::*;
/// fn yard(scene: &mut Scene) { scene.rules(doors3d::step); }
/// ```
#[doc(hidden)]
#[derive(Params)]
pub struct Doorposts<'t> {
    _hung: crate::Res<'t, Hung>,
    level: Level3d<'t>,
    family: Family<'t>,
    players: Players<'t>,
    tick: Tick,
    used: Emit<'t, DoorUsed3d>,
}

fn bare(entity: Entity) -> Error {
    Error::refused(
        "T0634",
        format!("doors3d::step, {entity:?}"),
        "a Door3d has no Collider3d",
        "Give the leaf a box as large as its Model, as in Collider3d::cuboid(0.9, 2.1, 0.05).standing().",
    )
}

/// Everybody and everything that a leaf could meet on its way.
fn near(
    room: &Reach,
    bodies: &Bodies<'_, '_, '_, '_, '_>,
    family: &Family<'_>,
    characters: &[Entity],
) -> Vec<Near> {
    let middle = room.middle;
    let reach = room.radius;
    let tree = family.tree();
    let mut near = Vec::new();
    for (who, own, collider, body, walker) in bodies {
        if collider.is_sensor() {
            continue;
        }
        let whole = tree.ancestors(who).last().unwrap_or(who);
        if tree.parent(who).is_none() && own.position.distance(middle) > reach + 8 {
            continue;
        }
        if whole == room.whole {
            continue;
        }
        let at = match tree.parent(who) {
            Some(_) => family.world3d(who),
            None => *own,
        };
        let shapes: Vec<Shape> = collider
            .parts()
            .iter()
            .map(|part| part.placed(at))
            .collect();
        let far = |shape: &Shape| {
            let (low, high) = shape.bounds();
            let [low, high] = [low, high].map(crate::space3d::from_point);
            let gap = |low: Num, high: Num, at: Num| (low - at).max(at - high).max(0);
            let gaps = vec3(
                gap(low.x, high.x, middle.x),
                gap(low.y, high.y, middle.y),
                gap(low.z, high.z, middle.z),
            );
            gaps.length() > reach
        };
        if shapes.iter().all(far) {
            continue;
        }
        // A capsule that no force moves is somebody whom a rule moves.
        let loose = body.is_some_and(Body3d::is_dynamic);
        let stands = matches!(collider.parts(), [part] if matches!(part.solid, Solid::Capsule(..)));
        let what = if walker.is_some() || characters.contains(&whole) || stands && !loose {
            What::Person
        } else if loose {
            What::Loose
        } else {
            What::Thing
        };
        near.push(Near {
            shapes,
            at: at.position,
            what,
            fixed: body.is_some_and(|body| !loose && !body.is_kinematic()),
        });
    }
    near
}
