//! Registry-selected immutable page columns. Type erasure is resolved once per
//! column operation; selected slot loops use direct typed indexing and equality.

use std::mem::size_of;

use crate::{Handle, StableId, WorldEpoch};

use super::{
    column_world::{ColumnWorld, WorldUndo},
    component::ComponentKey,
    dense_directory::DenseDirectory,
    live_words::LiveWords,
    runtime::{access::RuleColumn, dispatch::Executor},
    schedule::ComponentRegistry,
    snapshot::{SnapshotId, StructuralChange, TimelineId},
    snapshot_ring::{DirtyPage, WordIndex, word_slots},
};

pub(super) mod column;
pub(super) mod index;
use column::{
    ChangedColumn, ErasedPublicationColumn, PublicationColumn, WarmColumnCapture, row_of,
};

struct SelectedColumn {
    key: ComponentKey,
    component: usize,
    values: Box<dyn ErasedPublicationColumn>,
}

/// Registry-selected page storage. Construction and initial capture are cold;
/// refresh and diff reuse fixed-capacity storage. Snapshot callbacks for values
/// with nested allocations remain responsible for their own copying costs.
struct PublicationColumns {
    selected: Vec<SelectedColumn>,
    directory: Option<DenseDirectory>,
    capacity: usize,
}

impl PublicationColumns {
    /// Allocate every selected component's page storage during runtime setup.
    fn new(registry: &ComponentRegistry, capacity: usize) -> Self {
        Self {
            selected: registry
                .entries
                .iter()
                .enumerate()
                .filter_map(|(component, entry)| {
                    entry.publication.as_ref().map(|factory| SelectedColumn {
                        key: entry.key,
                        component,
                        values: factory(capacity),
                    })
                })
                .collect(),
            directory: registry
                .activity_partition
                .map(|_| DenseDirectory::new(capacity)),
            capacity,
        }
    }

    /// Resolve a selected type once before reading a page's slot loop.
    fn column<T: 'static>(&self) -> Option<&PublicationColumn<T>> {
        self.selected
            .iter()
            .find(|column| column.key == ComponentKey::of::<T>())?
            .values
            .as_any()
            .downcast_ref()
    }

    pub(super) fn capture(&mut self, world: &ColumnWorld) {
        match (&mut self.directory, world.directory()) {
            (Some(directory), Some(source)) => directory.clone_from(source),
            (None, None) => {}
            _ => panic!("publication activity partition schema"),
        }
        for column in &mut self.selected {
            column
                .values
                .capture(world.source(column.component), self.directory.as_ref());
        }
    }

    fn reconcile_layout(&mut self, world: &ColumnWorld, slots: impl Iterator<Item = u32>) {
        // Only current rows move. Final-tick preimages rebuild the adjacent pair
        // after this page's independent directory has reached current membership.
        self.clear_previous_overrides();
        let Some(directory) = &mut self.directory else {
            return;
        };
        for slot in slots {
            if let Some(swap) = directory.transition(slot as usize, world.active_at_slot(slot)) {
                for column in &mut self.selected {
                    column.values.swap_rows(swap.row, swap.boundary_row);
                }
            }
        }
    }

    /// Refresh one typed component from component/structural dirty bitsets.
    /// Both bitsets end at this page's last dirty word. Omitted words are zero.
    pub(super) fn refresh_component_words(
        &mut self,
        world: &ColumnWorld,
        key: ComponentKey,
        component_words: &[u64],
        structural_words: &[u64],
    ) {
        assert!(
            component_words.len() <= self.capacity.div_ceil(64),
            "component dirty capacity"
        );
        assert_eq!(
            structural_words.len(),
            component_words.len(),
            "structural dirty capacity"
        );
        if let Some(column) = self.selected.iter_mut().find(|column| column.key == key) {
            column.values.refresh_words(
                world.source(column.component),
                component_words,
                structural_words,
                self.directory.as_ref(),
            );
        }
    }

    /// Reset stale temporal entries from the refreshed current endpoint. This
    /// union also includes entries whose preceding pair had a different prior
    /// value, so a stopped component does not retain an old interpolation pose.
    pub(super) fn reset_previous(&mut self, slots: &[u32]) {
        for column in &mut self.selected {
            column.values.reset_previous(slots, self.directory.as_ref());
        }
    }

    pub(super) fn clear_previous_overrides(&mut self) {
        for column in &mut self.selected {
            column.values.clear_previous_overrides();
        }
    }

    /// Apply final-tick first-write preimages after resetting temporal entries.
    /// Scratch is one fixed-capacity slot bitset, reused for every component.
    pub(super) fn apply_previous(&mut self, undo: &WorldUndo, seen_words: &mut [u64]) {
        assert!(
            seen_words.len() >= self.capacity.div_ceil(64),
            "publication scratch capacity"
        );
        for column in &mut self.selected {
            column.values.apply_previous(
                undo.preimages(column.component),
                seen_words,
                self.directory.as_ref(),
            );
        }
    }

    /// Inline and nested component storage retained by this page.
    fn reserved_bytes(&self) -> usize {
        size_of::<Self>()
            + self
                .directory
                .as_ref()
                .map_or(0, DenseDirectory::reserved_bytes)
            + self.selected.capacity() * size_of::<SelectedColumn>()
            + self
                .selected
                .iter()
                .map(|column| column.values.reserved_bytes())
                .sum::<usize>()
    }
}

