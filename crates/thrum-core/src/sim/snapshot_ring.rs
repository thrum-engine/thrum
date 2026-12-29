//! Reusable immutable endpoint leases and engine-owned page dirty unions.
//! Held pages accumulate sidecar changes without mutating their leased payloads.

use std::{mem::size_of, sync::Arc};

/// Which threads can retain a live publication pair at once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublicationLane {
    /// The caller ticks and renders in sequence.
    Inline,
    /// Separate producer and viewer may each hold an endpoint pair.
    Worker,
}

impl PublicationLane {
    const fn pages(self) -> usize {
        match self {
            Self::Inline => 4,
            Self::Worker => 6,
        }
    }
}

fn reusable<T>(page: &Arc<T>) -> bool {
    Arc::strong_count(page) == 1 && Arc::weak_count(page) == 0
}

/// One bit per dirty data word. A block covers 4,096 slots. Register a block
/// only on its first mark, then order just those blocks before a logical scan.
/// The fixed-capacity masks support constant-time repeated marks and unions.
#[derive(Default)]
pub(super) struct WordIndex {
    masks: Vec<u64>,
    blocks: Vec<usize>,
}

impl WordIndex {
    pub(super) fn new(words: usize) -> Self {
        let blocks = words.div_ceil(64);
        Self {
            masks: vec![0; blocks],
            blocks: Vec::with_capacity(blocks),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    #[inline]
    fn include(&mut self, block: usize, bits: u64) -> bool {
        let mask = &mut self.masks[block];
        let first = *mask == 0 && self.blocks.is_empty();
        if *mask == 0 {
            self.blocks.push(block);
        }
        *mask |= bits;
        first
    }

    #[inline]
    pub(super) fn mark(&mut self, word: usize) -> bool {
        self.include(word / 64, 1 << (word % 64))
    }

    /// The parallel preflight can skip the payload entirely if even completely
    /// full words would not be enough to dispatch a chunk.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn may_cover(&self, slots: usize) -> bool {
        let needed = slots.div_ceil(64);
        self.blocks.len() >= needed
            || self
                .blocks
                .iter()
                .map(|&block| self.masks[block].count_ones() as usize)
                .sum::<usize>()
                >= needed
    }

    fn merge(&mut self, source: &Self) {
        for &block in &source.blocks {
            self.include(block, source.masks[block]);
        }
    }

    pub(super) fn order(&mut self) {
        self.blocks.sort_unstable();
    }

    pub(super) fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.blocks.iter().flat_map(|&block| {
            let mut mask = self.masks[block];
            std::iter::from_fn(move || {
                if mask == 0 {
                    return None;
                }
                let word = block * 64 + mask.trailing_zeros() as usize;
                mask &= mask - 1;
                Some(word)
            })
        })
    }

    /// Dense blocks travel together. A partially dirty block visits each
    /// indicated word directly, without scanning or filling its holes.
    fn runs(&self, mut visit: impl FnMut(std::ops::Range<usize>)) -> usize {
        let mut count = 0;
        let mut blocks = self.blocks.iter().copied().peekable();
        while let Some(block) = blocks.next() {
            let mut mask = self.masks[block];
            let base = block * 64;
            if mask == u64::MAX {
                let mut end = block + 1;
                while blocks
                    .next_if(|&b| b == end && self.masks[b] == u64::MAX)
                    .is_some()
                {
                    end += 1;
                }
                visit(base..end * 64);
                count += end * 64 - base;
            } else {
                count += mask.count_ones() as usize;
                while mask != 0 {
                    let word = base + mask.trailing_zeros() as usize;
                    visit(word..word + 1);
                    mask &= mask - 1;
                }
            }
        }
        count
    }

    pub(super) fn clear(&mut self) {
        for block in self.blocks.drain(..) {
            self.masks[block] = 0;
        }
    }

    pub(super) fn reserved_bytes(&self) -> usize {
        self.masks.capacity() * size_of::<u64>() + self.blocks.capacity() * size_of::<usize>()
    }
}

struct DirtyWords {
    words: Vec<u64>,
    touched: WordIndex,
}

impl DirtyWords {
    fn new(words: usize) -> Self {
        Self {
            words: vec![0; words],
            touched: WordIndex::new(words),
        }
    }

    #[inline]
    fn mark(&mut self, word: usize, bit: u64) -> bool {
        let first = self.words[word] == 0 && self.touched.mark(word);
        self.words[word] |= bit;
        first
    }

    fn merge(&mut self, source: &Self) -> usize {
        self.touched.merge(&source.touched);
        source.touched.runs(|range| {
            let destination = &mut self.words[range.clone()];
            for (word, &bits) in destination.iter_mut().zip(&source.words[range]) {
                *word |= bits;
            }
        })
    }

    fn clear(&mut self) -> usize {
        let count = self.touched.runs(|range| self.words[range].fill(0));
        self.touched.clear();
        count
    }

