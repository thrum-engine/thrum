//! Slot-indexed tick endpoints and the retained back-to-front world order.

use super::{SpriteAppearanceChange, SpriteRow, SpriteScene};
use crate::resources::columns::SourceTick;
use std::cmp::Ordering;

#[derive(Clone, Copy)]
pub(super) struct OrderedRow {
    pub(super) key: OrderKey,
    centre: [f64; 2],
    radius: f64,
    picture: PictureAllowance,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PictureAllowance {
    None,
    Art,
    Transform,
}

#[derive(Clone, Copy)]
pub(super) struct OrderKey {
    layer: i32,
    sort: f64,
    frame_row: bool,
    /// The row this one is drawn as part of, or itself, and how many attachments below it.
    whole: u128,
    depth: u32,
    identity: u128,
}

impl OrderKey {
    /// The number the row was given: its place in the frame's list, or what it stands for.
    pub(super) const fn identity(self) -> u128 {
        self.identity
    }

    pub(super) fn compare(self, other: Self) -> Ordering {
        self.layer
            .cmp(&other.layer)
            .then_with(|| {
                self.sort
                    .partial_cmp(&other.sort)
                    .expect("finite sprite sort values")
            })
            .then_with(|| self.frame_row.cmp(&other.frame_row))
            .then_with(|| self.whole.cmp(&other.whole))
            .then_with(|| self.depth.cmp(&other.depth))
            .then_with(|| self.identity.cmp(&other.identity))
    }
}

/// The geometric endpoint of a world sprite row.
#[derive(Clone, Copy, Debug)]
pub struct SpritePose {
    /// World position of the authored pivot.
    pub position: [f64; 2],
    /// Counterclockwise rotation about the pivot, in radians.
    pub rotation: f32,
    /// Signed local X and Y scale.
    pub scale: [f32; 2],
}

impl From<SpriteRow> for SpritePose {
    fn from(row: SpriteRow) -> Self {
        Self {
            position: row.position,
            rotation: row.rotation,
            scale: row.scale,
        }
    }
}

// Headroom for GPU subtraction, interpolation and both quad axes.
const POSE_LIMIT: f64 = f32::MAX as f64 / 16.0;

impl SpritePose {
    fn geometry(self, units: f32, size: [u32; 2]) -> Option<([f64; 2], f64)> {
        let half_size =
            [0, 1].map(|axis| f64::from(self.scale[axis] / units) * f64::from(size[axis]) * 0.5);
        let [x, y] = half_size;
        let radius = x.hypot(y);
        (self
            .position
            .into_iter()
            .all(|v| (-POSE_LIMIT..=POSE_LIMIT).contains(&v))
            && radius > 0.0
            && radius <= POSE_LIMIT
            && x != 0.0
            && y != 0.0
            && self.rotation.is_finite())
        .then_some((half_size, radius))
    }

