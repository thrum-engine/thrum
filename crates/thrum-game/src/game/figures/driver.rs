//! Advance only the published figure inputs of the selected viewer.
//! The world can be on a different worker throughout this operation.
use super::{
    hands::Holding,
    host::{Noted, Picture},
};
use crate::{
    Collider3d, Entity, Figure, Model, Socket, definition::clip::Name, physics3d::Shown as Fell,
};
use thrum_core::Handle;

impl super::Figures {
    /// Mark every publication once. Only bind placements when a body
    /// needs advancing or a figure, socket or ragdoll needs checking.
    pub(crate) fn begin_sample(
        &mut self,
        page: &thrum_core::sim::PublicationPage,
        bodies: &[crate::ids::model::BodyPose],
        gather: impl FnOnce() -> std::sync::Arc<crate::presentation::FigureInputs>,
    ) -> Option<std::sync::Arc<crate::presentation::FigureInputs>> {
        if self
            .sampled
            .as_ref()
            .is_some_and(|known| known.matches(page))
        {
            return None;
        }
        let inputs = gather();
        self.sampled = Some(page.stamp());
        (self.host.is_some()
            || !inputs.figures().is_empty()
            || !inputs.sockets().is_empty()
            || !bodies.is_empty())
        .then_some(inputs)
    }
}

impl super::FigureFrame<'_> {
    pub(crate) fn sample(
        mut self,
        inputs: &crate::presentation::FigureInputs,
        bodies: &[crate::ids::model::BodyPose],
        rate: u32,
        hosted: bool,
    ) {
        self.tell_figures(inputs.figures(), inputs.sockets(), bodies, hosted);
        self.walk_figures(
            inputs.figures(),
            inputs.solids(),
            inputs.sockets(),
            inputs.fallen(),
            rate,
        );
    }

    fn tell_figures(
        &mut self,
        found: &[(Handle, Entity, Figure)],
        sockets: &[(Handle, Entity, Socket)],
        bodies: &[crate::ids::model::BodyPose],
        hosted: bool,
    ) {
        let mut faults = Vec::new();
        for (handle, _, figure) in found {
            let Some(model) = self.standing.read::<Model>(*handle) else {
                continue;
            };
            faults.extend(self.figures.fault(&model));
            let named = figure.does().named();
            if !named.is_empty() {
                faults.extend(self.figures.stray(&model, &named));
            }
        }
        for body in bodies {
            let entity = Entity(body.stable);
            let handle = body.handle;
            let limbs = Name {
                id: body.limbs,
                label: body.label,
            };
            if found.binary_search_by_key(&entity, |row| row.1).is_err() {
                faults.extend(self.figures.nobody(limbs));
            } else if let Some(model) = self.standing.read::<Model>(handle) {
                let named = [("LIMBS of a Ragdoll", limbs)];
                faults.extend(self.figures.stray(&model, &named));
            }
        }
        for (_, entity, socket) in sockets {
            let standing = self.standing;
            let figure = standing.parent(*entity);
            let handle = figure.and_then(|figure| standing.handle(figure));
            if let Some(model) = handle.and_then(|handle| standing.read::<Model>(handle)) {
                let named = [("socket", socket.name)];
                faults.extend(self.figures.stray(&model, &named));
            }
        }
        for fault in faults {
            let line = fault.to_string();
            if hosted {
                crate::notice::say(&line);
            }
            self.diagnostics.push(line);
        }
    }
}

impl super::FigureFrame<'_> {
    /// The host of this game's figures, made when the first one is seen.
    fn walk_figures(
        &mut self,
        found: &[(Handle, Entity, Figure)],
        colliders: &[(Handle, Entity, Collider3d)],
        sockets: &[(Handle, Entity, Socket)],
        fallen: &[(Entity, Fell)],
        rate: u32,
    ) {
        if self.figures.host.is_none() {
            if found.is_empty() {
                return;
            }
            self.figures.ensure_host();
        }
        let Some(host) = &mut self.figures.host else {
            return;
        };
        #[expect(clippy::cast_precision_loss, reason = "a rate is a small number")]
        let seconds = 1.0 / rate as f32;
        let holding = Self::holding(self.standing, found, sockets);
        host.sample(Noted {
            standing: self.standing,
            found,
            colliders,
            holding: &holding,
            fallen,
            seconds,
            rate,
        });
    }

    /// What the figures hold at the tick just committed.
    fn holding(
        page: crate::frame::standing::Standing<'_>,
        found: &[(Handle, Entity, Figure)],
        sockets: &[(Handle, Entity, Socket)],
    ) -> Holding {
        if sockets.is_empty() {
            return Holding::default();
        }
        let walks = |entity: Entity| {
            let known = found.binary_search_by_key(&entity, |found| found.1);
            known.is_ok()
        };
        Holding::new(sockets, page, walks)
    }

    /// Bring every figure to the picture's moment and pose it.
    pub(crate) fn draw(
        self,
        alpha: f32,
        dt: f32,
        viewport: Option<[f32; 2]>,
        #[cfg(not(target_arch = "wasm32"))] cache: &thrum_animation::AssetCache,
        #[cfg(not(target_arch = "wasm32"))] hosted: bool,
    ) {
        let Some(host) = &mut self.figures.host else {
            return;
        };
        // Until the renderer lends its gaits, and in a test, they come from the store.
        #[cfg(not(target_arch = "wasm32"))]
        host.read_gaits(&self.figures.models, cache, !hosted);
        let picture = Picture {
            showing: self.standing.showing(alpha, None),
            dt,
            seen: self.view.zip(viewport.map(|[_, height]| height)),
        };
        host.advance(picture, &mut self.looks.poses.turning);
        host.pose(self.standing.showing(alpha, Some(&self.looks.poses)));
        host.export(self.looks);
    }
}
