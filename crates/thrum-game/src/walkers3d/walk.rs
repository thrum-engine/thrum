//! One tick of everybody who walks: what each wants, how the crowd lets him, and where that puts him.

use std::collections::BTreeMap;

use thrum_core::profile::Number;
use thrum_nav::{NavSolid, PolyRef, Spot};
use thrum_npc::{Crowd, EASE, Held, Moved, Obstacle, Share, Stance, Walker};
use thrum_sim3d::Vector3;

use crate::{
    Body3d, Collider3d, DoorUsed3d, Emit, Entity, Error, Family, Level3d, Num, Players, Query,
    Random, Result, Rot3, Seconds, Tick, Transform3d, Vec3, Without, num,
    space::Filter,
    space3d::{Move3d, Solid, from_point, point},
    vec3,
};

use super::{
    Goal3d, Going, GroundWork, Others, Walker3d, Walkers, Workers,
    doors::{Comer, Crossed, Doors, Gates, Halt},
    ground::{self, Ask, Barred, BoxParts, Leads, STEP, Wanted},
    held,
    notice::{EYES, place},
    orders::{CHOOSE, Heads, Searcher},
};

/// Half the width of the body that touches others, as a share of the collider's.
const SHOULDERS: Num = num(0.7);
/// A walker sets off again when somebody it was sent to is this much further away than where it stopped.
const FOLLOWS: Num = num(0.6);
/// Walkers keep this much clear of what is no walker. A player who comes up against one, and goes no
/// further than its collider lets him, so pushes it on before him.
const PRESS: Num = num(0.03);
/// Bodies give this much before a wall behind one of them makes any difference.
const SQUEEZES: Num = num(0.9);
/// Near enough to have arrived.
const THERE: Num = num(0.1);
/// How much farther from his goal than where he stopped one who stands may be moved before he sets off
/// again, in metres. A crowd that presses round one place moves people about by less.
const STRAYS: Num = num(1.0);
/// How fast somebody who runs slows down to stop, in metres a second each second.
const SLOWS: Num = num(4.0);
/// Ticks without progress after which a walker is said to wait.
pub(super) const HELD: u8 = 90;
/// How many ticks apart those far from every player steer.
const APART: u32 = 4;
/// How many ticks apart those on their way look for ground that is still to be made.
const LOOKS: u64 = 60;
/// The acceleration of whoever is in the air.
const FALLS: Num = num(-9.81);

#[derive(Default)]
struct Scratch {
    held: held::Said,
    said: std::collections::BTreeSet<(Entity, [u32; 3])>,
    crowd: Crowd,
    walkers: Vec<Walker>,
    moved: Vec<Moved>,
    rows: Vec<Row>,
    targets: Targets,
    boxes: Vec<(Entity, BoxParts)>,
    /// Where the ground lets each one stand after the tick.
    places: Vec<Option<Spot>>,
}

/// The two queries are already in entity order. Keep the two columns in
/// scratch, and search only when a different person is being followed.
#[derive(Default)]
struct Targets {
    radii: Vec<(Entity, Num)>,
    widths: Vec<(Entity, Num)>,
    last: Option<(Entity, Target)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Walker(Num),
    Other(Num),
    Missing,
}

impl Target {
    fn distance(self, radius: Num) -> Num {
        match self {
            Self::Walker(theirs) => (radius + theirs) * SHOULDERS + num(0.05),
            Self::Other(theirs) => radius + theirs + PRESS + num(0.02),
            Self::Missing => Num::ZERO,
        }
    }
}

impl Targets {
    fn gather(
        &mut self,
        radii: impl Iterator<Item = (Entity, Num)>,
        widths: impl Iterator<Item = (Entity, Num)>,
    ) {
        self.last = None;
        self.radii.clear();
        self.radii.extend(radii);
        self.widths.clear();
        self.widths.extend(widths);
        debug_assert!(self.radii.is_sorted_by_key(|row| row.0));
        debug_assert!(self.widths.is_sorted_by_key(|row| row.0));
    }

    /// The target and the number of column entries examined.
    fn get(&mut self, whom: Entity) -> (Target, usize) {
        if let Some((who, target)) = self.last
            && who == whom
        {
            return (target, 0);
        }
        let mut probes = 0;
        let mut lookup = |rows: &[(Entity, Num)]| {
            let at = rows.binary_search_by_key(&whom, |row| {
                probes += 1;
                row.0
            });
            at.ok().map(|at| rows[at].1)
        };
        let target = lookup(&self.radii)
            .map(Target::Walker)
            .or_else(|| lookup(&self.widths).map(Target::Other))
            .unwrap_or(Target::Missing);
        self.last = Some((whom, target));
        (target, probes)
    }
}

/// Where a goal leads those of one sort and island.
struct Place {
    spot: Spot,
    /// Whether that is near enough to it.
    reaches: bool,
    /// Which of the tick's trees goes there, once somebody has asked for the way.
    tree: Option<usize>,
}

/// Each distinct route tree keeps the position of its first request.
/// Rows lend their sorted door numbers for the duration of this pass.
#[derive(Default)]
struct Requests<'a> {
    index: BTreeMap<(usize, &'a [u16], PolyRef), usize>,
    trees: Vec<Leads>,
}

impl<'a> Requests<'a> {
    fn tree(&mut self, sort: usize, barred: &'a [u16], poly: PolyRef) -> usize {
        // Most crowds need only a few trees. Keep that fixed prefix
        // outside the map and index the rest by their complete route key.
        const DIRECT: usize = 4;
        let key = (sort, barred, poly);
        for (index, lead) in self.trees.iter().take(DIRECT).enumerate() {
            if (lead.sort, lead.barred.as_slice(), lead.poly) == key {
                return index;
            }
        }
        let position = self.trees.len();
        if position >= DIRECT {
            let first = *self.index.entry(key).or_insert(position);
            if first != position {
                return first;
            }
        }
        self.trees.push(Leads {
            sort,
            barred: barred.to_vec(),
            poly,
        });
        position
    }
}

/// One walker of the tick.
#[derive(Clone)]
struct Row {
    sort: usize,
    radius: Num,
    height: Num,
    /// Where it stands on the ground, or nothing when it is in the air or its ground is not made.
    spot: Option<Spot>,
    /// Whether the ground under it is still to be made, and whether some on its way is.
    awaits: bool,
    lacks: bool,
    /// Where its order sends it now, if it has one.
    heads: Option<Heads>,
    target: Option<Vec3>,
    /// Whether it stood and something took it well away from there.
    strayed: bool,
    /// The place on the ground it goes to, and whether that is as near as its goal has ground.
    goal: Option<(Spot, bool)>,
    /// The next place to walk to and the one after.
    lead: Option<thrum_nav::Lead>,
    /// How near he can come to somebody he is sent to before they touch.
    meets: Num,
    /// The doors that are walls to him, the first one on his way, the corners of that as far as it and
    /// where he is held by it.
    barred: Barred,
    corners: Vec<Vector3>,
    crossed: Option<Crossed>,
    halt: Option<Halt>,
    /// How near he comes to a shut leaf, or nothing if he goes through it.
    keeps: Option<Num>,
    wants: Vec3,
    /// How many ticks it answers for in this one. Far from every player it does so for a few at once,
    /// and glides on through the others.
    ticks: u32,
}

impl Row {
    /// Whether its order sends it to another place than before.
    fn moves(&self, walker: &Walker3d) -> bool {
        let to = self.target;
        to.is_some_and(|to| walker.goal.distance(to) > STEP)
    }
}