    fn differs_from(self, row: SpriteRow) -> bool {
        self.position.map(f64::to_bits) != row.position.map(f64::to_bits)
            || self.rotation.to_bits() != row.rotation.to_bits()
            || self.scale.map(f32::to_bits) != row.scale.map(f32::to_bits)
    }
}

pub(super) fn describe(
    scene: &SpriteScene,
    row: SpriteRow,
    frame_row: bool,
    identity: u128,
) -> Option<OrderedRow> {
    let (density, size) = geometry_input(scene, row)?;
    let sort = row.sort.unwrap_or(-row.position[1]);
    let ([x, y], radius) = SpritePose::from(row).geometry(density, size)?;
    let [dx, dy] = scene
        .sheets
        .get(row.sheet as usize)
        .map_or([0.0; 2], |sheet| {
            let offset = sheet.pivot_offset(row.frame, size);
            std::array::from_fn(|axis| {
                f64::from(offset[axis]) * f64::from(row.scale[axis] / density)
            })
        });
    let (x, y) = (x + dx, y + dy);
    let (sin, cos) = f64::from(row.rotation).sin_cos();
    let centre = [
        row.position[0] + x * cos + y * sin,
        row.position[1] + x * sin - y * cos,
    ];
    if !sort.is_finite()
        || !valid_colour(row.tint)
        || !valid_colour(row.flash)
        || !(0.0..=1.0).contains(&row.additive)
        || !(0.0..=1.0).contains(&row.unlit)
    {
        return None;
    }
    Some(OrderedRow {
        key: OrderKey {
            layer: row.layer,
            sort,
            frame_row,
            whole: identity,
            depth: 0,
            identity,
        },
        centre,
        radius,
        picture: PictureAllowance::None,
    })
}

pub(super) fn valid_colour(colour: [f32; 4]) -> bool {
    colour[3] <= 1.0
        && colour
            .into_iter()
            .all(|value| (0.0..=crate::shader_constants::MAX_FINITE_HALF).contains(&value))
}

fn geometry_input(scene: &SpriteScene, row: SpriteRow) -> Option<(f32, [u32; 2])> {
    let slot = row.sheet as usize;
    if let Some(sheet) = scene.sheets.get(slot) {
        let rect = sheet.sheet.frames.get(row.frame as usize)?;
        return Some((sheet.sheet.texels_per_unit, rect.size));
    }
    // Keep pending rows and their previous poses. Their real bounds are resolved
    // from the offered publication immediately before recording.
    scene
        .cooked
        .get(slot.checked_sub(scene.first_cooked())?)
        .map(|_| (1.0, [1, 1]))
}

#[derive(Clone, Copy)]
pub(super) struct WorldRow {
    revision: u64,
    generation: u64,
    pub(super) current: SpriteRow,
    pub(super) previous: SpritePose,
    pub(super) ordered: OrderedRow,
    pub(super) moving: bool,
    in_order: bool,
}

impl WorldRow {
    fn bound_picture_appearance(&mut self, extents: [f64; 2]) {
        self.ordered.centre = self.current.position;
        let [x, y] = [0, 1].map(|axis| extents[axis] * f64::from(self.current.scale[axis]).abs());
        self.ordered.radius = x.hypot(y);
    }
}

/// Bounded world sprite writer for one immutable tick publication.
pub struct SpriteSink<'a> {
    world: &'a mut SpriteWorld,
    scene: &'a SpriteScene,
    source: SourceTick,
    picture_extents: [f64; 2],
}

#[derive(Clone, Copy)]
enum PreviousPose {
    Retained,
    Published(Option<SpritePose>),
}

