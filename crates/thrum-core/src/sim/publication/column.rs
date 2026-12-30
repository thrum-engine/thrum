//! One selected publication column. Its factory knows the component type. Each capture
//! borrows just the matching source storage, row mapping and final-tick undo column.

use std::{any::Any, mem::size_of};

use crate::sim::{
    column_store::TypedStore,
    component::{ColumnSource, ComponentKey},
    dense_directory::DenseDirectory,
    runtime::dispatch::Executor,
    snapshot_ring::WordIndex,
    undo::{TypedUndo, UndoColumn},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::sim::{runtime::dispatch::ExecutionMode, snapshot_ring::word_slots};

#[derive(Clone)]
pub(super) struct ChangedColumn {
    pub(super) key: ComponentKey,
    pub(super) slots: Vec<u32>,
    pub(super) temporal: Vec<u32>,
    #[cfg(debug_assertions)]
    pub(super) words_scanned: usize,
}

pub(super) fn row_of(directory: Option<&DenseDirectory>, slot: usize) -> usize {
    directory.map_or(slot, |directory| directory.row_of(slot))
}

pub(in crate::sim) type PublicationFactory =
    Box<dyn Fn(usize) -> Box<dyn ErasedPublicationColumn> + Send + Sync>;

pub(in crate::sim) struct WarmColumnCapture<'a> {
    pub(super) world: ColumnSource<'a>,
    pub(super) source: &'a dyn ErasedPublicationColumn,
    pub(super) directory: Option<&'a DenseDirectory>,
    pub(super) source_directory: Option<&'a DenseDirectory>,
    pub(super) page_matches_world: bool,
    pub(super) page_matches_source: bool,
    pub(super) page_words: &'a [u64],
    pub(super) page_structural: &'a [u64],
    pub(super) outbound_words: &'a [u64],
    pub(super) outbound_structural: &'a [u64],
    pub(super) identities: &'a [u64],
    pub(super) pair_valid: &'a [u64],
    pub(super) final_undo: Option<&'a dyn UndoColumn>,
    pub(super) scratch: &'a mut [u64],
    pub(super) work: &'a mut WordIndex,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) endpoint: &'a mut [u64],
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) pair: &'a mut [u64],
    pub(super) changed: &'a mut ChangedColumn,
    /// Split the warm row loop into page-row chunks on the world's crew.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "browser builds capture serially")
    )]
    pub(super) executor: Executor,
}

impl WarmColumnCapture<'_> {
    /// The current and source overlays can name logical slots whose endpoint
    /// no longer moves. They share the ordered scan with both dirty unions.
    fn add_priors(&mut self, slots: impl Iterator<Item = u32>) {
        for slot in slots {
            let word = slot as usize / 64;
            if self.scratch[word] == 0 {
                self.work.mark(word);
            }
            self.scratch[word] |= 1 << (slot % 64);
        }
        self.work.order();
    }

    /// Each page, the outbound union, and the previous-value overlay have
    /// independent lifetimes. An absent word in any of them contributes no bits.
    fn word(&self, index: usize) -> (u64, u64) {
        let mask = |component: &[u64], structural: &[u64]| {
            component
                .get(index)
                .map_or(0, |&bits| bits | structural[index])
        };
        let refresh = mask(self.page_words, self.page_structural);
        let outbound = mask(self.outbound_words, self.outbound_structural);
        (refresh, refresh | outbound | self.scratch[index])
    }
}

/// Page rows per parallel warm-capture chunk: 64 override words, so each
/// chunk owns whole words of the temporal override mask.
#[cfg(not(target_arch = "wasm32"))]
const CAPTURE_CHUNK_ROWS: usize = 4_096;

/// One chunk's candidates: (logical slot, page row, flags).
type ChunkWork = Vec<(u32, u32, u8)>;
/// Candidate flags: refresh from the world, drop an invalid pair, identity
/// changed; the chunk then records which outputs changed.
#[cfg(not(target_arch = "wasm32"))]
const REFRESH: u8 = 1;
#[cfg(not(target_arch = "wasm32"))]
const UNPAIR: u8 = 2;
#[cfg(not(target_arch = "wasm32"))]
const IDENTITY: u8 = 4;
#[cfg(not(target_arch = "wasm32"))]
const ENDPOINT_CHANGED: u8 = 8;
#[cfg(not(target_arch = "wasm32"))]
const PAIR_CHANGED: u8 = 16;