/// The size of a walker from its standing capsule, or what is wrong with it.
pub(super) fn size(
    walker: &Walker3d,
    collider: &Collider3d,
    at: &Transform3d,
) -> std::result::Result<(Num, Num), &'static str> {
    if walker.crowded {
        return Err("walks on more than four layers");
    }
    let [part] = collider.parts() else {
        return Err("has a compound collider");
    };
    let Solid::Capsule(radius, half) = part.solid else {
        return Err("has a collider that is no capsule");
    };
    let scale = at.scale.abs();
    let height = (half + radius) * 2;
    let foot = part.offset - vec3(0, height / 2, 0);
    if part.turn != Rot3::IDENTITY || foot.length() > 0.01 {
        return Err("has a capsule that does not stand on its transform");
    }
    if collider.is_sensor() {
        return Err("has a sensor for a collider");
    }
    Ok((radius * scale, height * scale))
}

fn unfit(entity: Entity, why: &str) -> Error {
    Error::refused(
        "T0628",
        format!("walkers3d::step, entity {entity}"),
        format!("a Walker3d {why}"),
        "Give it Collider3d::capsule(radius, height).standing(), which says how big it is.",
    )
}

/// What a tick walks through, besides the ground it makes.
pub(super) struct World<'a, 't> {
    pub(super) work: &'a mut crate::__derive::StepWork<'t>,
    pub(super) level: &'a Level3d<'t>,
    pub(super) family: &'a Family<'t>,
    pub(super) settings: super::Walkers3d,
    pub(super) random: &'a Random,
    pub(super) workers: Workers,
    pub(super) tick: Tick,
    /// Those who have fallen, in order.
    pub(super) down: &'a [Entity],
    pub(super) gates: &'a Gates,
}

pub(super) fn step(
    walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
    others: &Others<'_, '_, '_, '_>,
    places: &Query<'_, &Transform3d, Without<Walker3d>>,
    ground: &mut GroundWork,
    world: World<'_, '_>,
    players: Players<'_>,
    hands: &mut Hands<'_, '_, '_>,
) -> Result {
    let World {
        work,
        level,
        family,
        settings,
        random,
        workers,
        tick,
        down,
        gates,
    } = world;
    let scratch = work.borrow::<Scratch>();
    scratch.gather(ground, walkers, places, level)?;
    scratch.head(walkers, tick);
    let characters = players
        .iter()
        .filter_map(|player| players.character(player));
    let characters: Vec<Entity> = characters.collect();
    let others = || apart(others, places, family).filter(|(who, ..)| !gates.has(*who));
    scratch.near_whom(walkers, others(), family);
    boxes(&mut scratch.boxes, others(), &characters);
    ground.settle_boxes(level, tick, &scratch.boxes);
    scratch.lay_ground(ground, walkers, level, workers, tick);
    let dt = tick.dt();
    let seen = characters
        .iter()
        .filter_map(|&character| Some((character, places.get(character).copied()?.position)));
    let seen = ground.follow_players(seen, dt);
    scratch.share(walkers, &seen, settings.full as usize, tick);
    scratch.place(ground, walkers, level, down);
    scratch.look_round(ground, walkers, level, random);
    scratch.bar(walkers, gates, tick);
    scratch.find_ways(ground, walkers, level, tick, gates);
    scratch.meet_doors(walkers, gates, hands, tick);
    let (who, obstacles) = obstacles(ground, others(), &seen);
    scratch.steer(ground, walkers, &obstacles, gates, tick);
    scratch.land(ground, gates, dt);
    scratch.write(ground, walkers, level, dt);
    scratch.say_held(walkers, &who, &obstacles, tick);
    Ok(())
}

/// The doors, and what is said of them.
type Hands<'a, 't, 'u> = (&'a mut Doors<'t>, &'a mut Emit<'u, DoorUsed3d>);

/// Everything else with a collider where it is in the world, without what a walker carries.
fn apart<'a>(
    others: &'a Others<'_, '_, '_, '_>,
    places: &'a Query<'_, &Transform3d, Without<Walker3d>>,
    family: &'a Family<'_>,
) -> impl Iterator<Item = Other<'a>> {
    let tree = family.tree();
    let carried = move |who| {
        let whole = tree.ancestors(who).last();
        whole.is_some_and(|whole| places.get(whole).is_none())
    };
    let apart = others.iter().filter(move |(who, ..)| !carried(*who));
    apart.map(|(who, own, collider, body)| (who, place(family, who, own), collider, body))
}

type Other<'a> = (Entity, Transform3d, &'a Collider3d, Option<&'a Body3d>);

/// The boxes and compounds with a body that could come to rest and be ground, by entity.
fn boxes<'a>(
    boxes: &mut Vec<(Entity, BoxParts)>,
    others: impl Iterator<Item = Other<'a>>,
    characters: &[Entity],
) {
    boxes.clear();
    boxes.extend(
        others
            .filter(|(entity, _, collider, body)| {
                body.is_some() && !collider.is_sensor() && !characters.contains(entity)
            })
            .filter_map(|(entity, at, collider, _)| {
                let solids = collider
                    .parts()
                    .iter()
                    .filter_map(|part| match part.placed(at) {
                        thrum_sim3d::Shape::Cuboid { center, half_edges } => {
                            Some(NavSolid { center, half_edges })
                        }
                        // Somebody stands on a crate of a model as on the box round it.
                        hull @ thrum_sim3d::Shape::Hull { .. } => {
                            let (center, half_edges) = hull.boxed();
                            Some(NavSolid { center, half_edges })
                        }
                        _ => None,
                    });
                let solids: BoxParts = solids.collect();
                (!solids.is_empty()).then_some((entity, solids))
            }),
    );
    debug_assert!(boxes.is_sorted_by_key(|row| row.0));
}

/// Everything that is neither a walker nor ground, as walkers go round it, and what each is.
fn obstacles<'a>(
    ground: &GroundWork,
    others: impl Iterator<Item = Other<'a>>,
    players: &[(Entity, Vec3, Vec3)],
) -> (Vec<Entity>, Vec<Obstacle>) {
    let mut obstacles = Vec::new();
    let mut who = Vec::new();
    for (entity, at, collider, body) in others {
        if collider.is_sensor() || ground.rests(entity) {
            continue;
        }
        let player = players.iter().find(|(who, ..)| *who == entity);
        let velocity = player
            .map(|(_, _, velocity)| *velocity)
            .or(body.map(Body3d::velocity))
            .unwrap_or(Vec3::ZERO);
        let velocity = vec3(velocity.x, 0, velocity.z);
        // Nobody dodges what flies at him faster than a man runs.
        if velocity.length() > 8 {
            continue;
        }
        for part in collider.parts() {
            obstacles.extend(obstacle(part.placed(at), velocity));
            who.resize(obstacles.len(), entity);
        }
    }
    (who, obstacles)
}

