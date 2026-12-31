use super::{
    Access, AccessKind, FrameGraph, Pass, PassScope, ResourceDescriptor, ResourceScope,
};
use crate::timing::TimingCategory;
use std::collections::BTreeSet;

#[test]
fn only_a_successful_surface_rebind_transfers_resource_ownership() {
    let graph = || {
        let mut graph = FrameGraph::default();
        let id = graph
            .resource(
                ResourceDescriptor::Buffer {
                    bytes: 4,
                    usage: wgpu::BufferUsages::COPY_DST,
                },
                ResourceScope::Imported { initialized: true },
            )
            .unwrap();
        (graph.compile(1, &BTreeSet::new()).unwrap(), id)
    };
    let (old, first) = graph();
    let (new, second) = graph();
    let mut textures = super::GraphTextures {
        owner: old.owner.clone(),
        slots: Vec::new(),
        resource_slots: vec![None],
    };
    let failed = textures.rebind(&old, &new, |lookup| {
        assert!(lookup.owner.owns(&second));
        assert!(!lookup.owner.owns(&first));
        Err::<(), _>(super::GraphError::SurfacePhase)
    });
    assert!(failed.is_err());
    assert!(textures.lookup().owner.owns(&first));
    textures
        .rebind(&old, &new, |_| Ok::<_, super::GraphError>(()))
        .unwrap();
    assert!(textures.lookup().owner.owns(&second));
    let stale = textures.rebind(&old, &old, |_| Ok::<_, super::GraphError>(()));
    assert!(stale.is_err());
    assert!(textures.lookup().owner.owns(&second));
}

#[test]
fn equal_slots_in_distinct_graphs_cannot_alias() {
    let declare = |graph: &mut FrameGraph| {
        graph
            .resource(
                ResourceDescriptor::Buffer {
                    bytes: 4,
                    usage: wgpu::BufferUsages::COPY_DST,
                },
                ResourceScope::Transient,
            )
            .unwrap()
    };
    let mut graph = FrameGraph::default();
    let own = declare(&mut graph);
    let foreign = declare(&mut FrameGraph::default());
    assert_ne!(own, foreign);
    let pass = |id| Pass {
        name: "write".to_owned(),
        scope: PassScope::Shared,
        pipeline: None,
        accesses: vec![Access::new(id, 0..4, AccessKind::CopyWrite)],
        external_side_effect: true,
        timing: TimingCategory::Transfer,
    };
    graph.pass(pass(own.clone()));
    let compiled = graph.compile(1, &BTreeSet::new()).unwrap();
    assert_eq!(
        compiled.resource_scope(&own),
        Some(ResourceScope::Transient)
    );
    assert_eq!(compiled.resource_scope(&foreign), None);
    graph.pass(pass(foreign));
    assert!(matches!(
        graph.compile(1, &BTreeSet::new()),
        Err(super::GraphError::InvalidRange { pass: 1 })
    ));
}

#[test]
fn attachment_store_follows_the_first_live_consumer_and_overwrite() {
    let mut graph = FrameGraph::default();
    let texture = graph
        .resource(
            ResourceDescriptor::Texture {
                dimension: crate::graph::TextureKind::D2,
                width: 4,
                height: 4,
                layers: 1,
                mips: 1,
                samples: 1,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
            },
            ResourceScope::Transient,
        )
        .expect("valid target");
    for (name, kind) in [
        ("discarded clear", AccessKind::AttachmentClear),
        ("sampled clear", AccessKind::AttachmentClear),
        ("sample", AccessKind::SampledRead),
    ] {
        graph.pass(Pass {
            name: name.into(),
            scope: PassScope::View(1),
            pipeline: None,
            accesses: vec![Access {
                view: None,
                resource: texture.clone(),
                range: 0..1,
                kind,
                store: false,
            }],
            external_side_effect: name == "sample",
            timing: TimingCategory::Effects,
        });
    }
    assert!(matches!(
        graph.compile(1, &BTreeSet::new()),
        Err(super::GraphError::AmbiguousProducer { pass: 2, .. })
    ));
    graph.dependency(1, 2).expect("select sampled clear");
    let compiled = graph.compile(1, &BTreeSet::new()).expect("valid graph");
    assert_eq!(compiled.pass_order, [1, 2]);
    let mut stores = Vec::new();
    for (_, pass) in compiled.pass_bindings() {
        if let Some(ops) = pass.attachment_ops(&texture, 0..1, wgpu::Color::BLACK) {
            stores.push(ops.store);
            assert!(matches!(ops.load, wgpu::LoadOp::Clear(_)));
        }
    }
    assert_eq!(compiled.culled_passes, 1);
    assert_eq!(stores, [wgpu::StoreOp::Store]);
}