    fn reserved_bytes(&self) -> usize {
        self.words.capacity() * size_of::<u64>() + self.touched.reserved_bytes()
    }
}

struct DirtyUnion {
    /// Each lease has its own pending window. Clearing outbound work never
    /// shortens a held page's history.
    dirty_high_word: usize,
    components: Vec<DirtyWords>,
    changed: Vec<usize>,
    structural: DirtyWords,
    all: WordIndex,
}

impl DirtyUnion {
    fn new(capacity: usize, component_count: usize) -> Self {
        let words = capacity.div_ceil(64);
        Self {
            dirty_high_word: 0,
            components: (0..component_count)
                .map(|_| DirtyWords::new(words))
                .collect(),
            changed: Vec::with_capacity(component_count),
            structural: DirtyWords::new(words),
            all: WordIndex::new(words),
        }
    }

    fn view(&mut self) -> DirtyPage<'_> {
        self.structural.touched.order();
        self.all.merge(&self.structural.touched);
        for &component in &self.changed {
            self.components[component].touched.order();
            self.all.merge(&self.components[component].touched);
        }
        self.all.order();
        DirtyPage { union: self }
    }

    #[inline]
    fn mark_component(&mut self, component: usize, word: usize, bit: u64) {
        if self.components[component].mark(word, bit) {
            self.changed.push(component);
        }
        self.dirty_high_word = self.dirty_high_word.max(word + 1);
    }

    fn mark_structural(&mut self, word: usize, bit: u64) {
        self.structural.mark(word, bit);
        self.dirty_high_word = self.dirty_high_word.max(word + 1);
    }

    fn clear(&mut self) -> usize {
        self.dirty_high_word = 0;
        self.all.clear();
        let mut count = self.structural.clear();
        for component in self.changed.drain(..) {
            count += self.components[component].clear();
        }
        count
    }

    fn merge(&mut self, source: &Self) -> usize {
        self.dirty_high_word = self.dirty_high_word.max(source.dirty_high_word);
        let mut count = self.structural.merge(&source.structural);
        for &component in &source.changed {
            let column = &mut self.components[component];
            if column.touched.is_empty() {
                self.changed.push(component);
            }
            count += column.merge(&source.components[component]);
        }
        count
    }

    fn reserved_bytes(&self) -> usize {
        self.components.capacity() * size_of::<DirtyWords>()
            + self
                .components
                .iter()
                .map(DirtyWords::reserved_bytes)
                .sum::<usize>()
            + self.changed.capacity() * size_of::<usize>()
            + self.structural.reserved_bytes()
            + self.all.reserved_bytes()
    }
}

struct PageChanges {
    dirty: DirtyUnion,
    captured: bool,
}

pub(super) fn word_slots(index: usize, mut word: u64) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        if word == 0 {
            return None;
        }
        let slot = index * 64 + word.trailing_zeros() as usize;
        word &= word - 1;
        Some(u32::try_from(slot).expect("marked slots have u32 addresses"))
    })
}

/// Borrowed engine-owned dirty unions for one page or the publication endpoint.
/// Each iterator visits physical slots once in ascending order without allocation.
/// Word slices end just past the last pending word of this union. Components and
/// structural words have equal lengths. Other unions may have different lengths.
#[derive(Clone, Copy)]
pub struct DirtyPage<'a> {
    union: &'a DirtyUnion,
}

impl<'a> DirtyPage<'a> {
    /// Number of registered components represented by this dirty view.
    pub fn component_count(self) -> usize {
        self.union.components.len()
    }

    /// Component-only bitset, excluding structural changes.
    ///
    /// # Panics
    ///
    /// `component` must be less than `component_count()`.
    pub fn component_words(self, component: usize) -> &'a [u64] {
        &self.union.components[component].words[..self.union.dirty_high_word]
    }

    /// Structural membership and identity bitset.
    pub fn structural_words(self) -> &'a [u64] {
        &self.union.structural.words[..self.union.dirty_high_word]
    }

    /// Add just this column's work to a reusable index. A structural change
    /// refreshes every column even when it has no component-specific changes.
    pub(super) fn include_component(self, component: usize, index: &mut WordIndex) {
        index.merge(&self.union.components[component].touched);
        index.merge(&self.union.structural.touched);
    }

    /// Selected component's changed slots, including structural changes that
    /// require every published component to refresh.
    ///
    /// # Panics
    ///
    /// `component` must be less than `component_count()`.
    pub fn component_slots(self, component: usize) -> impl Iterator<Item = u32> + 'a {
        let words = self.component_words(component);
        let structural = self.structural_words();
        let mut own = self.union.components[component]
            .touched
            .indices()
            .peekable();
        let mut common = self.union.structural.touched.indices().peekable();
        std::iter::from_fn(move || {
            // Merge the two ordered lists, yielding a shared word only once.
            match (own.peek(), common.peek()) {
                (Some(left), Some(right)) if left == right => {
                    common.next();
                    own.next()
                }
                (Some(left), Some(right)) if left < right => own.next(),
                (_, Some(_)) => common.next(),
                _ => own.next(),
            }
        })
        .flat_map(move |index| word_slots(index, words[index] | structural[index]))
    }

    /// Slots whose membership or entity identity changed.
    pub fn structural_slots(self) -> impl Iterator<Item = u32> + 'a {
        let structural = self.structural_words();
        self.union
            .structural
            .touched
            .indices()
            .flat_map(move |index| word_slots(index, structural[index]))
    }

    /// Union of all component and structural changes, in ascending slot order.
    pub fn slots(self) -> impl Iterator<Item = u32> + 'a {
        let union = self.union;
        union.all.indices().flat_map(move |index| {
            let bits = union
                .changed
                .iter()
                .fold(union.structural.words[index], |bits, &component| {
                    bits | union.components[component].words[index]
                });
            word_slots(index, bits)
        })
    }
}