impl SpriteSink<'_> {
    /// Select the scene's optional fragment hook for retained world sprites.
    /// Per-frame paint uses the built-in colour.
    /// No slot or an unknown slot uses the built-in shader.
    pub fn shader(&mut self, slot: Option<usize>) {
        self.world.shader = slot.filter(|i| *i < self.scene.shaders.len());
    }

    /// Begin a patch against the immediately preceding source. A patch must
    /// supply every changed pose pair, insertions, and removals. All other
    /// admitted rows and their picture allowances are retained.
    #[must_use]
    pub fn retain_unchanged(&mut self, baseline: SourceTick) -> bool {
        let adjacent = self.world.source == Some(baseline)
            && self.world.ordered_revision.checked_add(1) == Some(self.world.revision)
            && baseline.epoch == self.source.epoch
            && baseline.timeline == self.source.timeline
            && baseline.tick.checked_add(1) == Some(self.source.tick);
        self.world.patch = adjacent;
        adjacent
    }

    /// Remove a row during a retained patch. A vacant slot is already removed.
    pub fn remove(&mut self, slot: u32) {
        if self.world.patch
            && let Some(row) = self.world.slots.get_mut(slot as usize)
        {
            *row = None;
        }
    }

    /// Map a visible entity's physical slot, slot generation and stable identity.
    /// Invalid, duplicate and out-of-capacity rows are counted and skipped.
    pub fn push(&mut self, slot: u32, generation: u64, identity: u128, row: SpriteRow) {
        self.write(slot, generation, identity, row, PreviousPose::Retained);
    }

    /// Map a row whose tick page also supplies the previous simulation endpoint.
    /// The source must supply that pose only for the same identity and slot
    /// generation on the immediately preceding tick of this timeline. Use
    /// `None` when the row did not exist there. A missing or unusable pose
    /// holds the committed pose, including on a timeline or epoch change.
    pub fn push_pair(
        &mut self,
        slot: u32,
        generation: u64,
        identity: u128,
        row: SpriteRow,
        previous: Option<SpritePose>,
    ) {
        self.write(
            slot,
            generation,
            identity,
            row,
            PreviousPose::Published(previous),
        );
    }

    /// Allow picture-local appearance changes on a row pushed in this extraction.
    /// A slot without an admitted row in this publication is skipped and counted.
    pub fn allow_picture_appearance(&mut self, slot: u32) {
        self.allow_picture(slot, PictureAllowance::Art);
    }

    /// Allow picture-local appearance, scale and offset on a row pushed in this extraction.
    /// The retained order treats the row as near every world row on its layer.
    /// A slot without an admitted row in this publication is skipped and counted.
    pub fn allow_picture_transform(&mut self, slot: u32) {
        self.allow_picture(slot, PictureAllowance::Transform);
    }

    /// Order a row pushed in this extraction as part of another row's drawing. On its layer it
    /// takes the sort value `sort` of that row, whose identity is `whole`, and is drawn over it
    /// and over the parts of it at a smaller `depth`. Parts at one depth keep identity order.
    /// A slot without an admitted row in this publication is skipped and counted.
    pub fn draw_as_part(&mut self, slot: u32, whole: u128, sort: f64, depth: u32) {
        let row = self
            .world
            .slots
            .get_mut(slot as usize)
            .and_then(Option::as_mut)
            .filter(|row| row.revision == self.world.revision && sort.is_finite());
        if let Some(row) = row {
            row.ordered.key = OrderKey {
                sort,
                whole,
                depth,
                ..row.ordered.key
            };
        } else {
            self.world.dropped = self.world.dropped.saturating_add(1);
        }
    }

    fn allow_picture(&mut self, slot: u32, allowance: PictureAllowance) {
        let row = self
            .world
            .slots
            .get_mut(slot as usize)
            .and_then(Option::as_mut)
            .filter(|row| row.revision == self.world.revision);
        if let Some(row) = row {
            if row.ordered.picture != PictureAllowance::Transform {
                row.ordered.picture = allowance;
                if allowance == PictureAllowance::Art {
                    row.bound_picture_appearance(self.picture_extents);
                }
            }
        } else {
            self.world.dropped = self.world.dropped.saturating_add(1);
        }
    }

    fn write(
        &mut self,
        slot: u32,
        generation: u64,
        identity: u128,
        row: SpriteRow,
        pose: PreviousPose,
    ) {
        if !self.try_push(slot, generation, identity, row, pose) {
            self.world.dropped = self.world.dropped.saturating_add(1);
        }
    }

    fn try_push(
        &mut self,
        slot: u32,
        generation: u64,
        identity: u128,
        row: SpriteRow,
        pose: PreviousPose,
    ) -> bool {
        let Some(saved) = self.world.slots.get_mut(slot as usize) else {
            return false;
        };
        if saved.is_some_and(|saved| saved.revision == self.world.revision) {
            return false;
        }
        let Some(ordered) = describe(self.scene, row, false, identity) else {
            if self.world.patch {
                *saved = None;
            }
            return false;
        };
        let same_timeline = self.world.source.filter(|source| {
            source.epoch == self.source.epoch && source.timeline == self.source.timeline
        });
        let old = saved.filter(|old| {
            old.revision >= self.world.full_revision
                && same_timeline.is_some()
                && old.generation == generation
                && old.ordered.key.identity == identity
        });
        // The retained order follows observed identities. The pose pair may
        // come from an adjacent simulation tick the host did not observe.
        let previous = match pose {
            PreviousPose::Retained => old
                .filter(|_| {
                    same_timeline.and_then(|source| source.tick.checked_add(1))
                        == Some(self.source.tick)
                })
                .map(|old| old.current.into()),
            PreviousPose::Published(previous) => previous.filter(|pose| {
                let (density, size) = geometry_input(self.scene, row).expect("admitted sprite row");
                same_timeline.is_some_and(|source| source.tick < self.source.tick)
                    && pose.geometry(density, size).is_some()
            }),
        }
        .unwrap_or_else(|| row.into());
        *saved = Some(WorldRow {
            revision: self.world.revision,
            generation,
            current: row,
            previous,
            ordered,
            moving: previous.differs_from(row),
            // An extracted pose can precede the very first upload, or
            // two source ticks can pass before the next sheet sync.
            in_order: old.is_some()
                && self.world.ordered_revision.checked_add(1) == Some(self.world.revision),
        });
        self.world.visited.push(slot);
        true
    }
}