fn same_layout(left: Option<&DenseDirectory>, right: Option<&DenseDirectory>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.shares_layout(right),
        (None, None) => true,
        _ => false,
    }
}

/// Exact endpoint and temporal-pair changes against the last published page.
/// A component that returned to its published value is absent from its list.
#[derive(Clone)]
pub struct PublicationChanges {
    columns: Vec<ChangedColumn>,
    structural: Vec<u32>,
}

impl PublicationChanges {
    /// Bind one component's endpoint differences before iterating its slots.
    pub fn component<T: 'static>(&self) -> &[u32] {
        self.columns
            .iter()
            .find_map(|column| {
                (column.key == ComponentKey::of::<T>()).then_some(column.slots.as_slice())
            })
            .unwrap_or(&[])
    }

    /// Bind temporal pair differences, including a stopped previous value.
    pub fn temporal<T: 'static>(&self) -> &[u32] {
        self.columns
            .iter()
            .find_map(|column| {
                (column.key == ComponentKey::of::<T>()).then_some(column.temporal.as_slice())
            })
            .unwrap_or(&[])
    }

    /// Slots with a net identity or generation transition.
    pub fn structural(&self) -> &[u32] {
        &self.structural
    }

    fn clear(&mut self) {
        self.structural.clear();
        for column in &mut self.columns {
            column.slots.clear();
            column.temporal.clear();
            #[cfg(debug_assertions)]
            {
                column.words_scanned = 0;
            }
        }
    }
}

/// A light-weight identity for a cache built from one publication. This does
/// not lease the page. Unrelated worlds can have identical epochs, tick and
/// timeline numbers, so the lineage is part of every comparison.
#[derive(Clone, Debug)]
pub struct PublicationStamp {
    lineage: std::sync::Arc<()>,
    at: (SnapshotId, TimelineId),
}

impl PublicationStamp {
    /// This is the endpoint the cache already contains.
    pub fn matches(&self, page: &PublicationPage) -> bool {
        self.at == (page.id, page.timeline) && std::sync::Arc::ptr_eq(&self.lineage, &page.lineage)
    }

    /// The page's outbound changes start at exactly the retained endpoint.
    pub fn precedes(&self, page: &PublicationPage) -> bool {
        page.source_endpoint == Some(self.at)
            && std::sync::Arc::ptr_eq(&self.lineage, &page.lineage)
    }
}