#[test]
fn environment_reads_require_every_byte_and_only_the_producers_they_use() {
    use super::GraphError;
    use std::ops::Range;
    let plan = |weather: Range<u64>, read: Range<u64>| {
        let mut graph = FrameGraph::default();
        let buffer = graph
            .resource(
                ResourceDescriptor::Buffer {
                    bytes: 320,
                    usage: wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::UNIFORM
                        | wgpu::BufferUsages::COPY_DST,
                },
                ResourceScope::Transient,
            )
            .unwrap();
        for (name, range, kind) in [
            ("sky", 0..160, AccessKind::StorageWrite),
            ("weather", weather, AccessKind::CopyWrite),
            ("shade", read, AccessKind::UniformRead),
        ] {
            graph.pass(Pass {
                name: name.into(),
                scope: PassScope::View(1),
                pipeline: None,
                accesses: vec![Access::new(buffer.clone(), range, kind)],
                external_side_effect: name == "shade",
                timing: TimingCategory::Effects,
            });
        }
        graph
            .compile(1, &BTreeSet::new())
            .map(|result| result.dependencies)
    };
    assert_eq!(plan(160..320, 0..320).unwrap(), vec![(0, 2), (1, 2)]);
    assert_eq!(plan(160..320, 160..320).unwrap(), vec![(1, 2)]);
    assert_eq!(plan(160..320, 0..160).unwrap(), vec![(0, 2)]);
    assert!(matches!(
        plan(161..320, 0..320),
        Err(GraphError::UninitializedRead { pass: 2, .. })
    ));
    assert!(matches!(
        plan(160..321, 0..320),
        Err(GraphError::InvalidRange { pass: 1 })
    ));
}

#[test]
fn compiled_order_keeps_the_producer_before_its_consumer() {
    let mut graph = FrameGraph::default();
    let buffer = graph
        .resource(
            ResourceDescriptor::Buffer {
                bytes: 16,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            },
            ResourceScope::Transient,
        )
        .expect("buffer");
    for (name, kind) in [
        ("producer", AccessKind::CopyWrite),
        ("consumer", AccessKind::CopyRead),
        ("present", AccessKind::CopyRead),
    ] {
        graph.pass(Pass {
            name: name.into(),
            scope: PassScope::View(1),
            pipeline: None,
            accesses: vec![Access::new(buffer.clone(), 0..16, kind)],
            external_side_effect: name != "producer",
            timing: TimingCategory::Effects,
        });
    }
    let compiled = graph.compile(1, &BTreeSet::new()).expect("valid closure");
    assert_eq!(compiled.dependencies, vec![(0, 1), (0, 2)]);
    assert_eq!(
        compiled
            .pass_bindings()
            .map(|(_, pass)| pass.name.as_ref())
            .collect::<Vec<_>>(),
        ["producer", "consumer", "present"]
    );
}