/// What a solid takes up on the ground.
fn obstacle(shape: thrum_sim3d::Shape, velocity: Vec3) -> Option<Obstacle> {
    let zero = Number::ZERO;
    let flat = |v: Vector3| Vector3::new(v.x, zero, v.z);
    let unit = |v: Vector3| {
        let length = v.length();
        if length > Number::literal(0.001) {
            v * (Number::ONE / length)
        } else {
            Vector3::AXES[0]
        }
    };
    let (middle, edges, radius) = match shape {
        thrum_sim3d::Shape::Cuboid { center, half_edges } => (center, half_edges, zero),
        thrum_sim3d::Shape::Hull { .. } => {
            let (center, half_edges) = shape.boxed();
            (center, half_edges, zero)
        }
        thrum_sim3d::Shape::Capsule { ends, radius } => {
            let half = Number::literal(0.5);
            let axis = (ends[1] - ends[0]) * half;
            (
                (ends[0] + ends[1]) * half,
                [axis, Vector3::ZERO, Vector3::ZERO],
                radius,
            )
        }
        thrum_sim3d::Shape::Sphere { center, radius } => (center, [Vector3::ZERO; 3], radius),
        thrum_sim3d::Shape::Triangle { .. } => return None,
    };
    let longest = edges
        .into_iter()
        .map(flat)
        .fold(Vector3::ZERO, |best, edge| {
            if edge.dot(edge) > best.dot(best) {
                edge
            } else {
                best
            }
        });
    let along = unit(longest);
    let side = Vector3::new(-along.z, zero, along.x);
    let reach = |axis: Vector3| {
        edges
            .iter()
            .fold(zero, |sum, edge| sum + edge.dot(axis).abs())
    };
    let up = reach(Vector3::AXES[1]) + radius;
    Some(Obstacle {
        at: Vector3::new(middle.x, middle.y - up, middle.z),
        velocity: point(velocity),
        along,
        half: [reach(along), reach(side)],
        radius: radius + PRESS.0,
        height: up + up,
    })
}

impl Scratch {
    /// Take in who walks, and what each was told since the last step.
    fn gather(
        &mut self,
        ground: &mut GroundWork,
        walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
        places: &Query<'_, &Transform3d, Without<Walker3d>>,
        level: &Level3d<'_>,
    ) -> Result {
        self.rows.clear();
        for (entity, walker, at, collider, body, _) in walkers.iter() {
            if body.is_some_and(Body3d::is_dynamic) {
                return Err(unfit(entity, "has a dynamic body, which only forces move"));
            }
            let (radius, height) = size(walker, collider, at).map_err(|why| unfit(entity, why))?;
            let known = ground.known(radius, height, &walker.on);
            if known.is_none() && ground::agent(radius, height).is_none() {
                return Err(unfit(entity, "has a capsule without a size"));
            }
            let sort = known.or_else(|| ground.sort_of(radius, height, &walker.on));
            let sort = sort.ok_or_else(|| {
                Error::refused(
                    "T0629",
                    format!("walkers3d::step, entity {entity}"),
                    format!(
                        "a body {} m wide and {} m high is a fifth sort of walker in this scene",
                        (radius * 2).f32(),
                        height.f32()
                    ),
                    "Give walkers one of four sizes and sets of layers. Sizes within a tenth are one, and a size asked of Walkable3d counts.",
                )
            })?;
            let resolve = |goal| match goal {
                Goal3d::Place(place) => place,
                Goal3d::Noticed(noticed) => noticed.place,
                Goal3d::Entity(entity) => walkers
                    .get(entity)
                    .map(|(_, _, at, ..)| at.position)
                    .or_else(|| places.get(entity).map(|at| at.position))
                    .unwrap_or(walker.goal),
            };
            let heads = walker.heads(at.position, level, resolve);
            let heads = heads.map_err(|missing| walker.no_mark(entity, &missing))?;
            let left = at.position.distance(walker.goal);
            self.rows.push(Row {
                sort,
                radius,
                height,
                spot: None,
                awaits: false,
                lacks: false,
                heads,
                target: heads.map(|heads| heads.to),
                strayed: heads.is_some() && walker.stands() && left > walker.left + STRAYS,
                goal: None,
                lead: None,
                meets: Num::ZERO,
                barred: Barred::new(),
                corners: Vec::new(),
                crossed: None,
                halt: None,
                keeps: (!walker.doors.passes()).then_some(radius),
                wants: Vec3::ZERO,
                ticks: 1,
            });
        }
        Ok(())
    }

    /// Have those on a round or a search go on to where their orders send them now.
    fn head(&self, walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>, tick: Tick) {
        let now = tick.number().0;
        for ((_, walker, at, _, _, senses), row) in walkers.iter_mut().zip(&self.rows) {
            let noticed = senses.and_then(|senses| senses.notes.last());
            walker.notes.note(|notes| notes.settle(now, noticed));
            if let Some(heads) = row.heads {
                walker.head(heads, flat_facing(at));
            }
        }
    }

    /// Choose where those look next who have looked about in a search for long enough.
    fn look_round(
        &mut self,
        ground: &GroundWork,
        walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
        level: &Level3d<'_>,
        random: &Random,
    ) {
        let mut chosen = 0;
        for ((entity, walker, _, _, _, senses), row) in walkers.iter_mut().zip(&mut self.rows) {
            let Some(spot) = row.spot.filter(|_| chosen < CHOOSE && walker.looks_on()) else {
                continue;
            };
            chosen += 1;
            let searcher = Searcher {
                entity,
                spot,
                sort: row.sort,
                eyes: row.height * EYES,
                senses: senses.as_deref(),
            };
            row.target = Some(walker.look_round(&searcher, ground, level, random));
            row.strayed = false;
        }
    }

    /// Mend and make ground for those who want some. Whoever is on his way looks for it only now and
    /// then, as the line to where he goes was made before he set off.
    fn lay_ground(
        &mut self,
        ground: &mut GroundWork,
        walkers: &Walkers<'_, '_, '_, '_, '_, '_>,
        level: &Level3d<'_>,
        workers: Workers,
        tick: Tick,
    ) {
        ground.ready(level, Some(workers.0));
        let turn = tick.number().0;
        let mut wanted = Vec::new();
        let mut who = Vec::new();
        for (index, ((_, walker, at, ..), row)) in walkers.iter().zip(&self.rows).enumerate() {
            let leaves = walker.fresh || row.moves(walker) || row.strayed;
            let asks = leaves
                || walker.going == Going::Waiting
                || (turn + index as u64).is_multiple_of(LOOKS)
                || !ground.made_at(row.sort, at.position);
            if asks {
                who.push(index);
                wanted.push(Wanted {
                    sort: row.sort,
                    at: at.position,
                    to: (row.target.filter(|_| leaves || !walker.stands()))
                        .filter(|&to| ground.in_reach(row.sort, to)),
                });
            }
        }
        if ground.advance(level, &wanted, workers.0) {
            for (index, want) in who.into_iter().zip(&wanted) {
                self.rows[index].lacks = ground.lacks(want);
            }
        }
    }

    /// Say who steers in this tick: those nearest a player, and some of the others in turn.
    fn share(
        &mut self,
        walkers: &Walkers<'_, '_, '_, '_, '_, '_>,
        players: &[(Entity, Vec3, Vec3)],
        full: usize,
        tick: Tick,
    ) {
        if self.rows.len() <= full {
            return;
        }
        let mut far: Vec<(u32, u32)> = walkers
            .iter()
            .zip(0..)
            .map(|((_, _, at, ..), index)| {
                let off = players.iter().map(|(_, player, _)| {
                    let to = at.position - *player;
                    to.dot(to)
                });
                // Squares are never negative, so their bits order as they do.
                (off.reduce(Num::min).unwrap_or(Num::ZERO).0.to_bits(), index)
            })
            .collect();
        if full > 0 {
            far.select_nth_unstable(full - 1);
        }
        let turn = tick.number().0;
        for &(_, index) in &far[full..] {
            let answers = (turn + u64::from(index)).is_multiple_of(u64::from(APART));
            self.rows[index as usize].ticks = if answers { APART } else { 0 };
        }
    }

