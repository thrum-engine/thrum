//! Detached capacity preparation. Snapshot only immutable bindings and
//! replacement recipes. The live contribution can still advance before
//! publication, including while a candidate is discarded.
use super::{WaterWorldState, mirror_bindings::Bindings};
use crate::{optics::mirror::Mirrors, overlay::depth::Depth, underwater::history::History};
use thrum_render::{
    contribution::{
        EffectGraph, ExtentResizeJob, FeatureEntry, SecondaryResize, SecondaryResizeJob,
    },
    graph::{AccessKind, ResourceDescriptor},
};

// Both the coverage and overlay late passes own one storage write.
// Keep resource identity and all readers, replacing only its dimensions.
fn target(graph: &mut EffectGraph, index: usize, descriptor: ResourceDescriptor) {
    let output = graph.after_opaque[index]
        .accesses
        .iter()
        .find(|a| a.kind == AccessKind::StorageWrite)
        .expect("water image writer");
    graph.resources[output.resource].0 = descriptor;
}

/// The job publishes only the replacements it prepared. The caller owns
/// access to the current world and refreshes the report after installation.
pub(crate) struct Replacement {
    graph: EffectGraph,
    group: Option<wgpu::BindGroup>,
    surface: Option<Bindings>,
    mirrors: Option<Mirrors>,
    film_group: Option<wgpu::BindGroup>,
    film: Option<Bindings>,
    lens: Option<(History, wgpu::BindGroup, Option<wgpu::BindGroup>)>,
    overlay: Option<(Depth, wgpu::BindGroup)>,
    layer: Option<Bindings>,
}

impl Replacement {
    pub(crate) fn install(self, state: &mut WaterWorldState) {
        let Self {
            graph,
            group,
            surface,
            mirrors,
            film_group,
            film,
            lens,
            overlay,
            layer,
        } = self;
        state.view_epoch = std::sync::Arc::new(());
        state.roster.graph = graph;
        if let Some(group) = group {
            state.surface_bindings = surface;
            state.group = group;
            if let Some(pattern) = &mut state.pattern {
                pattern.bound = None;
            }
        }
        if let Some(mirrors) = mirrors {
            state.mirrors = Some(mirrors);
            state.film_group = film_group;
            state.film_mirror_bindings = film;
        }
        if let Some((history, writer, reader)) = lens {
            if let Some(group) = reader {
                state.glass.as_mut().expect("glass").install_reader(group);
            }
            state.lens_history = Some(history);
            state.lens_cut.as_mut().expect("cut").install_writer(writer);
        }
        if let Some((depth, group)) = overlay {
            state.overlay_depth = Some(depth);
            state.overlay_inputs = Some(group);
            state.overlay_bindings = layer;
        }
    }
}

pub(crate) fn mirrors<T: FeatureEntry>(
    state: &WaterWorldState,
    publish: fn(&mut T, Replacement),
) -> Option<SecondaryResizeJob> {
    let job = job(state, None, true, publish)?;
    Some(Box::new(move |slots| job(Some(slots))))
}

pub(crate) fn job<T: FeatureEntry>(
    state: &WaterWorldState,
    extent: Option<[u32; 2]>,
    secondary: bool,
    publish: fn(&mut T, Replacement),
) -> Option<ExtentResizeJob> {
    let mirrors = state.mirrors.as_ref().filter(|_| secondary).map(|m| {
        (
            state
                .roster
                .position(super::WaterDrawKey::Mirror)
                .expect("mirror pass"),
            m.resize(),
        )
    });
    let lens = state
        .lens_history
        .as_ref()
        .zip(extent)
        .filter(|(h, e)| h.needs_capacity(*e))
        .map(|(h, e)| {
            (
                state
                    .roster
                    .position(super::WaterDrawKey::LensResolve)
                    .expect("resolve"),
                h.resize(e),
                state.lens_cut.as_ref().expect("cut").resize_writer(),
                state.glass.as_ref().map(super::Glass::resize_reader),
            )
        });
    let overlay = state
        .overlay_depth
        .as_ref()
        .zip(extent)
        .filter(|(d, e)| d.needs_capacity(*e))
        .map(|(d, e)| {
            (
                state
                    .roster
                    .position(super::WaterDrawKey::OverlayDepth)
                    .expect("overlay pass"),
                d.resize(e),
            )
        });
    if mirrors.is_none() && lens.is_none() && overlay.is_none() {
        return None;
    }
    let mut graph = state.graph();
    // These attachments have fixed world resolution. A replacement
    // graph must still lend every rung and the column pass their views.
    let targets = state.draw_targets();
    let mut surface = state.surface_bindings.clone();
    let mut film = state.film_mirror_bindings.clone();
    let mut layer = state.overlay_bindings.clone();
    Some(Box::new(move |slots| {
        let mirrors = if let Some((index, prepare)) = mirrors {
            let m = prepare(slots.expect("replacement mirrors"))?;
            m.resize_graph(&mut graph, index);
            surface
                .as_mut()
                .expect("mirror surface")
                .replace(m.entries());
            if let Some(fields) = &mut film {
                fields.replace(m.entries());
            }
            Some(m)
        } else {
            None
        };
        let lens = lens.map(|(index, prepare, bind, glass)| {
            let fields = surface.as_mut().expect("lens fields");
            let history = prepare(&fields.device);
            target(&mut graph, index, history.descriptor());
            fields.replace(history.entries());
            let writer = bind(&fields.device, &history);
            let reader = glass.map(|read| read(&fields.device, &history));
            (history, writer, reader)
        });
        let overlay = overlay.map(|(index, prepare)| {
            let fields = layer.as_mut().expect("overlay fields");
            let depth = prepare(&fields.device);
            target(&mut graph, index, depth.descriptor());
            fields.replace([depth.entry()]);
            let group = fields.bind("water overlay inputs");
            (depth, group)
        });
        let group = (mirrors.is_some() || lens.is_some())
            .then(|| surface.as_ref().expect("fields").bind("water field"));
        let film_group = mirrors
            .as_ref()
            .and(film.as_ref())
            .map(|b| b.bind("standing film field"));
        let ready = Replacement {
            graph: graph.clone(),
            group,
            surface,
            mirrors,
            film_group,
            film,
            lens,
            overlay,
            layer,
        };
        Ok(
            SecondaryResize::new(graph, move |owner| publish(owner, ready))
                .with_effect_draw_targets(targets),
        )
    }))
}
