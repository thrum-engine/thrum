//! Figure, socket and contact inputs belong to a publication. Each screen still
//! owns its predicted poses, grips, clothes and animation history.
use std::sync::Arc;

use thrum_core::{
    Handle,
    sim::{PublicationPage, PublicationStamp},
};

use crate::{
    Collider3d, Component, Entity, Figure, Socket, physics3d::Shown,
    run::members::PublishedMembers, runtime::PublishedWorld,
};

type Rows<T> = Vec<(Handle, Entity, T)>;

/// One read of a page, available to all local viewers.
#[derive(Default)]
pub(crate) struct FigureInputs {
    figures: Rows<Figure>,
    sockets: Rows<Socket>,
    solids: Rows<Collider3d>,
    fallen: Vec<(Entity, Shown)>,
}

impl FigureInputs {
    pub(crate) fn figures(&self) -> &[(Handle, Entity, Figure)] {
        &self.figures
    }
    pub(crate) fn sockets(&self) -> &[(Handle, Entity, Socket)] {
        &self.sockets
    }
    pub(crate) fn solids(&self) -> &[(Handle, Entity, Collider3d)] {
        &self.solids
    }
    pub(crate) fn fallen(&self) -> &[(Entity, Shown)] {
        &self.fallen
    }
}

#[derive(Default)]
pub(super) struct Cast {
    figures: PublishedMembers<Figure>,
    sockets: PublishedMembers<Socket>,
    solids: PublishedMembers<Collider3d>,
    inputs: Arc<FigureInputs>,
    source: Option<PublicationStamp>,
}

fn read<T: Component>(
    page: &PublicationPage,
    members: &mut PublishedMembers<T>,
    values: &mut Rows<T>,
) {
    values.clear();
    let column = members.update(page);
    values.reserve(members.slots().len());
    for &slot in members.slots() {
        let handle = page.handle(slot).expect("a live member");
        let entity = Entity(page.stable_id(slot).expect("a live identity").0);
        let value = column.current(handle).expect("a member of this column");
        values.push((handle, entity, value.0.clone()));
    }
}

impl Cast {
    pub(super) fn gather(&mut self, world: &PublishedWorld) -> Arc<FigureInputs> {
        let page = &world.page;
        if !self.source.as_ref().is_some_and(|last| last.matches(page)) {
            if Arc::get_mut(&mut self.inputs).is_none() {
                self.inputs = Arc::default();
            }
            let inputs = Arc::get_mut(&mut self.inputs).expect("a private batch");
            read(page, &mut self.figures, &mut inputs.figures);
            inputs.fallen.clear();
            if inputs.figures.is_empty() {
                inputs.sockets.clear();
                inputs.solids.clear();
            } else {
                inputs.figures.sort_unstable_by_key(|row| row.1);
                read(page, &mut self.sockets, &mut inputs.sockets);
                read(page, &mut self.solids, &mut inputs.solids);
                inputs.fallen.extend(
                    world
                        .context
                        .bodies
                        .iter()
                        .filter(|f| f.shown != Shown::Up)
                        .map(|f| (Entity(f.stable), f.shown.clone())),
                );
            }
            self.source = Some(page.stamp());
        }
        Arc::clone(&self.inputs)
    }
}

#[cfg(test)]
mod inspection {
    impl super::Cast {
        pub(crate) fn visits(&self) -> [usize; 3] {
            [
                self.figures.visits(),
                self.sockets.visits(),
                self.solids.visits(),
            ]
        }
    }
}
