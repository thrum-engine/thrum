//! One checked development edit carried into a candidate.
use std::sync::Arc;
#[derive(Clone)]
pub(crate) enum WorldEdit {
    Component(
        crate::Entity,
        Arc<dyn crate::definition::column::PreparedComponent>,
        Vec<String>,
    ),
    Resource(crate::data::value::ValueRef, Vec<String>),
    Spawn(Arc<crate::prefab::Prepared>),
    Despawn(crate::Entity),
}

impl WorldEdit {
    pub(crate) fn layer_names(&self) -> &[String] {
        match self {
            Self::Component(_, _, layers) | Self::Resource(_, layers) => layers,
            Self::Spawn(_) | Self::Despawn(_) => &[],
        }
    }
}
