//! Advance only the published figure inputs of the selected viewer.
//! The world can be on a different worker throughout this operation.
use super::{
    hands::Holding,
    host::{Noted, Picture},
};
use crate::{
    Collider3d, Entity, Figure, Model, Socket, definition::clip::Name, frame::look::Looks,
    physics3d::Shown as Fell,
};
use thrum_core::Handle;
impl crate::presentation::driver::FrameDriver<'_> {
    /// Note what every figure did at the tick just committed.
    pub(in crate::game) fn sample_figures(&mut self) {
        let page = &self.published().current().page;
        if self
            .screen()
            .figures
            .sampled
            .as_ref()
            .is_some_and(|known| known.matches(page))
        {
            return;
        }
        let stamp = page.stamp();
        let inputs = self.figure_inputs();
        self.screen_mut().figures.sampled = Some(stamp);
        self.tell_figures(inputs.figures(), inputs.sockets());
        self.walk_figures(
            inputs.figures(),
            inputs.solids(),
            inputs.sockets(),
            inputs.fallen(),
        );
    }

    fn tell_figures(
        &mut self,
        found: &[(Handle, Entity, Figure)],
        sockets: &[(Handle, Entity, Socket)],
    ) {
        let mut faults = Vec::new();
        for (handle, _, figure) in found {
            let Some(model) = self.placed().read::<Model>(*handle) else {
                continue;
            };
            faults.extend(self.screen_mut().figures.fault(&model));
            let named = figure.does().named();
            if !named.is_empty() {
                faults.extend(self.screen_mut().figures.stray(&model, &named));
            }
        }
        let context = std::sync::Arc::clone(&self.published().current().context);
        for body in &context.bodies {
            let entity = Entity(body.stable);
            let handle = body.handle;
            let limbs = Name {
                id: body.limbs,
                label: body.label,
            };
            if found.binary_search_by_key(&entity, |row| row.1).is_err() {
                faults.extend(self.screen_mut().figures.nobody(limbs));
            } else if let Some(model) = self.placed().read::<Model>(handle) {
                let named = [("LIMBS of a Ragdoll", limbs)];
                faults.extend(self.screen_mut().figures.stray(&model, &named));
            }
        }
        for (_, entity, socket) in sockets {
            let standing = self.placed();
            let figure = standing.parent(*entity);
            let handle = figure.and_then(|figure| standing.handle(figure));
            if let Some(model) = handle.and_then(|handle| standing.read::<Model>(handle)) {
                let named = [("socket", socket.name)];
                faults.extend(self.screen_mut().figures.stray(&model, &named));
            }
        }
        for fault in faults {
            let line = fault.to_string();
            if self.hosted() {
                crate::notice::say(&line);
            }
            self.screen_mut().diagnostics.push(line);
        }
    }
}

impl crate::presentation::driver::FrameDriver<'_> {
    /// The host of this game's figures, made when the first one is seen.
    fn walk_figures(
        &mut self,
        found: &[(Handle, Entity, Figure)],
        colliders: &[(Handle, Entity, Collider3d)],
        sockets: &[(Handle, Entity, Socket)],
        fallen: &[(Entity, Fell)],
    ) {
        let figures = &mut self.screen_mut().figures;
        if figures.host.is_none() {
            if found.is_empty() {
                return;
            }
            figures.ensure_host();
        }
        let Some(mut host) = figures.host.take() else {
            return;
        };
        let rate = self.rate();
        #[expect(clippy::cast_precision_loss, reason = "a rate is a small number")]
        let seconds = 1.0 / rate as f32;
        let holding = self.holding(found, sockets);
        host.sample(Noted {
            standing: self.placed(),
            found,
            colliders,
            holding: &holding,
            fallen,
            seconds,
            rate,
        });
        self.screen_mut().figures.host = Some(host);
    }

    /// What the figures hold at the tick just committed.
    fn holding(
        &self,
        found: &[(Handle, Entity, Figure)],
        sockets: &[(Handle, Entity, Socket)],
    ) -> Holding {
        let picture = self.published();
        if sockets.is_empty() {
            return Holding::default();
        }
        let page = self
            .screen()
            .standing(&picture.current().context, picture.slots());
        let walks = |entity: Entity| {
            let known = found.binary_search_by_key(&entity, |found| found.1);
            known.is_ok()
        };
        Holding::new(sockets, page, walks)
    }

    /// Bring every figure to the picture's moment and pose it.
    pub(crate) fn draw_figures(
        &mut self,
        page: &thrum_core::sim::PublicationPage,
        alpha: f32,
        dt: f32,
        viewport: Option<[f32; 2]>,
    ) {
        // A world that was handed over whole, as a match hands one, has had no tick here yet.
        if !self
            .screen()
            .figures
            .sampled
            .as_ref()
            .is_some_and(|known| known.matches(page))
        {
            self.sample_figures();
        }
        let Some(mut host) = self.screen_mut().figures.host.take() else {
            return;
        };
        // The renderer lends its gaits from its second picture on. Until then, and in a test, they
        // come from the store.
        #[cfg(not(target_arch = "wasm32"))]
        host.read_gaits(
            &self.screen().figures.models,
            self.asset_cache(),
            !self.hosted(),
        );
        let mut turning = std::mem::take(&mut self.screen_mut().looks.get_mut().poses.turning);
        let seen = self.screen().view3d.zip(viewport.map(|[_, height]| height));
        let picture = Picture {
            showing: self.placed().showing(alpha, None),
            dt,
            seen,
        };
        host.advance(picture, &mut turning);
        self.screen_mut().looks.get_mut().poses.turning = turning;
        let looks: std::cell::Ref<'_, Looks> = self.screen().looks.borrow();
        host.pose(self.placed().showing(alpha, Some(&looks.poses)));
        drop(looks);
        host.export(self.screen_mut().looks.get_mut());
        self.screen_mut().figures.host = Some(host);
    }
}
