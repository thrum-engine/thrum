use super::super::pass::{COMPOSE, TRACE, declaration};
use super::{
    Gpu,
    kernel::{FILL, LIGHT, OVERLAY, SHADOW},
};
use crate::passes::{access, compute, volume_texture};
use thrum_render::{
    contribution::{AfterOpaqueKind, EffectCadence, EffectGraph, SunPathResources},
    graph::{AccessKind as A, ResourceDescriptor as D, ResourceScope as S},
};

pub(super) fn assemble(gpu: &Gpu) -> EffectGraph {
    let mut graph = EffectGraph::default();
    let mut texture = |tex: &wgpu::Texture| {
        let index = graph.resources.len();
        let desc = if tex.dimension() == wgpu::TextureDimension::D3 {
            volume_texture(tex)
        } else {
            D::of_texture(tex)
        };
        graph.resources.push((
            desc,
            S::Persistent {
                owner: index as u64,
                epoch: gpu.generation,
                initialized: false,
            },
        ));
        index
    };
    let bank = texture(&gpu.density);
    let lit = texture(&gpu.lighting);
    let shallow = texture(&gpu.shallow_density);
    let bright = texture(&gpu.shallow_lighting);
    let ground = texture(&gpu.ground);
    let cube = texture(&gpu.overlay);
    let transport = texture(&gpu.transport[0]);
    let depth = texture(&gpu.transport[1]);
    let ice = graph.resources.len();
    graph
        .resources
        .push((D::of_texture(&gpu.ice), S::Imported { initialized: true }));
    let noise = graph.resources.len();
    graph.resources.push(gpu.noise.resource());
    let mut buffer = |b: &wgpu::Buffer, kind| {
        let index = graph.resources.len();
        graph.resources.push((
            D::Buffer {
                bytes: b.size(),
                usage: b.usage(),
            },
            S::Imported { initialized: true },
        ));
        access(index, kind, b.size())
    };
    let params = buffer(&gpu.params, A::UniformRead);
    let source = buffer(&gpu.parcels, A::StorageRead);
    let bins = buffer(&gpu.indices, A::StorageRead);
    let mapping = buffer(&gpu.mapping, A::UniformRead);
    let view = buffer(&gpu.view, A::UniformRead);
    let shower = graph.resources.len();
    let size = gpu.shower_light.size();
    graph.resources.push((
        D::Buffer {
            bytes: size,
            usage: gpu.shower_light.usage(),
        },
        S::Persistent {
            owner: shower as u64,
            epoch: gpu.generation,
            initialized: false,
        },
    ));
    let write = |i| access(i, A::StorageWrite, 1);
    let read = |i| access(i, A::SampledRead, 1);
    graph.passes.push(compute(
        FILL,
        vec![
            params.clone(),
            source,
            bins,
            gpu.noise.read(noise),
            write(bank),
            write(shallow),
        ],
    ));
    graph.passes.push(compute(
        SHADOW,
        vec![
            params.clone(),
            read(bank),
            read(shallow),
            read(ice),
            write(ground),
        ],
    ));
    let mut light = vec![
        params.clone(),
        read(bank),
        read(shallow),
        read(ground),
        read(ice),
        write(lit),
        write(bright),
    ];
    if let Some(cells) = gpu.light.scratch() {
        // Allocated once. A solve overwrites every cell before
        // reading it, including after a quality change.
        let i = graph.resources.len();
        graph.resources.push((
            D::Buffer {
                bytes: cells.size(),
                usage: cells.usage(),
            },
            S::Persistent {
                owner: i as u64,
                epoch: gpu.generation,
                initialized: true,
            },
        ));
        light.push(access(i, A::StorageReadWrite, cells.size()));
    }
    graph.passes.push(compute(LIGHT, light));
    graph.sun_paths.push(SunPathResources {
        optical_depth: ground,
        mapping: mapping.resource,
    });
    graph.opaque_reads.extend([read(ground), mapping.clone()]);
    graph.sky_overlays.push(cube);
    graph.passes.push(compute(
        OVERLAY,
        vec![
            params.clone(),
            read(lit),
            read(bright),
            read(bank),
            gpu.noise.read(noise),
            read(ice),
            access(cube, A::StorageWrite, 6),
        ],
    ));
    if let Some(mist) = &gpu.mist {
        mist.declare(&mut graph, gpu.generation, read(ground), mapping);
    }
    let mut trace = declaration(
        TRACE,
        AfterOpaqueKind::Compute,
        vec![
            params,
            view.clone(),
            read(lit),
            read(bright),
            read(bank),
            gpu.noise.read(noise),
            read(ice),
            write(transport),
            write(depth),
            access(shower, A::StorageWrite, size),
        ],
    );
    let mut compose = declaration(
        COMPOSE,
        AfterOpaqueKind::Render,
        vec![
            view,
            read(transport),
            read(depth),
            access(shower, A::UniformRead, size),
        ],
    );
    trace.cadence = EffectCadence::Skippable;
    compose.cadence = EffectCadence::Skippable;
    graph.after_opaque.extend([trace, compose]);
    graph
}