/// Every preallocated page is held by a consumer or retained as a recent endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PublicationBusy;

impl std::fmt::Display for PublicationBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("all publication pages are leased; release a page and retry")
    }
}
impl std::error::Error for PublicationBusy {}

/// Bounded pool of reusable committed pages. A capture mutates only an unleased
/// page, then publishes it atomically as the latest endpoint. Dirty sidecars
/// retain each page's changes separately from the last-publication change union.
pub struct SnapshotRing<T> {
    pub(super) lane: PublicationLane,
    pages: Vec<Arc<T>>,
    changes: Vec<PageChanges>,
    outbound: DirtyUnion,
    scratch: DirtyUnion,
    capacity: usize,
    words_cleared: usize,
    words_merged: usize,
    cursor: usize,
    latest: Option<Arc<T>>,
    previous: Option<Arc<T>>,
    retired_source: Option<Arc<T>>,
}

impl<T> SnapshotRing<T> {
    /// Prepare four page payloads and dirty sidecars before ticking. `make` is
    /// called once per page. Two pages retain endpoints and two remain available
    /// for capture or external leases. Component and structural bitsets are allocated
    /// once for the fixed slot capacity.
    pub fn new(capacity: usize, component_count: usize, make: impl FnMut() -> T) -> Self {
        Self::for_lane(capacity, component_count, PublicationLane::Inline, make)
    }

    pub(super) fn for_lane(
        capacity: usize,
        component_count: usize,
        lane: PublicationLane,
        mut make: impl FnMut() -> T,
    ) -> Self {
        Self {
            lane,
            pages: (0..lane.pages()).map(|_| Arc::new(make())).collect(),
            changes: (0..lane.pages())
                .map(|_| PageChanges {
                    dirty: DirtyUnion::new(capacity, component_count),
                    captured: false,
                })
                .collect(),
            outbound: DirtyUnion::new(capacity, component_count),
            scratch: DirtyUnion::new(capacity, component_count),
            capacity,
            words_cleared: 0,
            words_merged: 0,
            cursor: 0,
            latest: None,
            previous: None,
            retired_source: None,
        }
    }

    /// Add only cold pages. Existing reader leases, dirty unions and the
    /// latest endpoint survive a transition from inline to threaded play.
    pub(super) fn prepare_worker(&mut self, components: usize, mut make: impl FnMut() -> T) {
        self.lane = PublicationLane::Worker;
        while self.pages.len() < self.lane.pages() {
            self.pages.push(Arc::new(make()));
            self.changes.push(PageChanges {
                dirty: DirtyUnion::new(self.capacity, components),
                captured: false,
            });
        }
    }

    /// Record a committed or reversed component change for every page and for
    /// the next publication's endpoint diff. Duplicate marks have no extra effect.
    ///
    /// # Panics
    ///
    /// `slot` and `component` must be within their construction capacities.
    pub fn mark_component(&mut self, component: usize, slot: u32) {
        let (word, bit) = self.slot_bit(slot);
        self.outbound.mark_component(component, word, bit);
        for page in &mut self.changes {
            page.dirty.mark_component(component, word, bit);
        }
    }

    /// Record changed slot membership or entity identity. Every component's slot
    /// iterator includes these structural changes.
    ///
    /// # Panics
    ///
    /// `slot` must be within the capacity supplied at construction.
    pub fn mark_structural(&mut self, slot: u32) {
        let (word, bit) = self.slot_bit(slot);
        for page in &mut self.changes {
            page.dirty.mark_structural(word, bit);
        }
        self.outbound.mark_structural(word, bit);
    }