    /// Find the ground under everybody, and who has left it.
    fn place(
        &mut self,
        ground: &mut GroundWork,
        walkers: &Walkers<'_, '_, '_, '_, '_, '_>,
        level: &Level3d<'_>,
        down: &[Entity],
    ) {
        for ((entity, walker, at, ..), row) in walkers.iter().zip(&mut self.rows) {
            row.awaits = down.binary_search(&entity).is_ok();
            if walker.thrown != Vec3::ZERO || row.awaits {
                continue;
            }
            let rises = walker.going == Going::Falling && walker.velocity.y > 0;
            let near = [row.radius.0, (STEP + num(0.1)).0];
            if !rises {
                row.spot = ground
                    .ground(row.sort)
                    .nearest(point(at.position), near, |_| true);
            }
            row.awaits = row.spot.is_none() && ground.awaited(row.sort, level, Some(at.position));
        }
    }

    /// Find where everybody goes and the way there.
    fn find_ways(
        &mut self,
        ground: &mut GroundWork,
        walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
        level: &Level3d<'_>,
        tick: Tick,
        gates: &Gates,
    ) {
        // Where each goal leads those of one sort and island, to whom the same doors are walls.
        let mut goals = BTreeMap::new();
        let mut requests = Requests::default();
        let mut asks: Vec<(u64, usize, Ask)> = Vec::new();
        for (index, ((entity, walker, ..), row)) in
            walkers.iter_mut().zip(&mut self.rows).enumerate()
        {
            if std::mem::take(&mut walker.fresh) {
                walker.since = tick.number().0;
                walker.goal = row.target.unwrap_or(walker.goal);
            }
            let Some(target) = row.target else {
                continue;
            };
            let Some(spot) = row.spot else {
                continue;
            };
            let person = walker.meets();
            let moved = row.moves(walker);
            if moved {
                walker.goal = target;
            }
            if walker.stands() && walker.going == Going::Arrived {
                let left = person && moved || row.strayed;
                let near = person
                    && from_point(spot.at).distance(target) < walker.short.max(row.meets) + FOLLOWS
                    && !(gates.near(spot.at)
                        && gates.part(from_point(spot.at), target, [row.radius, row.height]));
                if !left || near {
                    continue;
                }
                walker.set_off();
            }
            let sort = row.sort;
            // Whoever stands in the doorway of a door that is a wall to him gets out of it first.
            if ground
                .ground(sort)
                .gate(spot.poly)
                .is_some_and(|gate| row.barred.contains(&gate))
            {
                row.barred.clear();
            }
            let land = ground.walled(sort, &row.barred);
            let island = land.island(spot.poly).unwrap_or(u32::MAX);
            let goal = walker.goal;
            let barred = row.barred.as_slice();
            let key = (
                sort,
                barred,
                island,
                [goal.x, goal.y, goal.z].map(|axis| axis.0.to_bits()),
            );
            let found = goals.entry(key).or_insert_with(|| {
                let mine = land.toward(point(goal), |run| run == island)?;
                let any = land.toward(point(goal), |_| true)?;
                let [mine_off, any_off] =
                    [mine, any].map(|spot| from_point(spot.at).distance(goal));
                let joined = land.island(any.poly) == Some(island);
                let reaches = (joined || mine_off <= any_off + num(0.5)) && any_off <= 2;
                Some(Place {
                    spot: mine,
                    reaches,
                    tree: None,
                })
            });
            let reaches = found.as_ref().is_some_and(|place| place.reaches);
            if !reaches && (row.lacks || ground.awaited(sort, level, None)) {
                walker.set_off();
                walker.going = Going::Waiting;
                continue;
            }
            let Some(place) = found else {
                // So far off that nothing is near it.
                if walker.going != Going::NoWay {
                    walker.stay(Going::NoWay, from_point(spot.at));
                    say_no_way(&mut self.said, entity, goal, || {
                        no_way(ground, sort, goal, goal)
                    });
                }
                continue;
            };
            if reaches && walker.going == Going::NoWay {
                walker.set_off();
            } else if !reaches && walker.going != Going::NoWay {
                walker.set_off();
                walker.going = Going::NoWay;
                let near = from_point(place.spot.at);
                say_no_way(&mut self.said, entity, goal, || {
                    let way = (!row.barred.is_empty())
                        .then(|| ground.way_if_open(sort, spot, goal))
                        .flatten();
                    match way.and_then(|way| gates.first_barred(&way, &row.barred)) {
                        Some(door) => format!("door entity {door} on the way there stays shut"),
                        None => no_way(ground, sort, goal, near),
                    }
                });
            }
            row.goal = Some((place.spot, reaches));
            if walker.stands() {
                let off = from_point(place.spot.at).distance(from_point(spot.at));
                if !row.strayed && (!moved || off < STRAYS) {
                    continue;
                }
                walker.stood = Seconds::ZERO;
            }
            let tree = *place
                .tree
                .get_or_insert_with(|| requests.tree(sort, barred, place.spot.poly));
            asks.push((
                walker.since,
                index,
                Ask {
                    from: spot.poly,
                    goal: tree,
                },
            ));
        }
        let trees = requests.trees;
        asks.sort_by_key(|&(since, index, _)| (since, index));
        let indices: Vec<usize> = asks.iter().map(|&(_, index, _)| index).collect();
        let asks: Vec<Ask> = asks.into_iter().map(|(_, _, ask)| ask).collect();
        let (found, known) = ground.find(&trees, &asks);
        for ((index, ask), known) in indices.into_iter().zip(&asks).zip(known) {
            let row = &mut self.rows[index];
            if known
                && row.ticks > 0
                && let (Some(spot), Some((goal, _))) = (row.spot, row.goal)
            {
                let (tree, land) = (&found[ask.goal], ground.under(&trees[ask.goal]));
                row.lead = tree.lead(land, spot, goal.at);
                if gates.near(spot.at) {
                    row.corners = match row.lead {
                        Some(lead) if lead.after.is_none() => vec![spot.at, lead.corner],
                        _ => tree.corners(land, spot, goal.at).unwrap_or_default(),
                    };
                    row.crossed = gates.first(&row.corners);
                }
            }
        }
    }

    fn steer(
        &mut self,
        ground: &GroundWork,
        walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
        obstacles: &[Obstacle],
        gates: &Gates,
        tick: Tick,
    ) {
        self.walkers.clear();
        for ((_, walker, at, ..), row) in walkers.iter_mut().zip(&mut self.rows) {
            if row.spot.is_some() {
                row.wants = wants(walker, row);
            }
            self.walkers.push(as_seen(walker, at, row));
        }
        let dt = tick.dt().0;
        self.go_round(ground, obstacles, gates, dt);
        for (walker, row) in self.walkers.iter_mut().zip(&self.rows) {
            if let (Some(spot), Some(lead)) = (row.spot, row.lead)
                && walker.haste > Number::literal(0.5)
            {
                let room = walker.radius * Number::from_i32(6);
                let through = ground.ground(row.sort).narrows(spot, lead, room);
                walker.through = through.unwrap_or(Vector3::ZERO);
            }
        }
        // Streams that meet in a narrow place take turns of ten seconds. Of these two directions and
        // their opposites one at least tells the two ways through a door apart, however it lies.
        let round = tick.number().0 / crate::seconds(10).ticks(tick.rate).max(1);
        let slant = [0.125, 0.375].map(Number::literal)[usize::from(round % 8 >= 4)];
        let half = Number::literal(0.5) * Number::from_i32(i32::from(round % 2 == 1));
        let rows = &self.rows;
        let pace = |index: usize| match rows[index].ticks {
            _ if rows[index].spot.is_none() => Share::Rests,
            0 => Share::Glides,
            ticks => Share::Steers(ticks),
        };
        self.crowd.step(
            &self.walkers,
            obstacles,
            [dt, slant + half],
            pace,
            &mut self.moved,
        );
    }

