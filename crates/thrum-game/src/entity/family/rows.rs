//! Which positions in the live directory need a hierarchy or visibility check.
use super::Tree;
use crate::Entity;
use thrum_core::Handle;

struct HierarchyRow {
    index: usize,
    attached: bool,
    hidden: bool,
}

/// Sparse positions in the spawn-ordered live list, shared by a rule's queries.
#[derive(Default)]
pub(crate) struct HierarchyRows {
    /// The stamp of the tree that the rows are of.
    ready: Option<u64>,
    rows: Vec<HierarchyRow>,
}

impl HierarchyRows {
    pub(crate) fn invalidate(&mut self) {
        self.ready = None;
    }

    pub(crate) fn prepare(&mut self, entities: &[(Entity, Handle)], tree: &Tree) {
        if self.ready != Some(tree.stamp()) {
            self.rebuild(entities, tree, true);
            self.ready = Some(tree.stamp());
        }
    }

    pub(crate) fn rebuild(
        &mut self,
        entities: &[(Entity, Handle)],
        tree: &Tree,
        index_children: bool,
    ) {
        self.rows.clear();
        let mut attached = tree
            .attached_entities()
            .take_while(|_| index_children)
            .peekable();
        let mut hidden = tree.hidden_entities().peekable();
        loop {
            let entity = match (attached.peek(), hidden.peek()) {
                (Some(&left), Some(&right)) => left.min(right),
                (Some(&only), None) | (None, Some(&only)) => only,
                (None, None) => break,
            };
            let attached = attached.next_if_eq(&entity).is_some();
            let hidden = hidden.next_if_eq(&entity).is_some();
            if let Ok(index) = entities.binary_search_by_key(&entity, |row| row.0) {
                self.rows.push(HierarchyRow {
                    index,
                    attached,
                    hidden,
                });
            }
        }
    }

    pub(crate) fn visit(
        &self,
        entities: &[(Entity, Handle)],
        mask: u8,
        mut visit: impl FnMut(&[(Entity, Handle)], bool, bool),
    ) {
        let mut start = 0;
        for &HierarchyRow {
            index,
            attached,
            hidden,
        } in &self.rows
        {
            if mask & 1 != 0 && start < index {
                visit(&entities[start..index], false, false);
            }
            if mask & if hidden { 2 } else { 1 } != 0 {
                visit(&entities[index..=index], attached, hidden);
            }
            start = index + 1;
        }
        if mask & 1 != 0 && start < entities.len() {
            visit(&entities[start..], false, false);
        }
    }
}
