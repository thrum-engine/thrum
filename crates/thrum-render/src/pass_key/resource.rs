//! Tokens for graph-local pass resources. Compiled views keep the issuing graph's
//! identity, so an equal slot from a different graph can never select its storage.

use std::sync::Arc;

/// A graph-local resource identity. Constructed only by its owning graph.
#[derive(Clone, Debug)]
pub struct ResourceId {
    index: usize,
    owner: Arc<()>,
}
impl PartialEq for ResourceId {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && Arc::ptr_eq(&self.owner, &other.owner)
    }
}
impl Eq for ResourceId {}

impl ResourceId {
    pub(crate) fn index(&self) -> usize {
        self.index
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ResourceIds(Arc<()>);

impl ResourceIds {
    pub(crate) fn at(&self, index: usize) -> ResourceId {
        ResourceId {
            index,
            owner: Arc::clone(&self.0),
        }
    }

    pub(crate) fn same_graph(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn owns(&self, resource: &ResourceId) -> bool {
        Arc::ptr_eq(&self.0, &resource.owner)
    }
}