/// One immutable engine-owned committed endpoint and its adjacent temporal data.
/// Game types remain in registry-selected columns; page layout and lifecycle
/// differences belong to the engine.
pub struct PublicationPage {
    lineage: std::sync::Arc<()>,
    columns: PublicationColumns,
    id: SnapshotId,
    timeline: TimelineId,
    previous_id: Option<SnapshotId>,
    ids: Vec<Option<StableId>>,
    generations: Vec<u64>,
    live_words: LiveWords,
    pair_valid: Vec<u64>,
    identities: Vec<u64>,
    scratch_words: Vec<u64>,
    work: WordIndex,
    candidates: Vec<u32>,
    // Columns run one at a time. Only the parallel row chunks need to
    // assemble their results into per-word masks before ordering the slots.
    #[cfg(not(target_arch = "wasm32"))]
    endpoint: Vec<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    pair: Vec<u64>,
    dirty: PublicationChanges,
    events: Vec<StructuralChange>,
    live: usize,
    initialized: bool,
    baseline: bool,
    patch_source: Option<(SnapshotId, TimelineId)>,
    source_endpoint: Option<(SnapshotId, TimelineId)>,
    parallel_columns: usize,
    #[cfg(debug_assertions)]
    columns_resolved: std::sync::atomic::AtomicU64,
}

/// Capture inputs are engine-owned dirty unions and final-tick undo data.
/// A missing final undo explicitly disables adjacent temporal sampling.
#[derive(Clone, Copy)]
pub(super) struct PublicationCapture<'a> {
    pub(super) cold: bool,
    pub(super) page_dirty: DirtyPage<'a>,
    pub(super) outbound_dirty: DirtyPage<'a>,
    pub(super) source: Option<&'a PublicationPage>,
    pub(super) tick: u64,
    pub(super) timeline: TimelineId,
    pub(super) final_undo: Option<&'a WorldUndo>,
    pub(super) final_events: &'a [StructuralChange],
    /// Split the warm row loop across the world's crew.
    pub(super) executor: Executor,
}

/// A type resolved once for the lifetime of a particular immutable page.
/// Both components of a temporal pair use the page's own dense row mapping.
#[derive(Clone, Copy)]
pub struct PublishedColumn<'a, T> {
    page: &'a PublicationPage,
    column: Option<&'a PublicationColumn<T>>,
}

impl<'a, T: 'static> PublishedColumn<'a, T> {
    /// Whether this type has a column on this page. Readers can skip even
    /// the live-slot walk when the game never registered the component.
    pub fn is_selected(&self) -> bool {
        self.column.is_some()
    }

    /// Visit present values in live slot order and return how many rows were examined.
    /// An unselected type costs no row walk. The page supplies the row, so no handle or
    /// directory lookup is repeated for each selected value.
    pub fn visit(&self, mut visit: impl FnMut(Handle, StableId, &'a T)) -> usize {
        let Some(column) = self.column else {
            return 0;
        };
        let mut rows = 0;
        self.page.visit_rows(|handle, id, row| {
            rows += 1;
            if let Some(value) = column.row(row) {
                visit(handle, id, value);
            }
        });
        rows
    }

    fn row(&self, handle: Handle) -> Option<usize> {
        (self.page.handle(handle.slot) == Some(handle))
            .then(|| row_of(self.page.columns.directory.as_ref(), handle.slot as usize))
    }
    /// Current value, checking this page's epoch, slot and generation.
    pub fn current(&self, handle: Handle) -> Option<&'a T> {
        self.column?.row(self.row(handle)?)
    }
    /// Previous value of this same life, if the page has an adjacent pair.
    pub fn previous(&self, handle: Handle) -> Option<&'a T> {
        if !self.page.pair_valid(handle.slot) {
            return None;
        }
        self.column?.previous_at(self.row(handle)?)
    }
}

impl PublicationPage {
    /// Keep a cache identity without holding this page out of its ring.
    pub fn stamp(&self) -> PublicationStamp {
        PublicationStamp {
            lineage: std::sync::Arc::clone(&self.lineage),
            at: (self.id, self.timeline),
        }
    }