    /// Have whoever something stands in the way of go past it on the nearer side that has room. When
    /// neither has, he walks up to it and waits.
    fn go_round(&mut self, ground: &GroundWork, obstacles: &[Obstacle], gates: &Gates, dt: Number) {
        let mut nearest: Vec<Option<(Num, Vec3)>> = Vec::new();
        // A leaf that stands open holds nobody up, and is gone round only where there is room.
        let leaves: Vec<(Entity, Obstacle)> = gates.leaves().collect();
        let rows = &self.rows;
        let beside = leaves.iter().flat_map(|(door, leaf)| {
            let all = self.walkers.iter().zip(rows).zip(0_u32..);
            let near = all.filter(move |((walker, row), _)| {
                let off = from_point(walker.at - leaf.at);
                off.dot(off) < 9 && row.crossed.is_none_or(|crossed| crossed.entity != *door)
            });
            near.map(move |(_, who)| (who, leaf))
        });
        let beside: Vec<(u32, &Obstacle)> = beside.collect();
        let met = self.crowd.look(&self.walkers, obstacles, dt).iter();
        let met = met.map(|&(who, what)| (who, &obstacles[what as usize]));
        for (who, obstacle) in met.chain(beside) {
            let (walker, row) = (&self.walkers[who as usize], &self.rows[who as usize]);
            let (Some(spot), Some(lead)) = (row.spot, row.lead) else {
                continue;
            };
            let way = row.wants.normalized_or_zero();
            let level = |at: Vector3| from_point(Vector3::new(at.x, Number::ZERO, at.z));
            let to = level(obstacle.at - walker.at);
            let half = obstacle.half.map(Num);
            let touch = Num(walker.girth + obstacle.radius)
                + (half[0] * half[0] + half[1] * half[1]).sqrt();
            let ahead = to.dot(way);
            let left = level(lead.corner - walker.at).length();
            let stands = from_point(obstacle.velocity).length() < num(0.3);
            let off = to - way * ahead;
            if way == Vec3::ZERO
                || !stands
                || ahead <= 0
                || ahead > (left + touch).min(3)
                || off.length() >= touch
            {
                continue;
            }
            nearest.resize(self.walkers.len(), None);
            let slot = &mut nearest[who as usize];
            if slot.is_some_and(|(nearest, _)| nearest <= ahead) {
                continue;
            }
            // Along the line that just clears it, which is square to it for somebody who touches it.
            let toward = to.normalized_or_zero();
            let side = vec3(-toward.z, 0, toward.x);
            let slant = ((touch + num(0.1)) / to.length().max(num(0.01))).min(1);
            let ahead_of_it = (Num::ONE - slant * slant).sqrt();
            let nearer = if off.dot(side) > 0 { -slant } else { slant };
            let land = ground.ground(row.sort);
            let reaches = |from: Spot, to: Vec3| {
                let reached = land.straight(from, walker.at + point(to));
                let short = level(reached.at - walker.at) - to;
                (short.length() < 0.05).then_some(reached)
            };
            let past = [nearer, -nearer].into_iter().find_map(|slant| {
                let past = (toward * ahead_of_it + side * slant) * to.length().max(num(0.5));
                let abreast = to + side * if slant > 0 { touch } else { -touch };
                // Past somebody who fills a door is a wall, however much room there is before it.
                reaches(reaches(spot, past)?, abreast).map(|_| past)
            });
            *slot = Some((ahead, past.unwrap_or(way)));
        }
        for (walker, nearest) in self.walkers.iter_mut().zip(nearest) {
            if let Some((_, past)) = nearest {
                let speed = from_point(walker.wants).length();
                walker.wants = point(past.normalized_or_zero() * speed);
            }
        }
    }