pub(in crate::sim) trait ErasedPublicationColumn: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn detach(&self) -> Box<dyn ErasedPublicationColumn>;
    fn capture(&mut self, world: ColumnSource<'_>, directory: Option<&DenseDirectory>);
    /// Capture one warm column; true when it ran on the pool.
    fn capture_warm(&mut self, capture: WarmColumnCapture<'_>) -> bool;
    fn refresh_words(
        &mut self,
        world: ColumnSource<'_>,
        component_words: &[u64],
        structural_words: &[u64],
        directory: Option<&DenseDirectory>,
    );
    fn reset_previous(&mut self, slots: &[u32], directory: Option<&DenseDirectory>);
    fn clear_previous_overrides(&mut self);
    fn is_temporal(&self) -> bool;
    fn apply_previous(
        &mut self,
        undo: &dyn UndoColumn,
        seen_words: &mut [u64],
        directory: Option<&DenseDirectory>,
    );
    fn mark_present(
        &self,
        dirty: &mut [u64],
        work: &mut WordIndex,
        directory: Option<&DenseDirectory>,
    );
    fn swap_rows(&mut self, row: usize, other: usize);
    fn reserved_bytes(&self) -> usize;
}

/// Physical-row values owned by an immutable publication page. A previous
/// column exists only when the registry selected temporal sampling for `T`.
pub(in crate::sim) struct PublicationColumn<T> {
    // As many rows as the last one that ever held a value needs. The rest hold none.
    current: Vec<Option<T>>,
    capacity: usize,
    previous: Option<Vec<Option<T>>>,
    // Overrides address physical rows; candidates and undo identities stay logical.
    override_words: Vec<u64>,
    override_index: WordIndex,
    prior_slots: Vec<u32>,
    snapshot: fn(&T) -> T,
    nested_bytes: fn(&T) -> usize,
    /// Reusable per-chunk candidate lists of a parallel warm capture.
    chunk_work: Vec<ChunkWork>,
}

impl<T> PublicationColumn<T> {
    pub(in crate::sim) fn new(
        capacity: usize,
        temporal: bool,
        snapshot: fn(&T) -> T,
        nested_bytes: fn(&T) -> usize,
    ) -> Self {
        Self {
            current: Vec::new(),
            capacity,
            previous: temporal.then(Vec::new),
            override_index: WordIndex::new(if temporal { capacity.div_ceil(64) } else { 0 }),
            override_words: if temporal {
                vec![0; capacity.div_ceil(64)]
            } else {
                Vec::new()
            },
            prior_slots: Vec::with_capacity(if temporal { capacity } else { 0 }),
            snapshot,
            nested_bytes,
            chunk_work: Vec::new(),
        }
    }

    /// Whether this selected column stores adjacent-tick previous values.
    pub(super) fn supports_previous(&self) -> bool {
        self.previous.is_some()
    }

    pub(super) fn row(&self, index: usize) -> Option<&T> {
        self.current.get(index)?.as_ref()
    }

    pub(super) fn projection(&self) -> &[Option<T>] {
        &self.current
    }

    /// Have at least this many rows.
    fn make_rows(&mut self, count: usize) {
        const FEWEST: usize = 64;
        if self.current.len() < count {
            assert!(count <= self.capacity, "a row of the page");
            let count = count.next_power_of_two().max(FEWEST).min(self.capacity);
            self.current.resize_with(count, || None);
            if let Some(previous) = &mut self.previous {
                previous.resize_with(count, || None);
            }
        }
    }

    pub(super) fn previous_at(&self, index: usize) -> Option<&T> {
        let previous = self.previous.as_ref()?;
        let value = self.current.get(index)?;
        if self.override_words[index / 64] & (1 << (index % 64)) == 0 {
            value.as_ref()
        } else {
            previous[index].as_ref()
        }
    }

    /// Clear selected previous-tick overrides so previous equals current.
    fn reset_previous(&mut self, slots: &[u32], directory: Option<&DenseDirectory>) {
        if let Some(previous) = &mut self.previous {
            for &slot in slots {
                let index = row_of(directory, slot as usize);
                self.override_words[index / 64] &= !(1 << (index % 64));
                if let Some(previous) = previous.get_mut(index) {
                    *previous = None;
                }
            }
        }
    }

    fn clear_previous_overrides(&mut self) {
        if let Some(previous) = &mut self.previous {
            self.override_index.order();
            for word in self.override_index.indices() {
                let mut bits = std::mem::take(&mut self.override_words[word]);
                if std::mem::needs_drop::<T>() {
                    while bits != 0 {
                        let row = word * 64 + bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        previous[row] = None;
                    }
                }
            }
            self.prior_slots.clear();
            self.override_index.clear();
        }
    }

    /// Overlay an owned independent copy of one final-tick preimage. Bind this
    /// typed column once, then apply preimages without per-row type lookup.
    fn set_previous(&mut self, slot: u32, row: usize, prior: Option<&T>) {
        if self.previous.is_some() {
            self.make_rows(row + 1);
        }
        if let Some(previous) = &mut self.previous {
            let index = row;
            previous[index] = prior.map(self.snapshot);
            if self.override_words[index / 64] == 0 {
                self.override_index.mark(index / 64);
            }
            self.override_words[index / 64] |= 1 << (index % 64);
            self.prior_slots.push(slot);
        }
    }

    fn refresh_slot(&mut self, source: &TypedStore<T>, slot: usize, source_row: usize)
    where
        T: PartialEq,
    {
        let value = source.get(source_row);
        if self.row(slot) != value {
            self.make_rows(slot + 1);
            self.current[slot] = value.map(self.snapshot);
        }
    }
}

impl<T: PartialEq + Send + Sync + 'static> PublicationColumn<T> {
    /// Whether a forced-parallel warm capture has enough candidates to
    /// dispatch: below one chunk's worth, the serial word loop is cheaper
    /// than a pool trip.
    #[cfg(not(target_arch = "wasm32"))]
    fn parallel_worthwhile(capture: &mut WarmColumnCapture<'_>) -> bool {
        let mut candidates = 0;
        for word in capture.work.indices() {
            #[cfg(debug_assertions)]
            {
                capture.changed.words_scanned += 1;
            }
            candidates += capture.word(word).1.count_ones() as usize;
            if candidates >= CAPTURE_CHUNK_ROWS {
                return true;
            }
        }
        false
    }

    /// The warm capture over page-row chunks. A serial pass buckets each
    /// candidate slot by the chunk that owns its page row, with its refresh,
    /// pair and identity flags. Each chunk then exclusively owns its rows of
    /// current, previous and override storage and visits only its candidates.
    /// The merge rebuilds endpoint and pair words and the slot-ordered change
    /// lists exactly as the serial loop does.
    #[cfg(not(target_arch = "wasm32"))]
    fn capture_warm_parallel(
        &mut self,
        capture: WarmColumnCapture<'_>,
        source: &Self,
        world: &TypedStore<T>,
        temporal: bool,
    ) {
        let rows = self.capacity;
        self.make_rows(rows);
        let chunks = rows.div_ceil(CAPTURE_CHUNK_ROWS);
        if self.chunk_work.len() < chunks {
            // A chunk holds at most one candidate per page row, so lists
            // reserved once never grow on later ticks.
            self.chunk_work
                .resize_with(chunks, || Vec::with_capacity(CAPTURE_CHUNK_ROWS));
        }
        let Self {
            current,
            previous,
            override_words,
            snapshot,
            chunk_work,
            ..
        } = self;
        let work = &mut chunk_work[..chunks];
        for list in work.iter_mut() {
            list.clear();
        }
        for word in capture.work.indices() {
            #[cfg(debug_assertions)]
            {
                capture.changed.words_scanned += 1;
            }
            let (refresh, mut candidates) = capture.word(word);
            while candidates != 0 {
                let bit = candidates.trailing_zeros() as usize;
                let mask = 1_u64 << bit;
                candidates &= candidates - 1;
                let index = word * 64 + bit;
                if index >= rows {
                    continue;
                }
                let page_row = row_of(capture.directory, index);
                let mut flags = 0;
                if refresh & mask != 0 {
                    flags |= REFRESH;
                }
                if temporal && capture.pair_valid[word] & mask == 0 {
                    flags |= UNPAIR;
                }
                if capture.identities[word] & mask != 0 {
                    flags |= IDENTITY;
                }
                work[page_row / CAPTURE_CHUNK_ROWS].push((
                    u32::try_from(index).expect("validated slot address"),
                    u32::try_from(page_row).expect("validated page row"),
                    flags,
                ));
            }
        }
        let snapshot = *snapshot;
        let registered = capture.world;
        let source_directory = capture.source_directory;
        let (page_matches_world, page_matches_source) =
            (capture.page_matches_world, capture.page_matches_source);
        let run = |chunk: usize,
                   current: &mut [Option<T>],
                   previous: &mut [Option<T>],
                   overrides: &mut [u64],
                   list: &mut ChunkWork| {
            let base = chunk * CAPTURE_CHUNK_ROWS;
            for (slot, page_row, flags) in list.iter_mut() {
                let page_row = *page_row as usize;
                let local = page_row - base;
                if *flags & REFRESH != 0 {
                    let row = if page_matches_world {
                        page_row
                    } else {
                        registered.row_of_slot(*slot)
                    };
                    let value = world.get(row);
                    if current[local].as_ref() != value {
                        current[local] = value.map(snapshot);
                    }
                }
                if *flags & UNPAIR != 0 {
                    overrides[local / 64] &= !(1 << (local % 64));
                    previous[local] = None;
                }
                let source_row = if page_matches_source {
                    page_row
                } else {
                    row_of(source_directory, *slot as usize)
                };
                let current_changed = current[local].as_ref() != source.row(source_row)
                    || (current[local].is_some() && *flags & IDENTITY != 0);
                if current_changed {
                    *flags |= ENDPOINT_CHANGED;
                }
                if temporal
                    && (current_changed
                        || previous_in(current, previous, overrides, local)
                            != source.previous_at(source_row))
                {
                    *flags |= PAIR_CHANGED;
                }
            }
        };
        let current = current.chunks_mut(CAPTURE_CHUNK_ROWS);
        let work_by_row = current.zip(work.iter_mut()).enumerate();
        match previous {
            Some(previous) => {
                let jobs = work_by_row
                    .zip(previous.chunks_mut(CAPTURE_CHUNK_ROWS))
                    .zip(override_words.chunks_mut(CAPTURE_CHUNK_ROWS / 64));
                capture.executor.chunks(
                    chunks,
                    jobs,
                    |(((chunk, (current, list)), previous), overrides)| {
                        run(*chunk, current, previous, overrides, list);
                    },
                );
            }
            None => capture
                .executor
                .chunks(chunks, work_by_row, |(chunk, (current, list))| {
                    run(*chunk, current, &mut [], &mut [], list);
                }),
        }
        let WarmColumnCapture {
            endpoint,
            pair,
            changed,
            ..
        } = capture;
        for word in capture.work.indices() {
            capture.scratch[word] = 0;
            endpoint[word] = 0;
            pair[word] = 0;
        }
        for list in &*work {
            for &(slot, _, flags) in list {
                let (word, mask) = (slot as usize / 64, 1_u64 << (slot % 64));
                if flags & ENDPOINT_CHANGED != 0 {
                    endpoint[word] |= mask;
                }
                if flags & PAIR_CHANGED != 0 {
                    pair[word] |= mask;
                }
            }
        }
        for word in capture.work.indices() {
            changed.slots.extend(word_slots(word, endpoint[word]));
            changed.temporal.extend(word_slots(word, pair[word]));
        }
    }
}