pub(super) struct SpriteWorld {
    pub(super) shader: Option<usize>,
    source: Option<SourceTick>,
    revision: u64,
    full_revision: u64,
    ordered_revision: u64,
    patch: bool,
    pub(super) slots: Vec<Option<WorldRow>>,
    pub(super) order: Vec<u32>,
    visited: Vec<u32>,
    fresh: Vec<u32>,
    merged: Vec<u32>,
    pub(super) dropped: u32,
}

impl SpriteWorld {
    pub(super) fn new(capacity: u32) -> Self {
        let capacity = capacity as usize;
        Self {
            source: None,
            shader: None,
            revision: 0,
            full_revision: 0,
            ordered_revision: 0,
            patch: false,
            slots: vec![None; capacity],
            order: Vec::with_capacity(capacity),
            visited: Vec::with_capacity(capacity),
            fresh: Vec::with_capacity(capacity),
            merged: Vec::with_capacity(capacity),
            dropped: 0,
        }
    }

    pub(super) fn extract(
        &mut self,
        scene: &SpriteScene,
        source: SourceTick,
        picture_extents: [f64; 2],
        visit: impl FnOnce(&mut SpriteSink<'_>),
    ) {
        self.shader = None;
        self.dropped = 0;
        self.patch = false;
        self.revision += 1;
        self.visited.clear();
        visit(&mut SpriteSink {
            world: self,
            scene,
            source,
            picture_extents,
        });
        if !self.patch {
            self.full_revision = self.revision;
        }
        self.visited.sort_unstable();
        self.source = Some(source);
    }

    pub(super) fn clear_history(&mut self) {
        self.source = None;
        self.slots.fill(None);
        self.order.clear();
    }

    pub(super) fn source(&self) -> Option<SourceTick> {
        self.source
    }

    pub(super) fn is_live(&self, row: &WorldRow) -> bool {
        row.revision >= self.full_revision
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn patch_slots(&self, from: u64) -> Option<&[u32]> {
        (self.patch && from.checked_add(1) == Some(self.revision)).then_some(&self.visited)
    }

    pub(super) fn row(&self, slot: u32) -> &WorldRow {
        self.slots[slot as usize]
            .as_ref()
            .expect("only extracted slots enter the order")
    }

    pub(super) fn live_row(&self, slot: u32) -> Option<&WorldRow> {
        self.slots
            .get(slot as usize)?
            .as_ref()
            .filter(|row| self.is_live(row))
    }

    pub(super) fn appearance_target(&self, change: &SpriteAppearanceChange) -> Option<&WorldRow> {
        self.live_row(change.slot).filter(|row| {
            row.ordered.picture != PictureAllowance::None
                && row.generation == change.generation
                && row.ordered.key.identity == change.identity
                && (row.ordered.picture == PictureAllowance::Transform
                    || (change.pose.is_none()
                        && change.scale_multiplier.is_none()
                        && change.pivot_offset.is_none()))
        })
    }

    pub(super) fn refresh_bounds(
        &mut self,
        scene: &SpriteScene,
        same_tick: bool,
        sheets_changed: bool,
        picture_extents: [f64; 2],
        resolve: impl Fn(SpriteRow) -> Option<super::pass::FrameInput>,
    ) {
        let full = self.full_revision;
        let refresh = |row: &mut WorldRow| {
            row.in_order |= same_tick;
            match row.ordered.picture {
                PictureAllowance::Art => {
                    row.bound_picture_appearance(picture_extents);
                    return;
                }
                PictureAllowance::Transform => return,
                PictureAllowance::None => {}
            }
            if (row.current.sheet as usize) < scene.sheets.len() {
                return;
            }
            row.ordered.centre = row.current.position;
            row.ordered.radius = 0.0;
            let Some(input) = resolve(row.current) else {
                return;
            };
            let Some(([x, y], radius)) =
                SpritePose::from(row.current).geometry(input.density, input.size)
            else {
                return;
            };
            let [dx, dy] = [0, 1].map(|axis| {
                f64::from(input.offset[axis]) * f64::from(row.current.scale[axis] / input.density)
            });
            let (sin, cos) = f64::from(row.current.rotation).sin_cos();
            row.ordered.centre[0] += (x + dx) * cos + (y + dy) * sin;
            row.ordered.centre[1] += (x + dx) * sin - (y + dy) * cos;
            row.ordered.radius = radius;
        };
        if sheets_changed {
            for row in self
                .slots
                .iter_mut()
                .flatten()
                .filter(|row| row.revision >= full)
            {
                refresh(row);
            }
        } else {
            for &slot in &self.visited {
                refresh(
                    self.slots[slot as usize]
                        .as_mut()
                        .expect("visited sprite row"),
                );
            }
        }
    }

    pub(super) fn order_tick(&mut self, band: f64) {
        self.ordered_revision = self.revision;
        let row = |slot: u32| self.slots[slot as usize].expect("slot was extracted");
        let compare =
            |left: &u32, right: &u32| row(*left).ordered.key.compare(row(*right).ordered.key);
        if band == 0.0 && !self.patch {
            self.order.clear();
            self.order.extend_from_slice(&self.visited);
            self.order.sort_unstable_by(compare);
            return;
        }

        let full = self.full_revision;
        let revision = self.revision;
        self.order.retain(|slot| {
            self.slots[*slot as usize].is_some_and(|row| {
                row.revision >= full && (row.revision < revision || row.in_order)
            })
        });

        settle_order(&mut self.order, &mut self.merged, band, |slot| {
            row(slot).ordered
        });

        self.fresh.clear();
        self.fresh.extend(
            self.visited
                .iter()
                .copied()
                .filter(|slot| !row(*slot).in_order),
        );
        if !self.fresh.is_empty() {
            self.fresh.sort_unstable_by(compare);
            self.merged.clear();
            merge_order(&self.order, &self.fresh, &mut self.merged, compare);
            std::mem::swap(&mut self.order, &mut self.merged);
        }
    }
}

/// Keep short moves local. Exact order is transitive, so after one swap
/// per retained row a sort can finish the job. A band has pairwise memory
/// and must settle each crossing, however many there are.
fn settle_order(
    order: &mut Vec<u32>,
    scratch: &mut Vec<u32>,
    band: f64,
    mut row: impl FnMut(u32) -> OrderedRow,
) {
    let mut swaps = 0;
    let mut index = 1;
    while index < order.len() {
        let left = row(order[index - 1]);
        let right = row(order[index]);
        if !exchanges(left, right, band) {
            index += 1;
            continue;
        }
        order.swap(index - 1, index);
        index = (index - 1).max(1);
        if band == 0.0 {
            swaps += 1;
            if swaps == order.len() {
                // Sort the ranks to keep ties in their prior order. No allocation:
                // the fresh-row merge needs this scratch only after we settle.
                scratch.clear();
                scratch.extend(0..u32::try_from(order.len()).expect("bounded sprite slots"));
                scratch.sort_unstable_by(|&a, &b| {
                    let left = row(order[a as usize]);
                    let right = row(order[b as usize]);
                    left.key.compare(right.key).then(a.cmp(&b))
                });
                for rank in &mut *scratch {
                    *rank = order[*rank as usize];
                }
                std::mem::swap(order, scratch);
                return;
            }
        }
    }
}

fn exchanges(left: OrderedRow, right: OrderedRow, band: f64) -> bool {
    if left.key.compare(right.key) != Ordering::Greater {
        return false;
    }
    if band == 0.0 || left.key.layer != right.key.layer || left.key.sort - right.key.sort > band {
        return true;
    }
    if left.picture == PictureAllowance::Transform || right.picture == PictureAllowance::Transform {
        return false;
    }
    let reach = left.radius + right.radius + 2.0 * band;
    let dx = left.centre[0] - right.centre[0];
    let dy = left.centre[1] - right.centre[1];
    dx * dx + dy * dy > reach * reach
}

// The retained order can have local inversions within the band. A sorted
// addition belongs at the first crossing of its exact key in that list.
pub(super) fn merge_order(
    kept: &[u32],
    mut additions: &[u32],
    out: &mut Vec<u32>,
    compare: impl Fn(&u32, &u32) -> Ordering,
) {
    for slot in kept {
        let mut take = 0;
        while take < additions.len() && compare(&additions[take], slot) == Ordering::Less {
            take += 1;
        }
        out.extend_from_slice(&additions[..take]);
        additions = &additions[take..];
        out.push(*slot);
    }
    out.extend_from_slice(additions);
}

#[test]
fn an_unordered_cooked_pose_survives_the_first_upload() {
    let mut scene = SpriteScene::empty(0);
    scene.add_cooked_sheet("hero").unwrap();
    scene.world_capacity = 4;
    scene.order_band = 1.0;
    let mut world = SpriteWorld::new(4);
    let at = |tick| SourceTick {
        epoch: 3,
        timeline: 1,
        tick,
    };
    let draw = |sink: &mut SpriteSink<'_>, slot: u32, x: f64| {
        sink.push(
            slot,
            2,
            u128::from(slot) + 1,
            SpriteRow::new(0, [x, f64::from(slot) * 2.0]),
        );
    };
    for tick in 1..=6 {
        world.extract(&scene, at(tick), [1.0; 2], |sink| {
            assert_eq!(
                sink.retain_unchanged(at(tick - 1)),
                matches!(tick, 3 | 4 | 6)
            );
            draw(sink, 1, if tick == 1 { 1.0 } else { 2.0 });
            if tick >= 4 || tick == 1 {
                draw(sink, 2, 1.0);
            }
        });
        if tick == 1 || tick == 4 {
            continue;
        }
        world.refresh_bounds(&scene, false, true, [1.0; 2], |_| None);
        world.order_tick(scene.order_band);
        assert_eq!(
            world.order,
            if tick < 4 { vec![1] } else { vec![2, 1] },
            "tick {tick}"
        );
        if tick == 2 {
            assert!(world.row(1).moving);
        }
        world.refresh_bounds(&scene, true, true, [1.0; 2], |_| None);
        world.order_tick(scene.order_band);
        assert_eq!(world.order.len(), if tick < 4 { 1 } else { 2 });
    }
}

#[test]
fn reverse_patch_bounds_the_order_work() {
    let count = 4096_u32;
    let mut scene = SpriteScene::empty(0);
    scene.add_cooked_sheet("crowd").unwrap();
    let mut order: Vec<_> = (0..count).collect();
    let mut reads = 0_usize;
    let rows: Vec<_> = (0..count)
        .map(|slot| {
            describe(
                &scene,
                SpriteRow::new(0, [0.0, f64::from(slot)]),
                false,
                u128::from(slot),
            )
            .unwrap()
        })
        .collect();
    settle_order(
        &mut order,
        &mut Vec::with_capacity(count as usize),
        0.0,
        |slot| {
            reads += 1;
            rows[slot as usize]
        },
    );
    assert!(order.iter().copied().eq((0..count).rev()));
    assert!(reads <= count as usize * 128, "{reads} row reads");
}

#[test]
fn a_large_exact_patch_keeps_ties_and_admits_new_parts_after_the_old_ones() {
    let mut scene = SpriteScene::empty(0);
    scene.add_cooked_sheet("crowd").unwrap();
    let mut world = SpriteWorld::new(18);
    let at = |tick| SourceTick {
        epoch: 1,
        timeline: 3,
        tick,
    };
    let draw = |sink: &mut SpriteSink<'_>, slot: u32, sort: f64| {
        let mut row = SpriteRow::new(0, [0.0; 2]);
        row.sort = Some(sort);
        sink.push(slot, 1, u128::from(slot / 2), row);
    };
    world.extract(&scene, at(1), [1.0; 2], |sink| {
        for slot in 0..16 {
            draw(sink, slot, -f64::from(slot));
        }
    });
    world.order_tick(0.0);
    world.extract(&scene, at(2), [1.0; 2], |sink| {
        assert!(sink.retain_unchanged(at(1)));
        for slot in (0..16).filter(|&slot| slot != 6) {
            draw(sink, slot, f64::from(slot / 2));
        }
        sink.remove(6);
        draw(sink, 16, 3.5);
        sink.push(17, 1, 4, SpriteRow::new(0, [0.0; 2]));
        sink.draw_as_part(17, 4, 4.0, 1);
    });
    world.order_tick(0.0);
    assert_eq!(
        world.order,
        [1, 0, 3, 2, 5, 4, 7, 16, 9, 8, 17, 11, 10, 13, 12, 15, 14]
    );
}