    /// Allocate all page and scratch storage before the world begins ticking.
    pub fn new(registry: &ComponentRegistry, epoch: WorldEpoch, capacity: usize) -> Self {
        let columns = PublicationColumns::new(registry, capacity);
        let dirty = PublicationChanges {
            columns: columns
                .selected
                .iter()
                .map(|column| ChangedColumn {
                    key: column.key,
                    #[cfg(debug_assertions)]
                    words_scanned: 0,
                    slots: Vec::with_capacity(capacity),
                    temporal: Vec::with_capacity(if column.values.is_temporal() {
                        capacity
                    } else {
                        0
                    }),
                })
                .collect(),
            structural: Vec::with_capacity(capacity),
        };
        let words = capacity.div_ceil(64);
        Self {
            lineage: std::sync::Arc::new(()),
            columns,
            #[cfg(not(target_arch = "wasm32"))]
            endpoint: vec![0; words],
            #[cfg(not(target_arch = "wasm32"))]
            pair: vec![0; words],
            dirty,
            id: SnapshotId { epoch, tick: 0 },
            timeline: TimelineId::FIRST,
            previous_id: None,
            ids: vec![None; capacity],
            generations: vec![0; capacity],
            live_words: LiveWords::new(capacity),
            pair_valid: vec![0; words],
            identities: vec![0; words],
            scratch_words: vec![0; words],
            work: WordIndex::new(words),
            candidates: Vec::with_capacity(capacity),
            events: Vec::with_capacity(capacity.saturating_mul(2)),
            live: 0,
            initialized: false,
            baseline: false,
            patch_source: None,
            source_endpoint: None,
            parallel_columns: 0,
            #[cfg(debug_assertions)]
            columns_resolved: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// Committed world generation and tick.
    pub fn id(&self) -> SnapshotId {
        self.id
    }
    /// Replay branch generation.
    pub fn timeline(&self) -> u64 {
        self.timeline.number()
    }
    /// Previous adjacent tick, absent when its preimages were unavailable.
    pub fn previous_id(&self) -> Option<SnapshotId> {
        self.previous_id
    }
    /// Whether this page starts a complete membership stream.
    pub fn is_baseline(&self) -> bool {
        self.baseline
    }
    /// Old branch endpoint updated by this inverse patch, when applicable.
    pub fn patch_source(&self) -> Option<(SnapshotId, u64)> {
        self.patch_source.map(|(id, branch)| (id, branch.number()))
    }
    /// Last published endpoint used to derive this page's exact differences.
    pub fn source_endpoint(&self) -> Option<(SnapshotId, u64)> {
        self.source_endpoint
            .map(|(id, branch)| (id, branch.number()))
    }
    /// Number of live entities.
    pub fn len(&self) -> usize {
        self.live
    }
    /// Whether no entities are live.
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
    /// Fixed physical slot capacity.
    pub fn slot_capacity(&self) -> usize {
        self.ids.len()
    }
    /// Stable identity at one live physical slot.
    pub fn stable_id(&self, slot: u32) -> Option<StableId> {
        self.ids.get(slot as usize).copied().flatten()
    }
    /// Checked handle at one live physical slot.
    pub fn handle(&self, slot: u32) -> Option<Handle> {
        self.stable_id(slot).map(|_| Handle {
            epoch: self.id.epoch,
            slot,
            generation: self.generations[slot as usize],
        })
    }
    fn column<T: 'static>(&self) -> Option<&PublicationColumn<T>> {
        #[cfg(debug_assertions)]
        self.columns_resolved
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.columns.column()
    }

    /// Diagnostic work since this page was captured, across all of its readers.
    #[cfg(debug_assertions)]
    pub fn columns_resolved(&self) -> usize {
        usize::try_from(
            self.columns_resolved
                .load(std::sync::atomic::Ordering::Relaxed),
        )
        .unwrap_or(usize::MAX)
    }

    /// Bind an inert, typed address for a scoped read-only projection.
    /// Rows supplied by `visit_rows` may be read while this page stays borrowed.
    pub fn projection_column<T: 'static>(&self) -> Option<RuleColumn<T>> {
        Some(RuleColumn::published(self.column::<T>()?.projection()))
    }
    /// Bind an immutable column for repeated checked reads of a page.
    /// A component excluded from publication reads as absent for every row.
    pub fn bind<T: 'static>(&self) -> PublishedColumn<'_, T> {
        PublishedColumn {
            page: self,
            column: self.column(),
        }
    }
    /// Component read guarded by this page's epoch and slot generation.
    pub fn component<T: 'static>(&self, handle: Handle) -> Option<&T> {
        self.bind::<T>().current(handle)
    }
    /// Previous component only when the same entity existed in the adjacent tick.
    pub fn previous_component<T: 'static>(&self, handle: Handle) -> Option<&T> {
        self.bind::<T>().previous(handle)
    }
    /// Whether temporal sampling preserves this slot's entity identity.
    pub fn pair_valid(&self, slot: u32) -> bool {
        self.previous_id.is_some()
            && self
                .pair_valid
                .get(slot as usize / 64)
                .is_some_and(|word| word & (1 << (slot % 64)) != 0)
    }
    /// Net component and identity changes against the last publication.
    pub fn dirty(&self) -> &PublicationChanges {
        &self.dirty
    }
    /// Net lifecycle transitions in slot order, Despawn before Spawn on reuse.
    pub fn structural_events(&self) -> &[StructuralChange] {
        &self.events
    }
    /// Diagnostic, not page content: how many selected columns this page's
    /// warm capture ran on the world's crew. Zero for cold, serial or browser
    /// captures.
    pub fn parallel_capture_columns(&self) -> usize {
        self.parallel_columns
    }
    /// Visit live identities in physical slot order without an ID lookup.
    ///
    /// # Panics
    ///
    /// Panics only if runtime setup violated the u32 slot address bound.
    pub fn visit(&self, mut visit: impl FnMut(Handle, StableId)) {
        self.visit_rows(|handle, id, _| visit(handle, id));
    }

    /// Visit two selected game components while binding their typed columns
    /// once. Missing columns or absent values are reported as `None` for each
    /// live identity; the game decides which components it requires.
    ///
    /// # Panics
    ///
    /// Panics only if runtime setup violated the u32 slot address bound.
    pub fn visit2<T: 'static, U: 'static>(
        &self,
        mut visit: impl FnMut(Handle, StableId, Option<&T>, Option<&U>),
    ) {
        let first = self.column::<T>();
        let second = self.column::<U>();
        self.visit_rows(|handle, id, row| {
            visit(
                handle,
                id,
                first.and_then(|column| column.row(row)),
                second.and_then(|column| column.row(row)),
            );
        });
    }

    /// Visit each live handle, stable identity, and corresponding physical row.
    ///
    /// # Panics
    ///
    /// Panics only if runtime setup violated the u32 slot address bound.
    pub fn visit_rows(&self, mut visit: impl FnMut(Handle, StableId, usize)) {
        for slot in self.live_words.slots() {
            let slot = u32::try_from(slot).expect("validated capacity");
            let index = slot as usize;
            let handle = Handle {
                epoch: self.id.epoch,
                slot,
                generation: self.generations[index],
            };
            let id = self.ids[index].expect("a live slot's identity");
            visit(handle, id, row_of(self.columns.directory.as_ref(), index));
        }
    }

    fn refresh_identity(&mut self, world: &ColumnWorld, slot: u32) {
        let index = slot as usize;
        let live = world.live_at_slot(slot);
        match (self.ids[index].is_some(), live.is_some()) {
            (true, false) => self.live -= 1,
            (false, true) => self.live += 1,
            _ => {}
        }
        self.ids[index] = live.map(|(_, id)| id);
        if let Some((handle, _)) = live {
            self.generations[index] = handle.generation;
        }
        self.live_words.set(index, live.is_some());
    }

    fn lifecycle(&mut self, slot: u32, before: Option<(StableId, Handle)>) {
        let after = self
            .handle(slot)
            .map(|handle| (self.ids[slot as usize].expect("live identity"), handle));
        if before == after {
            return;
        }
        self.identities[slot as usize / 64] |= 1 << (slot % 64);
        self.dirty.structural.push(slot);
        if let Some((_, handle)) = before {
            self.events.push(StructuralChange::Despawn(handle));
        }
        if let Some((_, handle)) = after {
            self.events.push(StructuralChange::Spawn(handle));
        }
    }

    pub(super) fn capture(&mut self, world: &ColumnWorld, capture: PublicationCapture<'_>) {
        assert_eq!(world.capacity(), self.ids.len(), "publication capacity");
        assert_eq!(world.epoch(), self.id.epoch, "publication epoch");
        let PublicationCapture {
            cold,
            page_dirty,
            outbound_dirty,
            source,
            tick,
            timeline,
            final_undo,
            final_events,
            executor: _,
        } = capture;
        if cold {
            self.columns.capture(world);
            for slot in 0..self.ids.len() {
                self.refresh_identity(world, u32::try_from(slot).expect("validated capacity"));
            }
            self.pair_valid.copy_from_slice(self.live_words.full());
        } else {
            if let Some(component) = world.activity_component() {
                self.columns
                    .reconcile_layout(world, page_dirty.component_slots(component));
            }
            // Restore the pair bits suppressed for the last capture of this page.
            // Every other identity still agrees with live membership until refresh.
            for &slot in &self.candidates {
                let word = slot as usize / 64;
                self.pair_valid[word] = self.live_words.full()[word];
            }
            for slot in page_dirty.structural_slots() {
                self.refresh_identity(world, slot);
                let word = slot as usize / 64;
                self.pair_valid[word] = self.live_words.full()[word];
            }
        }
        self.previous_id = final_undo
            .and_then(|_| tick.checked_sub(1))
            .map(|tick| SnapshotId {
                epoch: self.id.epoch,
                tick,
            });
        self.candidates.clear();
        for event in final_events {
            let slot = match event {
                StructuralChange::Spawn(handle) | StructuralChange::Despawn(handle) => handle.slot,
            };
            let word = slot as usize / 64;
            self.pair_valid[word] &= !(1 << (slot % 64));
            self.work.mark(word);
            self.scratch_words[word] |= 1 << (slot % 64);
        }
        self.work.order();
        for word in self.work.indices() {
            self.candidates.extend(word_slots(
                word,
                std::mem::take(&mut self.scratch_words[word]),
            ));
        }
        self.work.clear();
        self.id.tick = tick;
        self.timeline = timeline;
        self.baseline = source.is_none();
        if let Some(prior) = source {
            self.lineage.clone_from(&prior.lineage);
        }
        self.source_endpoint = source.map(|source| (source.id, source.timeline));
        self.patch_source = self
            .source_endpoint
            .filter(|(_, source_timeline)| *source_timeline != timeline);
        for &slot in &self.dirty.structural {
            self.identities[slot as usize / 64] = 0;
        }
        self.dirty.clear();
        self.events.clear();
        self.parallel_columns = 0;
        #[cfg(debug_assertions)]
        self.columns_resolved
            .store(0, std::sync::atomic::Ordering::Relaxed);
        if let Some(source) = source {
            for slot in outbound_dirty.structural_slots() {
                let before = source.handle(slot).map(|handle| {
                    (
                        source.ids[slot as usize].expect("source live identity"),
                        handle,
                    )
                });
                self.lifecycle(slot, before);
            }
        } else {
            for slot in 0..self.ids.len() {
                if self.ids[slot].is_some() {
                    self.lifecycle(u32::try_from(slot).expect("validated capacity"), None);
                }
            }
        }
        if let Some(source) = source {
            self.compare_source(world, source, capture);
        } else {
            if !cold {
                for index in 0..self.columns.selected.len() {
                    let column = &self.columns.selected[index];
                    self.columns.refresh_component_words(
                        world,
                        column.key,
                        page_dirty.component_words(column.component),
                        page_dirty.structural_words(),
                    );
                }
            }
            self.columns.clear_previous_overrides();
            if let Some(undo) = final_undo {
                self.columns.apply_previous(undo, &mut self.scratch_words);
            }
            self.columns.reset_previous(&self.candidates);
            // The first endpoint reports every present value, in logical
            // order even when the dense directory uses a different row order.
            for (column, changed) in self.columns.selected.iter().zip(&mut self.dirty.columns) {
                column.values.mark_present(
                    &mut self.scratch_words,
                    &mut self.work,
                    self.columns.directory.as_ref(),
                );
                self.work.order();
                for word in self.work.indices() {
                    let bits = std::mem::take(&mut self.scratch_words[word]);
                    changed.slots.extend(word_slots(word, bits));
                }
                self.work.clear();
                if column.values.is_temporal() {
                    changed.temporal.extend_from_slice(&changed.slots);
                }
            }
        }
        self.initialized = true;
    }

    fn compare_source(
        &mut self,
        world: &ColumnWorld,
        source: &Self,
        capture: PublicationCapture<'_>,
    ) {
        let page_matches_world = same_layout(self.columns.directory.as_ref(), world.directory());
        let page_matches_source = same_layout(
            self.columns.directory.as_ref(),
            source.columns.directory.as_ref(),
        );
        let outbound = capture.outbound_dirty;
        for (index, column) in self.columns.selected.iter_mut().enumerate() {
            let baseline = &source.columns.selected[index];
            assert_eq!(column.key, baseline.key, "publication schema");
            // A cold payload already copied all current rows. Its endpoint
            // differences still depend only on outbound changes and priors.
            let (page_words, page_structural, executor) = if capture.cold {
                (&[][..], &[][..], Executor::serial())
            } else {
                let page = capture.page_dirty;
                page.include_component(column.component, &mut self.work);
                (
                    page.component_words(column.component),
                    page.structural_words(),
                    capture.executor,
                )
            };
            outbound.include_component(column.component, &mut self.work);
            self.parallel_columns += usize::from(
                column.values.capture_warm(WarmColumnCapture {
                    world: world.source(column.component),
                    source: baseline.values.as_ref(),
                    directory: self.columns.directory.as_ref(),
                    source_directory: source.columns.directory.as_ref(),
                    page_matches_world,
                    page_matches_source,
                    page_words,
                    page_structural,
                    outbound_words: outbound.component_words(column.component),
                    outbound_structural: outbound.structural_words(),
                    identities: &self.identities,
                    pair_valid: &self.pair_valid,
                    final_undo: capture
                        .final_undo
                        .map(|undo| undo.preimages(column.component)),
                    scratch: &mut self.scratch_words,
                    work: &mut self.work,
                    #[cfg(not(target_arch = "wasm32"))]
                    endpoint: &mut self.endpoint,
                    #[cfg(not(target_arch = "wasm32"))]
                    pair: &mut self.pair,
                    changed: &mut self.dirty.columns[index],
                    executor,
                }),
            );
            self.work.clear();
        }
    }

    /// Page storage and reusable scratch retained by the runtime.
    pub fn reserved_bytes(&self) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        let column_words = (self.endpoint.capacity() + self.pair.capacity()) * size_of::<u64>();
        #[cfg(target_arch = "wasm32")]
        let column_words = 0;
        let changes = self
            .dirty
            .columns
            .iter()
            .map(|column| (column.slots.capacity() + column.temporal.capacity()) * size_of::<u32>())
            .sum::<usize>();
        size_of::<Self>() + self.columns.reserved_bytes() - size_of::<PublicationColumns>()
            + self.ids.capacity() * size_of::<Option<StableId>>()
            + self.generations.capacity() * size_of::<u64>()
            + (self.live_words.capacity()
                + self.pair_valid.capacity()
                + self.identities.capacity()
                + self.scratch_words.capacity())
                * size_of::<u64>()
            + self.work.reserved_bytes()
            + self.candidates.capacity() * size_of::<u32>()
            + self.events.capacity() * size_of::<StructuralChange>()
            + self.dirty.structural.capacity() * size_of::<u32>()
            + self.dirty.columns.capacity() * size_of::<ChangedColumn>()
            + column_words
            + changes
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod page_tests;