    /// Accumulate a component change in reusable scratch. Call `merge_changes`
    /// once after collecting a complete committed or reversed operation. Pending
    /// scratch does not alter page sidecars or the outbound publication union.
    ///
    /// # Panics
    ///
    /// `slot` and `component` must be within their construction capacities.
    #[inline]
    pub fn accumulate_component(&mut self, component: usize, slot: u32) {
        let (word, bit) = self.slot_bit(slot);
        self.scratch.mark_component(component, word, bit);
    }

    /// Accumulate a structural change in reusable scratch for `merge_changes`.
    ///
    /// # Panics
    ///
    /// `slot` must be within the capacity supplied at construction.
    pub fn accumulate_structural(&mut self, slot: u32) {
        let (word, bit) = self.slot_bit(slot);
        self.scratch.mark_structural(word, bit);
    }

    /// Merge accumulated changes into outbound and every page's sidecar with
    /// contiguous runs of touched words, then clear scratch. This
    /// never mutates leased payloads or allocates. Immediate `mark_component` and
    /// `mark_structural` changes remain in their unions.
    pub fn merge_changes(&mut self) {
        self.words_merged = self
            .words_merged
            .saturating_add(self.outbound.merge(&self.scratch));
        for page in &mut self.changes {
            self.words_merged = self
                .words_merged
                .saturating_add(page.dirty.merge(&self.scratch));
        }
        self.words_cleared = self.words_cleared.saturating_add(self.scratch.clear());
    }

    fn slot_bit(&self, slot: u32) -> (usize, u64) {
        let slot = slot as usize;
        assert!(slot < self.capacity, "publication slot capacity");
        (slot / 64, 1_u64 << (slot % 64))
    }

    /// Number of component and structural words cleared across the scratch,
    /// outbound and page unions since this ring was constructed.
    pub fn dirty_union_words_cleared(&self) -> usize {
        self.words_cleared
    }

    /// Component and structural words ORed into page and outbound unions
    /// since this ring was constructed, excluding immediate per-slot marks.
    pub fn dirty_union_words_merged(&self) -> usize {
        self.words_merged
    }

    /// Whether an unleased page exists for the next complete publication.
    pub fn can_capture(&self) -> bool {
        self.pages.iter().any(reusable)
    }

    /// Fill and publish one complete page. `fill` receives whether this payload
    /// is cold, its pending unions, the unions since publication and
    /// the immutable last-published source, including across a retired timeline.
    /// Only a cold payload needs a full capture; skipped publications do not.
    ///
    /// Validate before calling. A busy refusal leaves the cursor, endpoints and
    /// unions unchanged and never invokes `fill`. Successful capture clears only
    /// the selected page's pending union and the outbound union.
    ///
    /// # Errors
    ///
    /// Every page is leased, so optional publication must wait for a lease to drop.
    pub fn capture(
        &mut self,
        fill: impl FnOnce(&mut T, bool, DirtyPage<'_>, DirtyPage<'_>, Option<&T>),
    ) -> Result<(), PublicationBusy> {
        let index = (0..self.pages.len())
            .map(|offset| (self.cursor + offset) % self.pages.len())
            .find(|&index| reusable(&self.pages[index]))
            .ok_or(PublicationBusy)?;
        let page = Arc::get_mut(&mut self.pages[index]).ok_or(PublicationBusy)?;
        fill(
            page,
            !self.changes[index].captured,
            self.changes[index].dirty.view(),
            self.outbound.view(),
            self.latest.as_deref().or(self.retired_source.as_deref()),
        );
        self.words_cleared = self
            .words_cleared
            .saturating_add(self.changes[index].dirty.clear());
        self.changes[index].captured = true;
        self.words_cleared = self.words_cleared.saturating_add(self.outbound.clear());
        self.cursor = (index + 1) % self.pages.len();
        self.previous = self.latest.take();
        self.retired_source = None;
        self.latest = Some(Arc::clone(&self.pages[index]));
        Ok(())
    }

    /// Lease the latest complete endpoint, if one has been published.
    pub fn latest(&self) -> Option<Arc<T>> {
        self.latest.clone()
    }

    /// Whether this ring has sealed a complete endpoint on the current timeline.
    pub fn has_latest(&self) -> bool {
        self.latest.is_some()
    }

    /// Lease the endpoint immediately before latest, if available.
    pub fn previous(&self) -> Option<Arc<T>> {
        self.previous.clone()
    }

    /// Retire this timeline while retaining its last publication as a diff
    /// source. Mark reversed slots before the next capture. Existing leases and
    /// all page dirty unions remain intact; the new branch has no previous pair.
    pub(crate) fn reset_timeline(&mut self) {
        if let Some(latest) = self.latest.take() {
            self.retired_source = Some(latest);
        }
        self.previous = None;
    }