    /// Note how near each one who is sent to somebody comes before they touch.
    fn near_whom<'a>(
        &mut self,
        walkers: &Walkers<'_, '_, '_, '_, '_, '_>,
        others: impl Iterator<Item = Other<'a>>,
        family: &Family<'_>,
    ) {
        let sent = |walker: &Walker3d| {
            // At a metre they are as near as they come.
            let whom = walker.order.filter(|_| walker.short < 1)?;
            whom.meets().then(|| whom.whom()).flatten()
        };
        if !walkers.iter().any(|(_, walker, ..)| sent(walker).is_some()) {
            return;
        }
        let tree = family.tree();
        let wide = |shape: thrum_sim3d::Shape| {
            let (low, high) = shape.bounds();
            Num((high.x - low.x).max(high.z - low.z)) / 2
        };
        let widths = others.filter_map(|(who, at, collider, _)| {
            if tree.ancestors(who).last().unwrap_or(who) != who {
                return None;
            }
            let parts = collider.parts().iter().map(|part| wide(part.placed(at)));
            Some((who, parts.reduce(Num::max).unwrap_or(Num::ZERO)))
        });
        let radii = walkers
            .iter()
            .zip(&self.rows)
            .map(|((who, ..), row)| (who, row.radius));
        self.targets.gather(radii, widths);
        for ((_, walker, ..), row) in walkers.iter().zip(&mut self.rows) {
            let Some(whom) = sent(walker) else { continue };
            let (target, _) = self.targets.get(whom);
            row.meets = target.distance(row.radius);
        }
    }

    /// Note which doors are walls to whom.
    fn bar(&mut self, walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>, gates: &Gates, tick: Tick) {
        if gates.is_empty() {
            return;
        }
        for ((_, walker, ..), row) in walkers.iter_mut().zip(&mut self.rows) {
            row.barred = gates.barred(&mut walker.doors, tick.number().0, [row.radius, row.height]);
        }
    }

    /// Have everybody who comes to a door do what he does there.
    fn meet_doors(
        &mut self,
        walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
        gates: &Gates,
        (doors, used): &mut Hands<'_, '_, '_>,
        tick: Tick,
    ) {
        if gates.is_empty() {
            return;
        }
        let wanted = self.rows.iter().filter_map(|row| row.crossed);
        let wanted: Vec<Entity> = wanted.map(|crossed| crossed.entity).collect();
        for ((who, walker, at, ..), row) in walkers.iter_mut().zip(&mut self.rows) {
            // One who glides goes on as he did.
            if row.spot.is_none() || row.ticks == 0 {
                continue;
            }
            let comer = Comer {
                who,
                at: at.position,
                girth: row.radius,
                height: row.height,
                corners: &row.corners,
                crossed: row.crossed,
                passed: Seconds::lit(1.0) * (tick.dt() * i32::try_from(row.ticks).unwrap_or(1)),
            };
            row.halt = gates.meet(&mut walker.doors, &comer, &wanted, doors, used, tick);
            if let Some(halt) = row.halt {
                row.lead = Some(thrum_nav::Lead {
                    corner: halt.to,
                    after: None,
                });
            }
        }
    }

    /// Say of whoever has been held up for some seconds by whom he is, or by which door.
    fn say_held(
        &mut self,
        walkers: &Walkers<'_, '_, '_, '_, '_, '_>,
        who: &[Entity],
        obstacles: &[Obstacle],
        tick: Tick,
    ) {
        for (index, (entity, walker, at, ..)) in walkers.iter().enumerate() {
            let stuck = walker.slow >= HELD && !walker.stands();
            held::note(&mut self.held, entity, stuck, tick, || {
                let place = at.position;
                let way = self.rows[index].wants.normalized_or_zero();
                let ahead = |other: Vec3| {
                    let to = vec3(other.x - place.x, 0, other.z - place.z);
                    (to.dot(way) > 0).then(|| to.length())
                };
                let things = who.iter().zip(obstacles).filter_map(|(&who, thing)| {
                    let across = from_point(thing.along);
                    let side = vec3(-across.z, 0, across.x);
                    let to = place - from_point(thing.at);
                    let on =
                        |axis: Vec3, half: Number| axis * to.dot(axis).clamp(-Num(half), Num(half));
                    let near =
                        from_point(thing.at) + on(across, thing.half[0]) + on(side, thing.half[1]);
                    Some((ahead(near)? - Num(thing.radius), who))
                });
                let people = walkers.iter().filter(|(other, ..)| *other != entity);
                let people = people.filter_map(|(other, _, theirs, ..)| {
                    Some((ahead(theirs.position)? - self.rows[index].radius, other))
                });
                let near = things.chain(people);
                let near = near.reduce(|best, next| if next.0 < best.0 { next } else { best });
                let near = near.filter(|(off, _)| *off < self.rows[index].radius + num(0.4));
                let row = &self.rows[index];
                let by = near.map(|(_, who)| who).or(row.halt.map(|halt| halt.door));
                // Why there is no way has been said, and with it which door stays shut.
                (by.is_some() || walker.going != Going::NoWay).then_some((walker.goal, by))
            });
        }
    }

    /// Find where the ground lets everybody go. Whoever a wall keeps from giving way to somebody
    /// pressed hard against him gives along the wall, as two do whom a crowd presses into one door.
    fn land(&mut self, ground: &GroundWork, gates: &Gates, dt: Num) {
        self.places.clear();
        self.places
            .extend(self.rows.iter().zip(&self.moved).map(|(row, moved)| {
                let spot = row.spot?;
                let land = ground.ground(row.sort);
                let to = land.slide(spot, moved.to);
                // A shut leaf is a wall in ground that goes on beneath it.
                let keeps = row.keeps.filter(|_| gates.near(spot.at));
                Some(
                    match keeps.and_then(|keeps| gates.stops([keeps, row.height], spot.at, to.at)) {
                        Some(short) => land.slide(spot, short),
                        None => to,
                    },
                )
            }));
        let level = |at: Vector3| from_point(Vector3::new(at.x, Number::ZERO, at.z));
        let mut gives: Vec<(usize, Vec3)> = Vec::new();
        for (index, place) in self.places.iter().enumerate() {
            let Some(place) = place else { continue };
            let kept = level(self.moved[index].to - place.at);
            if kept.length() < num(0.001) {
                continue;
            }
            let wall = kept.normalized_or_zero();
            let along = vec3(-wall.z, 0, wall.x);
            let mut give = Num::ZERO;
            for (other, touch) in self.crowd.touching(index) {
                let Some(theirs) = &self.places[other] else {
                    continue;
                };
                let apart = level(place.at - theirs.at);
                let (off, on) = (apart.dot(wall), apart.dot(along));
                let near = Num(touch) * SQUEEZES;
                let clear = (near * near - off * off).max(0).sqrt();
                if on.abs() < clear {
                    let before = on > 0 || on == 0 && index > other;
                    let short = (clear - on.abs()) / 2;
                    give += if before { short } else { -short };
                }
            }
            if give != 0 {
                let most = num(3.0) * dt;
                gives.push((index, along * give.clamp(-most, most)));
            }
        }
        for (index, give) in gives {
            if let Some(place) = &mut self.places[index] {
                let to = place.at + point(give);
                let row = &self.rows[index];
                let given = ground.ground(row.sort).slide(*place, to);
                if !(row.keeps.is_some()
                    && gates.part(
                        from_point(place.at),
                        from_point(given.at),
                        [row.radius, row.height],
                    ))
                {
                    *place = given;
                }
            }
        }
    }

    /// Put everybody where the ground lets him go.
    fn write(
        &mut self,
        ground: &GroundWork,
        walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
        level: &Level3d<'_>,
        dt: Num,
    ) {
        let tick = Seconds::lit(1.0) * dt;
        for (index, (entity, walker, at, collider, ..)) in walkers.iter_mut().enumerate() {
            let row = &self.rows[index];
            let moved = &self.moved[index];
            let filter = ground::filter(&ground.sort(row.sort).on);
            let (Some(spot), Some(place)) = (row.spot, self.places[index]) else {
                walker.turns = Num::ZERO;
                if row.awaits {
                    walker.velocity = Vec3::ZERO;
                    if walker.order.is_some() {
                        walker.going = Going::Waiting;
                    }
                } else {
                    let going = walker.going;
                    fall(ground, walker, at, collider, row, level, filter, dt);
                    if walker.going == Going::NoWay && going != Going::NoWay {
                        say_no_way(&mut self.said, entity, walker.goal, || {
                            "there is no ground that it can walk on near it".to_owned()
                        });
                    }
                }
                continue;
            };
            if walker.going == Going::Falling {
                walker.velocity.y = Num::ZERO;
                walker.going = Going::Arrived;
                if walker.order.is_some() {
                    walker.set_off();
                }
            }
            // Whoever stands beside the ground, as after an edit of the level, comes onto it.
            let beside = at.position - from_point(spot.at);
            let beside = vec3(beside.x, 0, beside.z);
            let beside = beside * (Num::ONE - dt / beside.length().max(dt));
            let gone = from_point(place.at - spot.at);
            let gone = vec3(gone.x, 0, gone.z);
            let next = from_point(place.at) + beside;
            // The ground is made a little rough, so he feels for the floor. Gliding, he goes by its slope.
            let height = if row.ticks == 0 {
                at.position.y + from_point(place.at - spot.at).y
            } else {
                floor(level, &filter, ground, next, gone).unwrap_or(next.y)
            };
            let rate = gone.length() * 2 + dt / 2;
            let rise = (height - at.position.y).clamp(-rate, rate);
            let position = vec3(next.x, at.position.y + rise, next.z);
            if row.ticks > 0 {
                follow(walker, row, moved, gone / dt, place);
            }
            if walker.stands() {
                walker.stood += tick;
            }
            walker.velocity = gone / dt;
            walker.turns = Num(moved.turns);
            if at.position != position {
                at.position = position;
            }
            let facing = from_point(moved.facing);
            if facing != flat_facing(at) {
                at.rotation = Rot3::facing(facing);
            }
        }
    }
}

/// Take in how the tick went for an order.
fn follow(walker: &mut Walker3d, row: &Row, moved: &Moved, gone: Vec3, place: Spot) {
    if walker.stands() {
        walker.shut = None;
        return;
    }
    if let Some(halt) = row.halt.filter(|halt| halt.there) {
        walker.going = Going::AtDoor(halt.door);
        // Whoever stands behind him waits as he does.
        walker.shut = Some(0);
        walker.slow = walker.slow.saturating_sub(2);
        return;
    }
    let Some((goal, reaches)) = row.goal else {
        walker.shut = None;
        return;
    };
    if row.lead.is_none() {
        walker.going = if reaches {
            Going::Waiting
        } else {
            Going::NoWay
        };
        return;
    }
    let tried = row.wants.length();
    let ticks = u8::try_from(row.ticks).unwrap_or(1);
    if gone.length() < tried / 4 {
        walker.slow = walker.slow.saturating_add(ticks).min(180);
    } else {
        walker.slow = walker.slow.saturating_sub(ticks * 2);
    }
    walker.shut = match moved.held {
        Held::Shut(queue) => Some(queue),
        _ => None,
    };
    let left = from_point(goal.at - place.at);
    let left = vec3(left.x, 0, left.z).length();
    let person = walker.meets();
    let there = if row.halt.is_some() {
        false
    } else if person && reaches {
        let to = row.target.unwrap_or(walker.goal) - from_point(place.at);
        let straight = row.lead.is_some_and(|lead| lead.after.is_none()) && row.halt.is_none();
        // Near him he is held back as from anybody, and need not creep up the last bit.
        let near = if walker.short < super::SHORT {
            num(0.1)
        } else if gone.length() < 0.6 {
            num(0.35)
        } else {
            num(0.05)
        };
        straight && vec3(to.x, 0, to.z).length() <= walker.short.max(row.meets) + near
    } else {
        left <= THERE
    };
    let crowded = moved.held == Held::Arrived
        || moved.held == Held::Rival && (left < 0.7 || walker.slow > 15 && left < 1);
    if there || crowded {
        let going = match walker.going {
            Going::NoWay => Going::NoWay,
            _ => Going::Arrived,
        };
        walker.stay(going, from_point(place.at));
    } else if walker.going != Going::NoWay {
        let waits = walker.shut.is_some() || walker.slow >= HELD;
        walker.going = if waits {
            Going::Waiting
        } else {
            Going::Walking
        };
    }
}