#[test]
fn later_declared_producer_executes_before_its_live_consumer() {
    let mut graph = FrameGraph::default();
    let buffer = graph
        .resource(
            ResourceDescriptor::Buffer {
                bytes: 16,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            },
            ResourceScope::Transient,
        )
        .expect("buffer");
    for (name, kind, external_side_effect) in [
        ("consumer", AccessKind::CopyRead, true),
        ("producer", AccessKind::CopyWrite, false),
    ] {
        graph.pass(Pass {
            name: name.into(),
            scope: PassScope::View(1),
            pipeline: None,
            accesses: vec![Access::new(buffer.clone(), 0..16, kind)],
            external_side_effect,
            timing: TimingCategory::Effects,
        });
    }
    let compiled = graph.compile(1, &BTreeSet::new()).expect("topology");
    assert_eq!(compiled.pass_order, [1, 0]);
    assert_eq!(compiled.dependencies, [(1, 0)]);
    assert_eq!(
        (compiled.lifetimes[0].first, compiled.lifetimes[0].last),
        (0, 1)
    );
    let visited = compiled
        .pass_bindings()
        .map(|(_, pass)| pass.name.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(visited, ["producer", "consumer"]);
}

#[test]
fn live_outputs_cull_dead_work_and_reuse_disjoint_transients() {
    let mut graph = FrameGraph::default();
    let mut resources = Vec::new();
    for _ in 0..3 {
        resources.push(
            graph
                .resource(
                    ResourceDescriptor::Buffer {
                        bytes: 16,
                        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                    },
                    ResourceScope::Transient,
                )
                .expect("buffer"),
        );
    }
    let write = |name: &str, resource: &super::ResourceId| Pass {
        name: name.into(),
        scope: PassScope::View(1),
        pipeline: None,
        accesses: vec![Access::new(resource.clone(), 0..16, AccessKind::CopyWrite)],
        external_side_effect: false,
        timing: TimingCategory::Effects,
    };
    let read = |name: &str, resource: &super::ResourceId| Pass {
        name: name.into(),
        scope: PassScope::View(1),
        pipeline: None,
        accesses: vec![Access::new(resource.clone(), 0..16, AccessKind::CopyRead)],
        external_side_effect: true,
        timing: TimingCategory::Effects,
    };
    graph.pass(write("dead", &resources[0]));
    graph.pass(write("first", &resources[1]));
    graph.pass(read("first output", &resources[1]));
    graph.pass(write("second", &resources[2]));
    graph.pass(read("second output", &resources[2]));
    let compiled = graph.compile(1, &BTreeSet::new()).expect("live outputs");
    assert_eq!(compiled.culled_passes, 1);
    assert_eq!(compiled.pass_order, [1, 2, 3, 4]);
    assert_eq!(compiled.lifetimes.len(), 2);
    assert_eq!(compiled.transient_slots, 1);
}

#[test]
fn cycle_and_invalid_dependency_refuse_before_execution() {
    let mut graph = FrameGraph::default();
    let a = graph
        .resource(
            ResourceDescriptor::Buffer {
                bytes: 16,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            },
            ResourceScope::Transient,
        )
        .expect("first buffer");
    let b = graph
        .resource(
            ResourceDescriptor::Buffer {
                bytes: 16,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            },
            ResourceScope::Transient,
        )
        .expect("second buffer");
    assert_eq!(
        graph.dependency(0, 0),
        Err(super::GraphError::InvalidDependency)
    );
    for (read, write) in [(&b, &a), (&a, &b)] {
        graph.pass(Pass {
            name: "cycle".into(),
            scope: PassScope::View(1),
            pipeline: None,
            accesses: vec![
                Access::new(read.clone(), 0..16, AccessKind::CopyRead),
                Access::new(write.clone(), 0..16, AccessKind::CopyWrite),
            ],
            external_side_effect: read == &b,
            timing: TimingCategory::Effects,
        });
    }
    assert_eq!(
        graph.compile(1, &BTreeSet::new()).unwrap_err(),
        super::GraphError::DependencyCycle
    );
}

#[test]
fn persistent_identity_cannot_name_a_second_resource_or_history_pair() {
    let mut graph = FrameGraph::default();
    let descriptor = ResourceDescriptor::Buffer {
        bytes: 16,
        usage: wgpu::BufferUsages::STORAGE,
    };
    let persistent = ResourceScope::Persistent {
        owner: 7,
        epoch: 1,
        initialized: false,
    };
    let history = ResourceScope::History {
        owner: 7,
        epoch: 1,
        initialized: false,
    };
    graph
        .resource(descriptor.clone(), persistent)
        .expect("first retained owner");
    for scope in [persistent, history] {
        assert!(matches!(
            graph.resource(descriptor.clone(), scope),
            Err(super::GraphError::DuplicatePersistentOwner { owner: 7 })
        ));
    }
    let mut other = FrameGraph::default();
    other
        .resource(descriptor.clone(), history)
        .expect("first history side");
    other
        .resource(descriptor, history)
        .expect("the same history owner has two physical sides");
}

#[test]
fn persistent_history_write_is_live_and_stored_for_the_next_frame() {
    let mut graph = FrameGraph::default();
    let history = graph
        .resource(
            ResourceDescriptor::Texture {
                dimension: crate::graph::TextureKind::D2,
                width: 4,
                height: 4,
                layers: 1,
                mips: 1,
                samples: 1,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            },
            ResourceScope::Persistent {
                owner: 7,
                epoch: 2,
                initialized: false,
            },
        )
        .expect("history texture");
    graph.pass(Pass {
        name: "history publish".into(),
        scope: PassScope::View(1),
        pipeline: None,
        accesses: vec![Access {
            view: None,
            resource: history.clone(),
            range: 0..1,
            kind: AccessKind::AttachmentClear,
            store: false,
        }],
        external_side_effect: false,
        timing: TimingCategory::Effects,
    });
    let compiled = graph.compile(1, &BTreeSet::new()).expect("history root");
    assert_eq!(compiled.pass_order, [0]);
    assert_eq!(compiled.culled_passes, 0);
    let ops = compiled
        .pass_bindings()
        .next()
        .expect("history pass")
        .1
        .attachment_ops(&history, 0..1, wgpu::Color::BLACK)
        .expect("history attachment");
    assert_eq!(ops.store, wgpu::StoreOp::Store);
}

#[test]
fn history_pair_reads_prior_side_and_publishes_alternate_without_aliasing() {
    let mut graph = FrameGraph::default();
    let descriptor = ResourceDescriptor::Buffer {
        bytes: 80,
        usage: wgpu::BufferUsages::STORAGE,
    };
    let scope = ResourceScope::History {
        owner: 7,
        epoch: 2,
        initialized: true,
    };
    let prior = graph
        .resource(descriptor.clone(), scope)
        .expect("prior side");
    let next = graph.resource(descriptor, scope).expect("next side");
    let read = graph.pass(Pass {
        name: "consume prior transform".into(),
        scope: PassScope::View(1),
        pipeline: None,
        accesses: vec![Access::new(prior.clone(), 0..80, AccessKind::StorageRead)],
        external_side_effect: false,
        timing: TimingCategory::Effects,
    });
    let publish = graph.pass(Pass {
        name: "publish next transform".into(),
        scope: PassScope::View(1),
        pipeline: None,
        accesses: vec![Access::new(next.clone(), 0..80, AccessKind::StorageWrite)],
        external_side_effect: false,
        timing: TimingCategory::Effects,
    });
    graph.dependency(read, publish).expect("history order");
    let compiled = graph.compile(1, &BTreeSet::new()).expect("history closure");
    assert_eq!(compiled.pass_order, [read, publish]);
    assert_eq!(compiled.dependencies, [(read, publish)]);
    assert!(
        compiled
            .lifetimes
            .iter()
            .all(|item| item.transient_slot.is_none())
    );
    assert_eq!(graph.scope(&prior), Some(scope));
    assert_eq!(graph.scope(&next), Some(scope));
}

#[test]
fn published_motion_does_not_force_unused_depth_to_store() {
    let mut graph = FrameGraph::default();
    let texture = |graph: &mut FrameGraph, format| {
        graph
            .resource(
                ResourceDescriptor::Texture {
                    dimension: crate::graph::TextureKind::D2,
                    width: 4,
                    height: 4,
                    layers: 1,
                    mips: 1,
                    samples: 1,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                },
                ResourceScope::Transient,
            )
            .expect("attachment")
    };
    let motion = texture(&mut graph, wgpu::TextureFormat::Rg16Float);
    let depth = texture(&mut graph, wgpu::TextureFormat::Depth32Float);
    graph.pass(Pass {
        name: "published motion with local depth".into(),
        scope: PassScope::View(1),
        pipeline: None,
        accesses: [(&motion, true), (&depth, false)]
            .map(|(resource, store)| Access {
                view: None,
                resource: resource.clone(),
                range: 0..1,
                kind: AccessKind::AttachmentClear,
                store,
            })
            .into(),
        external_side_effect: true,
        timing: TimingCategory::Effects,
    });
    let compiled = graph.compile(1, &BTreeSet::new()).expect("frame output");
    let pass = compiled.pass_bindings().next().expect("render pass").1;
    assert_eq!(
        pass.attachment_ops(&motion, 0..1, wgpu::Color::BLACK)
            .expect("motion ops")
            .store,
        wgpu::StoreOp::Store
    );
    assert_eq!(
        pass.attachment_ops(&depth, 0..1, 0.0)
            .expect("depth ops")
            .store,
        wgpu::StoreOp::Discard
    );
}

#[test]
fn explicit_prerequisite_survives_culling_with_its_output() {
    let mut graph = FrameGraph::default();
    let pass = |name: &str, external_side_effect| Pass {
        name: name.into(),
        scope: PassScope::View(1),
        pipeline: None,
        accesses: Vec::new(),
        external_side_effect,
        timing: TimingCategory::Effects,
    };
    let prerequisite = graph.pass(pass("prerequisite", false));
    graph.pass(pass("unrelated", false));
    let output = graph.pass(pass("output", true));
    graph
        .dependency(prerequisite, output)
        .expect("valid prerequisite");
    let compiled = graph
        .compile(1, &BTreeSet::new())
        .expect("live prerequisite");
    assert_eq!(compiled.pass_order, [prerequisite, output]);
    assert_eq!(compiled.culled_passes, 1);
    assert_eq!(compiled.dependencies, [(prerequisite, output)]);
    let recorded = compiled
        .pass_bindings()
        .map(|(_, pass)| pass.name.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(recorded, ["prerequisite", "output"]);
}

#[test]
fn selecting_an_older_writer_requires_moving_later_writes_after_the_read() {
    let mut graph = FrameGraph::default();
    let buffer = graph
        .resource(
            ResourceDescriptor::Buffer {
                bytes: 16,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            },
            ResourceScope::Transient,
        )
        .expect("buffer");
    for (name, kind, external_side_effect) in [
        ("first write", AccessKind::CopyWrite, false),
        ("second write", AccessKind::CopyWrite, true),
        ("read first", AccessKind::CopyRead, true),
    ] {
        graph.pass(Pass {
            name: name.into(),
            scope: PassScope::View(1),
            pipeline: None,
            accesses: vec![Access::new(buffer.clone(), 0..16, kind)],
            external_side_effect,
            timing: TimingCategory::Effects,
        });
    }
    graph.dependency(0, 2).expect("select first writer");
    assert_eq!(
        graph.compile(1, &BTreeSet::new()).unwrap_err(),
        super::GraphError::AmbiguousProducer {
            pass: 2,
            resource: buffer.clone(),
        }
    );
    graph.dependency(2, 1).expect("read before second writer");
    let compiled = graph
        .compile(1, &BTreeSet::new())
        .expect("ordered versions");
    assert_eq!(compiled.pass_order, [0, 2, 1]);
}