    /// Reserved payload and dirty sidecar storage for diagnostics.
    /// `payload_bytes` reports one page including its nested allocations.
    pub fn reserved_bytes(&self, payload_bytes: impl Fn(&T) -> usize) -> usize {
        size_of::<Self>()
            + self.pages.capacity() * size_of::<Arc<T>>()
            + self.changes.capacity() * size_of::<PageChanges>()
            + self
                .changes
                .iter()
                .map(|page| page.dirty.reserved_bytes())
                .sum::<usize>()
            + self.outbound.reserved_bytes()
            + self.scratch.reserved_bytes()
            + self
                .pages
                .iter()
                .map(|page| payload_bytes(page) + 2 * size_of::<usize>())
                .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{PublicationBusy, SnapshotRing};

    #[test]
    fn upgrading_to_a_worker_keeps_old_leases_and_adds_exactly_two_cold_pages() {
        let mut pages = SnapshotRing::new(8, 1, || 0_u64);
        let mut held = Vec::new();
        for value in 1..=4 {
            pages.capture(|page, _, _, _, _| *page = value).unwrap();
            held.push(pages.latest().unwrap());
        }
        assert!(!pages.can_capture());
        pages.mark_component(0, 3);
        pages.merge_changes();
        pages.prepare_worker(1, || 0);
        pages.prepare_worker(1, || panic!("duplicate reservation"));
        assert_eq!(*pages.latest().unwrap(), 4);
        for value in 5..=6 {
            pages
                .capture(|page, cold, _, changes, previous| {
                    assert!(cold);
                    assert_eq!(previous, Some(&(value - 1)));
                    if value == 5 {
                        assert_eq!(changes.component_slots(0).collect::<Vec<_>>(), [3]);
                    }
                    *page = value;
                })
                .unwrap();
            held.push(pages.latest().unwrap());
        }
        assert!(!pages.can_capture());
        assert_eq!(
            held.iter().map(|v| **v).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn one_high_slot_touches_one_word_in_each_union() {
        use super::PublicationLane::{Inline, Worker};
        for lane in [Inline, Worker] {
            let mut ring = SnapshotRing::for_lane(65_537, 32, lane, || ());
            let bytes = ring.reserved_bytes(|()| 0);
            ring.accumulate_component(31, 65_536);
            ring.accumulate_component(31, 65_536);
            ring.merge_changes();
            ring.capture(|(), _, page, outbound, _| {
                for dirty in [page, outbound] {
                    assert_eq!(dirty.structural_words().len(), 1_025);
                    assert_eq!(dirty.component_slots(31).collect::<Vec<_>>(), [65_536]);
                    assert!(dirty.component_slots(30).next().is_none());
                }
            })
            .unwrap();
            assert_eq!(ring.reserved_bytes(|()| 0), bytes);
            assert_eq!(ring.dirty_union_words_merged(), lane.pages() + 1);
            assert_eq!(ring.dirty_union_words_cleared(), 3);
        }
    }

    #[test]
    fn descending_batches_and_gaps_match_dense_words_across_recycled_pages() {
        use std::collections::BTreeSet;

        const LAST: u32 = 65_536;
        let mut ring = SnapshotRing::new(LAST as usize + 1, 3, || 0_usize);
        let mut writes = Vec::new();
        let mut outbound_start = 0;
        let mut held = None;
        for tick in 0..24 {
            for (component, slot) in [(0, LAST), (1, 63), (2, 64), (3, 4095), (1, 4096)] {
                if (tick + component) % 4 != 0 {
                    continue;
                }
                if component == 3 {
                    ring.accumulate_structural(slot);
                } else {
                    ring.accumulate_component(component, slot);
                }
                writes.push((component, slot));
            }
            if tick == 2 || tick == 12 {
                for slot in (0..=LAST).rev().step_by(64) {
                    let component = usize::from(slot % 128 == 0);
                    ring.accumulate_component(component, slot);
                    writes.push((component, slot));
                }
                for slot in (0..=LAST).step_by(64) {
                    ring.accumulate_component(2, slot);
                    writes.push((2, slot));
                }
            }
            ring.merge_changes();
            if tick % 5 == 3 {
                continue;
            }
            if tick == 14 {
                drop(held.take());
            }
            ring.capture(|start, _, pending, outbound, _| {
                for (dirty, first) in [(pending, *start), (outbound, outbound_start)] {
                    let expected = |component: Option<usize>| {
                        writes[first..]
                            .iter()
                            .filter(|&&(key, _)| {
                                key == 3 || component.is_none_or(|key2| key == key2)
                            })
                            .map(|&(_, slot)| slot)
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>()
                    };
                    for component in 0..3 {
                        assert_eq!(
                            dirty.component_slots(component).collect::<Vec<_>>(),
                            expected(Some(component))
                        );
                    }
                    assert_eq!(
                        dirty.structural_slots().collect::<Vec<_>>(),
                        expected(Some(3))
                    );
                    assert_eq!(dirty.slots().collect::<Vec<_>>(), expected(None));
                }
                *start = writes.len();
            })
            .unwrap();
            outbound_start = writes.len();
            if tick == 1 {
                held = ring.latest();
            }
        }
    }

    #[test]
    fn dirty_union_words_cleared_after_spike_belong_to_one_union() {
        let mut ring = SnapshotRing::new(65_537, 2, || 0_u64);
        ring.mark_component(1, 65_536);
        ring.capture(|_, _, page, outbound, _| {
            assert_eq!(page.component_words(1).len(), 1_025);
            assert_eq!(outbound.component_slots(1).collect::<Vec<_>>(), [65_536]);
        })
        .unwrap();
        let held = ring.latest().unwrap();
        ring.accumulate_structural(64);
        ring.merge_changes();
        ring.capture(|_, _, page, outbound, _| {
            assert_eq!(page.component_slots(1).collect::<Vec<_>>(), [64, 65_536]);
            assert_eq!(outbound.structural_slots().collect::<Vec<_>>(), [64]);
            assert_eq!(outbound.component_words(0).len(), 2);
            assert_eq!(outbound.structural_words().len(), 2);
        })
        .unwrap();
        // Two component words on the first capture. The second clears
        // structural scratch, structural outbound and both marks on its page.
        assert_eq!(ring.dirty_union_words_cleared(), 6);
        assert_eq!(ring.scratch.view().structural_words(), &[]);
        assert_eq!(ring.outbound.view().component_words(0), &[]);
        for _ in 0..5 {
            ring.accumulate_component(0, 3);
            ring.merge_changes();
            ring.capture(|_, _, _, outbound, _| {
                assert_eq!(outbound.structural_words().len(), 1);
                assert_eq!(outbound.slots().collect::<Vec<_>>(), [3]);
            })
            .unwrap();
        }
        let before = ring.dirty_union_words_cleared();
        ring.accumulate_component(0, 0);
        ring.merge_changes();
        ring.capture(|_, _, _, _, _| {}).unwrap();
        // Only the marked column of scratch, outbound and this page.
        assert_eq!(ring.dirty_union_words_cleared() - before, 3);
        drop(held);
        ring.capture(|_, _, _, outbound, _| assert_eq!(outbound.structural_words(), &[]))
            .unwrap();
    }

    #[test]
    fn held_pages_refuse_without_calling_fill_and_resume_after_release() {
        let mut ring = SnapshotRing::new(8, 2, || 0_u64);
        for value in 1..=2 {
            ring.capture(|page, cold, _, _, _| {
                assert!(cold);
                *page = value;
            })
            .expect("first pages");
        }
        let second = ring.latest().expect("second lease");
        let first = ring.previous().expect("first lease");
        ring.capture(|page, _, _, _, _| *page = 3)
            .expect("third page");
        ring.capture(|page, _, _, _, _| *page = 4)
            .expect("fourth page");
        ring.mark_structural(7);
        ring.mark_structural(2);
        ring.mark_structural(7);
        assert_eq!(*first, 1);
        assert_eq!(*second, 2);
        assert_eq!(
            ring.capture(|_, _, _, _, _| panic!("must not fill")),
            Err(PublicationBusy)
        );
        ring.mark_structural(4);
        assert_eq!(ring.cursor, 0, "busy capture retains the cursor");
        drop(first);
        ring.capture(|page, cold, pending, outbound, source| {
            assert!(!cold, "a publication gap does not make a warm page cold");
            assert_eq!(pending.slots().collect::<Vec<_>>(), &[2, 4, 7]);
            assert_eq!(outbound.slots().collect::<Vec<_>>(), &[2, 4, 7]);
            assert_eq!(source, Some(&4));
            *page = 5;
        })
        .expect("released page reusable");
        assert_eq!(ring.cursor, 1);
        assert_eq!(*second, 2);
        assert_eq!(*ring.latest().expect("latest"), 5);
        assert_eq!(*ring.previous().expect("previous endpoint across gap"), 4);
    }

    #[test]
    fn page_unions_accumulate_independently_and_outbound_is_exact() {
        let mut next_page = 0;
        let mut ring = SnapshotRing::new(130, 2, || {
            let page = next_page;
            next_page += 1;
            page
        });
        for tick in 0..4 {
            ring.mark_structural(tick);
            ring.capture(|page, cold, pending, outbound, source| {
                assert_eq!(*page, tick);
                assert!(cold);
                assert_eq!(
                    pending.slots().collect::<Vec<_>>(),
                    (0..=tick).collect::<Vec<_>>()
                );
                assert_eq!(outbound.slots().collect::<Vec<_>>(), &[tick]);
                assert_eq!(source, tick.checked_sub(1).as_ref());
            })
            .expect("warm every payload");
        }
        ring.mark_structural(129);
        ring.mark_structural(64);
        ring.mark_structural(3);
        ring.mark_structural(64);
        ring.capture(|page, cold, pending, outbound, source| {
            assert_eq!(*page, 0, "cursor selects first reusable page");
            assert!(!cold);
            assert_eq!(pending.slots().collect::<Vec<_>>(), &[1, 2, 3, 64, 129]);
            assert_eq!(outbound.slots().collect::<Vec<_>>(), &[3, 64, 129]);
            assert_eq!(source, Some(&3));
            *page = 4;
        })
        .expect("first page refreshed");
        ring.capture(|page, cold, pending, outbound, source| {
            assert_eq!(*page, 1);
            assert!(!cold);
            assert_eq!(pending.slots().collect::<Vec<_>>(), &[2, 3, 64, 129]);
            assert!(outbound.slots().next().is_none());
            assert_eq!(source, Some(&4));
        })
        .expect("second page has its own accumulated union");
    }

    #[test]
    fn component_unions_are_separate_and_structural_changes_refresh_every_component() {
        let mut ring = SnapshotRing::new(130, 2, || ());
        ring.mark_component(1, 129);
        ring.mark_component(0, 64);
        ring.mark_component(0, 3);
        ring.mark_component(1, 3);
        ring.mark_component(0, 64);
        ring.mark_structural(7);
        ring.capture(|(), cold, pending, outbound, source| {
            assert!(cold);
            assert!(source.is_none());
            for dirty in [pending, outbound] {
                assert_eq!(dirty.component_count(), 2);
                assert_eq!(dirty.component_words(0), &[1 << 3, 1, 0]);
                assert_eq!(dirty.component_words(1), &[1 << 3, 0, 2]);
                assert_eq!(dirty.structural_words(), &[1 << 7, 0, 0]);
                assert_eq!(dirty.component_slots(0).collect::<Vec<_>>(), [3, 7, 64]);
                assert_eq!(dirty.component_slots(1).collect::<Vec<_>>(), [3, 7, 129]);
                assert_eq!(dirty.structural_slots().collect::<Vec<_>>(), [7]);
                assert_eq!(dirty.slots().collect::<Vec<_>>(), [3, 7, 64, 129]);
            }
        })
        .expect("capture independent unions");
        ring.mark_component(1, 65);
        ring.capture(|(), _, pending, outbound, _| {
            assert_eq!(pending.component_slots(0).collect::<Vec<_>>(), [3, 7, 64]);
            assert_eq!(
                pending.component_slots(1).collect::<Vec<_>>(),
                [3, 7, 65, 129]
            );
            assert!(outbound.component_slots(0).next().is_none());
            assert_eq!(outbound.component_slots(1).collect::<Vec<_>>(), [65]);
        })
        .expect("only outbound clears on the preceding capture");
    }

    #[test]
    fn batched_changes_merge_separate_components_and_preserve_immediate_marks() {
        let mut ring = SnapshotRing::new(130, 2, || ());
        ring.mark_component(0, 3);
        ring.mark_structural(4);
        ring.accumulate_component(0, 64);
        ring.accumulate_component(1, 129);
        ring.accumulate_component(1, 64);
        ring.accumulate_component(1, 64);
        ring.accumulate_structural(7);
        assert_eq!(ring.outbound.view().slots().collect::<Vec<_>>(), [3, 4]);
        ring.merge_changes();
        assert!(ring.scratch.view().slots().next().is_none());
        ring.capture(|(), _, pending, outbound, _| {
            for dirty in [pending, outbound] {
                assert_eq!(dirty.component_slots(0).collect::<Vec<_>>(), [3, 4, 7, 64]);
                assert_eq!(
                    dirty.component_slots(1).collect::<Vec<_>>(),
                    [4, 7, 64, 129]
                );
                assert_eq!(dirty.structural_slots().collect::<Vec<_>>(), [4, 7]);
            }
        })
        .expect("first merged batch");
        ring.accumulate_component(0, 65);
        ring.merge_changes();
        ring.merge_changes();
        ring.capture(|(), _, pending, outbound, _| {
            assert_eq!(
                pending.component_slots(0).collect::<Vec<_>>(),
                [3, 4, 7, 64, 65]
            );
            assert_eq!(
                pending.component_slots(1).collect::<Vec<_>>(),
                [4, 7, 64, 129]
            );
            assert_eq!(outbound.component_slots(0).collect::<Vec<_>>(), [65]);
            assert!(outbound.component_slots(1).next().is_none());
            assert!(outbound.structural_slots().next().is_none());
        })
        .expect("scratch clears between committed operations");
    }

    #[test]
    fn batched_changes_survive_busy_capture_and_rewind_without_mutating_leases() {
        let mut ring = SnapshotRing::new(130, 2, || 0_u64);
        for value in 1..=2 {
            ring.capture(|page, _, _, _, _| *page = value)
                .expect("first pages");
        }
        let first = ring.previous().expect("held first page");
        let second = ring.latest().expect("held second page");
        for value in 3..=4 {
            ring.capture(|page, _, _, _, _| *page = value)
                .expect("later pages");
        }
        ring.accumulate_component(0, 129);
        ring.accumulate_structural(64);
        ring.merge_changes();
        assert_eq!(
            ring.capture(|_, _, _, _, _| panic!("busy ring")),
            Err(PublicationBusy)
        );
        ring.accumulate_component(1, 7);
        ring.merge_changes();
        ring.reset_timeline();
        assert_eq!(*first, 1);
        assert_eq!(*second, 2);
        drop(first);
        ring.capture(|page, cold, pending, outbound, source| {
            assert!(!cold);
            assert_eq!(source, Some(&4));
            for dirty in [pending, outbound] {
                assert_eq!(dirty.component_slots(0).collect::<Vec<_>>(), [64, 129]);
                assert_eq!(dirty.component_slots(1).collect::<Vec<_>>(), [7, 64]);
            }
            *page = 2;
        })
        .expect("released page receives both merged operations");
        assert_eq!(*second, 2);
        assert!(ring.previous().is_none());
        assert!(ring.scratch.view().slots().next().is_none());
    }

    #[test]
    fn weak_lease_does_not_block_later_reusable_page_or_claim_false_readiness() {
        let mut ring = SnapshotRing::new(0, 0, || 0_u64);
        ring.capture(|page, _, _, _, _| *page = 1)
            .expect("first page");
        let weak = Arc::downgrade(&ring.latest().expect("first lease"));
        ring.capture(|page, _, _, _, _| *page = 2)
            .expect("second page");
        let second = ring.latest().expect("second lease");
        ring.capture(|page, _, _, _, _| *page = 3)
            .expect("third page");
        ring.capture(|page, _, _, _, _| *page = 4)
            .expect("fourth page");
        assert!(!ring.can_capture(), "weak first page must not be selected");
        assert_eq!(
            ring.capture(|_, _, _, _, _| panic!("must not fill")),
            Err(PublicationBusy)
        );
        drop(weak);
        assert!(ring.can_capture());
        ring.capture(|page, _, _, _, _| *page = 5)
            .expect("first page is now reusable");
        assert_eq!(*second, 2);
    }

    #[test]
    fn capture_skips_a_weak_leased_cursor_and_preserves_its_payload() {
        let mut ring = SnapshotRing::new(8, 1, || 0_u64);
        ring.capture(|page, _, _, _, _| *page = 1)
            .expect("first page");
        let weak = Arc::downgrade(&ring.latest().expect("first lease"));
        for value in 2..=4 {
            ring.capture(|page, _, _, _, _| *page = value)
                .expect("later pages");
        }
        assert_eq!(ring.cursor, 0);
        ring.mark_component(0, 6);
        assert!(ring.can_capture(), "a later payload is reusable");
        ring.capture(|page, cold, pending, outbound, source| {
            assert_eq!(*page, 2, "skip weak first page and select second");
            assert!(!cold);
            assert_eq!(pending.component_slots(0).collect::<Vec<_>>(), [6]);
            assert_eq!(outbound.component_slots(0).collect::<Vec<_>>(), [6]);
            assert_eq!(source, Some(&4));
            *page = 5;
        })
        .expect("later reusable page");
        assert_eq!(ring.cursor, 2);
        assert_eq!(*weak.upgrade().expect("weak lease remains valid"), 1);
    }

    #[test]
    fn rewind_retains_diff_source_without_exposing_a_stale_current_endpoint() {
        let mut ring = SnapshotRing::new(8, 2, || 0_u64);
        for value in 1..=4 {
            ring.mark_structural(u32::try_from(value).expect("small fixture"));
            ring.capture(|page, _, _, _, _| *page = value)
                .expect("published page");
        }
        let old = ring.latest().expect("retired source lease");
        ring.mark_structural(4);
        ring.mark_structural(3);
        ring.reset_timeline();
        ring.reset_timeline();
        assert!(!ring.has_latest());
        assert!(ring.latest().is_none());
        assert!(ring.previous().is_none());
        ring.capture(|page, cold, pending, outbound, source| {
            assert!(!cold);
            assert_eq!(pending.slots().collect::<Vec<_>>(), &[2, 3, 4]);
            assert_eq!(outbound.slots().collect::<Vec<_>>(), &[3, 4]);
            assert_eq!(
                source,
                Some(&4),
                "rewind diffs against its retired publication"
            );
            *page = 2;
        })
        .expect("rewound endpoint");
        assert_eq!(*old, 4);
        assert!(
            ring.previous().is_none(),
            "branches are not an adjacent pair"
        );
        ring.capture(|page, _, _, outbound, source| {
            assert!(outbound.slots().next().is_none());
            assert_eq!(source, Some(&2));
            *page = 3;
        })
        .expect("new branch continuation");
        assert_eq!(*ring.previous().expect("new previous"), 2);
    }
}