fn flat_facing(at: &Transform3d) -> Vec3 {
    let forward = at.rotation.forward();
    vec3(forward.x, 0, forward.z).normalized_or_zero()
}

/// The velocity a walker would have if it were alone.
fn wants(walker: &Walker3d, row: &Row) -> Vec3 {
    let (Some(spot), Some(lead), false) = (row.spot, row.lead, walker.stands()) else {
        return Vec3::ZERO;
    };
    let pace = if walker.runs_there {
        walker.runs
    } else {
        walker.walks
    };
    let at = from_point(spot.at);
    let across = |to: Vector3| {
        let to = from_point(to) - at;
        vec3(to.x, 0, to.z)
    };
    let to = across(lead.corner);
    let length = to.length();
    let mut way = to.normalized_or_zero();
    if let Some(after) = lead.after {
        // He rounds a corner he comes near, and does not walk up to it and turn.
        let next = (across(after) - to).normalized_or_zero();
        let near = (Num::ONE - length / pace.max(num(0.1))).max(0);
        way = (way + next * (near / 2)).normalized_or_zero();
        return way * pace;
    }
    let person = walker.meets() && walker.going != Going::NoWay && row.halt.is_none();
    // Within reach of somebody is near enough, so he aims a little nearer than that.
    let left = if person {
        length - walker.short.max(row.meets) + num(0.1)
    } else if row.halt.is_some_and(|halt| !halt.there) {
        // Nor does he creep up to a door.
        length + num(0.12)
    } else {
        length
    };
    let on = vec3(walker.velocity.x, 0, walker.velocity.z).dot(way);
    way * pace.min(brakes(left, on).max(num(0.15)))
}

/// The speed to want so as to stop after `left` metres, going at `on`. He slows evenly, and over the
/// last bit ever more softly: from there he would stop on the spot by wanting nothing more.
fn brakes(left: Num, on: Num) -> Num {
    let ease = Num(EASE);
    let soft = SLOWS * ease * ease;
    let speed = if left < soft {
        left / ease
    } else {
        ((left - soft / 2) * SLOWS * 2).sqrt()
    };
    speed - speed.min(SLOWS * ease) + (speed - on) * 2
}

/// A walker as the crowd sees it.
fn as_seen(walker: &Walker3d, at: &Transform3d, row: &Row) -> Walker {
    let here = row.spot.map_or(point(at.position), |spot| spot.at);
    let goal = row
        .goal
        .map_or(walker.goal, |(goal, _)| from_point(goal.at));
    let stance = if let Some(queue) = walker.shut {
        Stance::Waiting(queue)
    } else if walker.stands() || row.lead.is_none() && row.ticks > 0 {
        Stance::Standing
    } else {
        Stance::Walking
    };
    let person = walker.meets();
    let halt = row.halt.filter(|halt| halt.there);
    let looks = walker
        .face
        .or(halt.map(|halt| halt.faces))
        .or(row.target.filter(|_| person && walker.arrived()))
        .map(|place| place - at.position);
    let looks = looks.or_else(|| walker.looks_about()).unwrap_or(Vec3::ZERO);
    let facing = flat_facing(at);
    let facing = if facing == Vec3::ZERO {
        vec3(0, 0, -1)
    } else {
        facing
    };
    Walker {
        at: here,
        velocity: point(vec3(walker.velocity.x, 0, walker.velocity.z)),
        facing: point(facing),
        turns: walker.turns.0,
        wants: point(row.wants),
        looks: point(vec3(looks.x, 0, looks.z)),
        goal: point(goal),
        radius: (row.radius * SHOULDERS).0,
        girth: row.radius.0,
        room: walker.room.0,
        height: row.height.0,
        stance,
        through: Vector3::ZERO,
        haste: (Num::from(i32::from(walker.slow)) / i32::from(HELD))
            .min(1)
            .0,
    }
}

/// The height of the ground under a place: the highest a step from here can take.
fn floor(
    level: &Level3d<'_>,
    filter: &Filter,
    ground: &GroundWork,
    at: Vec3,
    gone: Vec3,
) -> Option<Num> {
    if gone == Vec3::ZERO {
        return None;
    }
    let reach = STEP + num(0.05);
    let from = at + vec3(0, reach, 0);
    let mut height: Option<Num> = None;
    let mut take = |found: Num| height = Some(height.map_or(found, |best| best.max(found)));
    let down = vec3(0, reach * -2, 0);
    // Outside the world there is no floor.
    let _outside = level.each_ray(point(from), point(down), filter, |_, _, hit| {
        if hit.normal.y > 0 {
            take(from.y + down.y * hit.fraction);
        }
    });
    if let (Some(top), _) = ground.highest_top(at, from.y + down.y, from.y) {
        take(top);
    }
    height
}

/// Move somebody who is not on walkable ground: through the air, or back to it over what holds him.
#[expect(
    clippy::too_many_arguments,
    reason = "one walker's row and the world it falls through"
)]
fn fall(
    ground: &GroundWork,
    walker: &mut Walker3d,
    at: &mut Transform3d,
    collider: &Collider3d,
    row: &Row,
    level: &Level3d<'_>,
    filter: Filter,
    dt: Num,
) {
    walker.velocity += std::mem::take(&mut walker.thrown);
    walker.velocity.y += FALLS * dt;
    let mut shape = *collider;
    if at.scale != 1 {
        shape = Collider3d::capsule(row.radius, row.height).standing();
    }
    let step = walker.velocity * dt;
    let mut way = Move3d::fixed(*level, at.position, &shape, step).step_up(STEP);
    if walker.velocity.y > 0 {
        way = way.step_up(0).snap_down(0);
    }
    let moved = way.through(filter);
    let gone = (moved.position - at.position) / dt;
    if moved.on_floor() && walker.velocity.y <= 0 {
        // He walks off what he landed on, straight to the nearest ground he can walk on.
        let near = ground.ground(row.sort).nearest(
            point(moved.position),
            [num(6.0).0, num(6.0).0],
            |_| true,
        );
        let to = near.map_or(Vec3::ZERO, |spot| from_point(spot.at) - moved.position);
        if near.is_none() && walker.order.is_some() {
            walker.going = Going::NoWay;
        }
        walker.velocity = vec3(to.x, 0, to.z).normalized_or_zero() * walker.walks;
    } else {
        walker.velocity = gone;
        walker.going = Going::Falling;
        walker.stood = Seconds::ZERO;
    }
    // Below the world there is nothing to land on.
    if moved.position.y > -10_000 {
        at.position = moved.position;
    } else {
        walker.velocity = Vec3::ZERO;
    }
}