/// `previous_at` over one chunk's row-local slices of a temporal column.
#[cfg(not(target_arch = "wasm32"))]
fn previous_in<'a, T>(
    current: &'a [Option<T>],
    previous: &'a [Option<T>],
    overrides: &[u64],
    row: usize,
) -> Option<&'a T> {
    if overrides[row / 64] & (1 << (row % 64)) == 0 {
        current[row].as_ref()
    } else {
        previous[row].as_ref()
    }
}

impl<T: PartialEq + Send + Sync + 'static> ErasedPublicationColumn for PublicationColumn<T> {
    fn detach(&self) -> Box<dyn ErasedPublicationColumn> {
        let copy = |rows: &Vec<Option<T>>| {
            rows.iter()
                .map(|row| row.as_ref().map(self.snapshot))
                .collect()
        };
        Box::new(Self {
            current: copy(&self.current),
            capacity: self.capacity,
            previous: self.previous.as_ref().map(copy),
            override_words: self.override_words.clone(),
            override_index: WordIndex::default(),
            prior_slots: self.prior_slots.clone(),
            snapshot: self.snapshot,
            nested_bytes: self.nested_bytes,
            chunk_work: Vec::new(),
        })
    }
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn capture(&mut self, world: ColumnSource<'_>, directory: Option<&DenseDirectory>) {
        self.clear_previous_overrides();
        let source = world.typed::<T>();
        for value in &mut self.current {
            *value = None;
        }
        for row in source.rows_present() {
            let slot = world.slot_at_row(row);
            let page_row = row_of(directory, slot);
            self.make_rows(page_row + 1);
            self.current[page_row] = source.get(row).map(self.snapshot);
        }
    }

    fn capture_warm(&mut self, mut capture: WarmColumnCapture<'_>) -> bool {
        let source = capture
            .source
            .as_any()
            .downcast_ref::<Self>()
            .expect("publication registry schema");
        if let Some(undo) = capture.final_undo {
            self.apply_previous(undo, capture.scratch, capture.directory);
        } else {
            self.clear_previous_overrides();
        }
        let temporal = self.supports_previous();
        capture.add_priors(self.prior_slots.iter().chain(&source.prior_slots).copied());
        if capture.work.is_empty() {
            return false;
        }
        let world = capture.world.typed::<T>();
        #[cfg(not(target_arch = "wasm32"))]
        if capture.executor.mode() != ExecutionMode::Serial
            && self.capacity > CAPTURE_CHUNK_ROWS
            && capture.work.may_cover(CAPTURE_CHUNK_ROWS)
            && Self::parallel_worthwhile(&mut capture)
        {
            self.capture_warm_parallel(capture, source, world, temporal);
            return true;
        }
        for word in capture.work.indices() {
            #[cfg(debug_assertions)]
            {
                capture.changed.words_scanned += 1;
            }
            let (refresh, mut candidates) = capture.word(word);
            while candidates != 0 {
                let bit = candidates.trailing_zeros() as usize;
                let mask = 1_u64 << bit;
                candidates &= candidates - 1;
                let index = word * 64 + bit;
                if index >= self.capacity {
                    continue;
                }
                let page_row = row_of(capture.directory, index);
                let source_row = if capture.page_matches_source {
                    page_row
                } else {
                    row_of(capture.source_directory, index)
                };
                if refresh & mask != 0 {
                    let row = if capture.page_matches_world {
                        page_row
                    } else {
                        capture
                            .world
                            .row_of_slot(u32::try_from(index).expect("validated capacity"))
                    };
                    self.refresh_slot(world, page_row, row);
                }
                if temporal && capture.pair_valid[word] & mask == 0 {
                    self.override_words[page_row / 64] &= !(1 << (page_row % 64));
                    let previous = self.previous.as_mut().expect("temporal column");
                    if let Some(previous) = previous.get_mut(page_row) {
                        *previous = None;
                    }
                }
                let current = self.row(page_row);
                let current_changed = current != source.row(source_row)
                    || (current.is_some() && capture.identities[word] & mask != 0);
                let slot = u32::try_from(index).expect("validated slot address");
                if current_changed {
                    capture.changed.slots.push(slot);
                }
                if temporal
                    && (current_changed
                        || self.previous_at(page_row) != source.previous_at(source_row))
                {
                    capture.changed.temporal.push(slot);
                }
            }
            capture.scratch[word] = 0;
        }
        false
    }

    fn refresh_words(
        &mut self,
        world: ColumnSource<'_>,
        component_words: &[u64],
        structural_words: &[u64],
        directory: Option<&DenseDirectory>,
    ) {
        let source = world.typed::<T>();
        for (word, (&component, &structural)) in
            component_words.iter().zip(structural_words).enumerate()
        {
            let mut bits = component | structural;
            while bits != 0 {
                let index = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if index < self.capacity {
                    let row = world.row_of_slot(u32::try_from(index).expect("validated capacity"));
                    self.refresh_slot(source, row_of(directory, index), row);
                }
            }
        }
    }

    fn reset_previous(&mut self, slots: &[u32], directory: Option<&DenseDirectory>) {
        Self::reset_previous(self, slots, directory);
    }

    fn clear_previous_overrides(&mut self) {
        Self::clear_previous_overrides(self);
    }

    fn is_temporal(&self) -> bool {
        self.previous.is_some()
    }

    fn apply_previous(
        &mut self,
        undo: &dyn UndoColumn,
        seen_words: &mut [u64],
        directory: Option<&DenseDirectory>,
    ) {
        if self.previous.is_some() {
            self.clear_previous_overrides();
            // The undo reader removes each mark it makes. The overlay and
            // structural readers likewise return zeroed scratch.
            undo.as_any()
                .downcast_ref::<TypedUndo<T>>()
                .expect("registered undo column type")
                .visit_first_preimages(seen_words, |slot, value| {
                    self.set_previous(slot, row_of(directory, slot as usize), value);
                });
        }
    }

    fn mark_present(
        &self,
        dirty: &mut [u64],
        work: &mut WordIndex,
        directory: Option<&DenseDirectory>,
    ) {
        for (row, value) in self.current.iter().enumerate() {
            if value.is_some() {
                let slot = directory.map_or(row, |directory| directory.slot_at(row));
                if dirty[slot / 64] == 0 {
                    work.mark(slot / 64);
                }
                dirty[slot / 64] |= 1 << (slot % 64);
            }
        }
    }

    fn swap_rows(&mut self, row: usize, other: usize) {
        if self.row(row).is_some() || self.row(other).is_some() {
            self.make_rows(row.max(other) + 1);
            self.current.swap(row, other);
        }
    }

    fn reserved_bytes(&self) -> usize {
        let values_bytes = |values: &Vec<Option<T>>| {
            values.capacity() * size_of::<Option<T>>()
                + values
                    .iter()
                    .flatten()
                    .map(self.nested_bytes)
                    .sum::<usize>()
        };
        size_of::<Self>()
            + values_bytes(&self.current)
            + self.previous.as_ref().map_or(0, values_bytes)
            + self.override_words.capacity() * size_of::<u64>()
            + self.override_index.reserved_bytes()
            + self.prior_slots.capacity() * size_of::<u32>()
            + self.chunk_work.capacity() * size_of::<ChunkWork>()
            + self
                .chunk_work
                .iter()
                .map(|list| list.capacity() * size_of::<(u32, u32, u8)>())
                .sum::<usize>()
    }
}

#[cfg(test)]
mod inspect {
    use super::PublicationColumn;

    // Raw physical rows are only inspected by publication's internal tests.
    impl<T> PublicationColumn<T> {
        pub(in crate::sim::publication) fn current(&self, row: u32) -> Option<&T> {
            self.current.get(row as usize)?.as_ref()
        }

        pub(in crate::sim::publication) fn previous(&self, row: u32) -> Option<&T> {
            self.previous_at(row as usize)
        }

        pub(in crate::sim::publication) fn current_values(&self) -> Vec<Option<&T>> {
            (0..self.capacity).map(|row| self.row(row)).collect()
        }
    }
}