/// Say once why somebody finds no way.
fn say_no_way(
    said: &mut std::collections::BTreeSet<(Entity, [u32; 3])>,
    entity: Entity,
    goal: Vec3,
    why: impl FnOnce() -> String,
) {
    let key = [goal.x, goal.y, goal.z].map(|axis| axis.f32().to_bits());
    if said.insert((entity, key)) {
        let [x, y, z] = goal.f32().map(|axis| (axis * 100.0).round() / 100.0);
        let why = why();
        crate::notice::say(&format!(
            "Entity {entity} finds no way to ({x}, {y}, {z}): {why}."
        ));
    }
}

/// Why no way leads to a goal for somebody who can get as near to it as a place.
pub(super) fn no_way(ground: &GroundWork, sort: usize, goal: Vec3, place: Vec3) -> String {
    let any = ground.ground(sort).toward(point(goal), |_| true);
    let metres = |length: Num| (length.f32() * 100.0).round() / 100.0;
    let Some(any) = any.map(|spot| from_point(spot.at)) else {
        return "there is no ground".to_owned();
    };
    if any.distance(goal) > 2 {
        let off = metres(any.distance(goal));
        return format!("the nearest ground is {off} m away from it");
    }
    let across = vec3(any.x - place.x, 0, any.z - place.z).length();
    let up = any.y - place.y;
    if across < 1.5 && up > STEP {
        let [up, climbs] = [up, STEP].map(metres);
        return format!("a step of {up} m, and it climbs {climbs} m");
    }
    "nothing joins the ground there to where it stands".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Entities, Game, Ground, Layer, Scene, walkers3d};

    #[test]
    fn trees_follow_the_first_request_for_each_sort_set_of_doors_and_polygon() {
        let doors: [&[u16]; 4] = [&[], &[2], &[2, 5], &[5]];
        let mut requests = Requests::default();
        let mut seen: Vec<Leads> = Vec::new();
        for index in 0..4096 {
            let key = (index * 197) % 512;
            let sort = key % 4;
            let barred = doors[(key / 4) % 4];
            let poly = PolyRef {
                tile: [i32::try_from(key / 32).unwrap(), 0],
                poly: u16::try_from((key / 16) % 2).unwrap(),
            };
            let goal = Leads {
                sort,
                barred: barred.to_vec(),
                poly,
            };
            let first = seen.iter().position(|old| *old == goal).unwrap_or_else(|| {
                seen.push(goal);
                seen.len() - 1
            });
            assert_eq!(requests.tree(sort, barred, poly), first);
        }
        assert_eq!(seen.len(), 512);
        assert!(requests.trees == seen);
    }

    #[test]
    fn a_tick_that_runs_out_of_route_work_resumes_and_replays_in_the_same_order() {
        fn spawn(mut spawn: Entities<'_>) {
            for i in 0..384 {
                let mut walker = Walker3d::new();
                let x = i % 24;
                let z = i / 24;
                walker.run_to(match i % 7 {
                    0 => vec3(2, 0, 9),
                    1 => vec3(1200, 0, 1000),
                    2 => vec3(x * 2 + 4, 0, z * 2 + 2),
                    _ => vec3(49 - x * 2, 0, 31 - z * 2),
                });
                spawn.spawn((
                    Transform3d::at(x * 2 + 1, 0, z * 2 + 1),
                    Collider3d::capsule(0.35, 1.8).standing(),
                    walker,
                ));
            }
        }
        let mut game = Game::new("Routes")
            .max_entities(512)
            .scene(|s: &mut Scene| {
                s.ground(Ground::flat().on(Layer::new("ground")));
                s.on_enter(spawn);
                s.rules(walkers3d::step);
            })
            .test()
            .unwrap();
        // 329 requests for 54 trees use all 10,000 settlements on the
        // first tick, then 8,324 on the next. Recorded before indexing.
        let digests = [14_555_865_086_195_037_017, 16_614_893_880_737_663_486];
        for digest in digests {
            game.step().unwrap();
            assert_eq!(game.digest(), digest);
        }
        game.rewind(2).unwrap();
        for digest in digests {
            assert!(game.replay_next().unwrap());
            assert_eq!(game.digest(), digest);
        }
    }

    #[test]
    fn one_search_for_a_common_target_and_bounded_search_for_distinct_targets() {
        let mut targets = Targets::default();
        let prey = Entity(2_000);
        targets.gather(
            (0..1_000).map(|id| (Entity(id), num(0.35))),
            std::iter::once((prey, num(0.5))),
        );
        let mut shared = 0;
        for _ in 0..1_000 {
            let (target, compared) = targets.get(prey);
            shared += compared;
            assert_eq!(target, Target::Other(num(0.5)));
        }
        assert!((1..=12).contains(&shared), "{shared} entries");
        let mut distinct = 0;
        for id in (0..1_000).rev() {
            let (target, compared) = targets.get(Entity(id));
            distinct += compared;
            assert_eq!(target, Target::Walker(num(0.35)));
        }
        assert!(distinct <= 11_000, "{distinct} entries");
        assert_eq!(targets.get(prey).0, Target::Other(num(0.5)));
        targets.gather(std::iter::once((prey, num(0.4))), std::iter::empty());
        assert_eq!(targets.get(prey).0, Target::Walker(num(0.4)));
        targets.gather(std::iter::empty(), std::iter::empty());
        assert_eq!(targets.get(prey).0, Target::Missing);
    }

    #[test]
    fn a_close_pursuit_of_one_non_walker_keeps_its_path_through_rollback() {
        fn spawn(mut spawn: Entities<'_>) {
            let prey = spawn.spawn((Transform3d::at(-1, 0, -1), Collider3d::sphere(0.35)));
            for n in 0..1_000 {
                let mut walker = Walker3d::new();
                walker.within(0).run_to(prey);
                spawn.spawn((
                    Transform3d::at(n % 32, 0, n / 32),
                    Collider3d::capsule(0.35, 1.8).standing(),
                    walker,
                ));
            }
        }
        let mut game = Game::new("Pursuit")
            .max_entities(1_100)
            .scene(|s: &mut Scene| {
                s.ground(Ground::flat().on(Layer::new("ground")));
                s.on_enter(spawn);
                s.rules(walkers3d::step);
            })
            .test()
            .unwrap();
        game.step().unwrap();
        let digest = game.digest();
        assert_eq!(digest, 346_265_325_760_562_774);
        game.rewind(1).unwrap();
        assert!(game.replay_next().unwrap());
        assert_eq!(game.digest(), digest);
    }

    #[test]
    fn a_walker_feels_for_the_highest_reachable_floor_only_when_moving() {
        let game = Game::new("Ledges")
            .scene(|s: &mut Scene| s.ground(Ground::flat().on(Layer::new("ground"))))
            .test()
            .unwrap();
        let level = game.level3d();
        let mut ground = GroundWork::default();
        let mut parts = BoxParts::new();
        for top in [0.25, 0.125, 0.5] {
            parts.push(NavSolid {
                center: point(vec3(0, top - 1.0, 0)),
                half_edges: Vector3::AXES,
            });
        }
        let boxes = [(Entity(1), parts)];
        ground.settle_boxes(&level, Tick::test(0), &boxes);
        ground.settle_boxes(&level, Tick::test(60), &boxes);
        let at = vec3(-1, 0, 1);
        let feel = |at, gone| floor(&level, &ground::filter(&[None; 4]), &ground, at, gone);
        assert_eq!(feel(at, Vec3::ZERO), None);
        assert_eq!(feel(at, Vec3::X), Some(num(0.25)));
        assert_eq!(feel(at - Vec3::X, Vec3::X), Some(Num::ZERO));
    }
}
