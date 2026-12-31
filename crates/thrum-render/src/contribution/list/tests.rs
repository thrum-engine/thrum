//! The list stands in front of its members, so a hook it leaves to the trait's default
//! never reaches them. A probe behind it records the hooks that arrive.
use super::*;
use crate::contribution::{FeatureEffects as _, FeatureQuality as _};
use std::sync::{Arc, Mutex};

type Seen = Arc<Mutex<Vec<&'static str>>>;

fn member_graph() -> EffectGraph {
    use super::super::{EffectCadence, EffectPass};
    use crate::graph::{ResourceDescriptor, ResourceScope};
    EffectGraph {
        resources: vec![(
            ResourceDescriptor::Buffer {
                bytes: 4,
                usage: wgpu::BufferUsages::STORAGE,
            },
            ResourceScope::Persistent {
                owner: 0,
                epoch: 0,
                initialized: true,
            },
        )],
        passes: vec![EffectPass {
            name: "compute".to_owned(),
            cadence: EffectCadence::EveryFrame,
            async_eligible: false,
            accesses: Vec::new(),
        }],
        ..EffectGraph::default()
    }
}

#[test]
fn member_opaque_and_late_reads_never_alias_a_sibling() {
    use super::super::{
        AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, EffectAccess, EffectCadence,
    };
    for late in [false, true] {
        for id in [0, 1, usize::MAX] {
            let read = EffectAccess {
                resource: id,
                range: 0..4,
                kind: crate::graph::AccessKind::StorageRead,
                view: None,
                history: None,
            };
            let mut member = member_graph();
            if late {
                member.after_opaque.push(AfterOpaquePass {
                    name: "late".to_owned(),
                    kind: AfterOpaqueKind::Render,
                    cadence: EffectCadence::EveryFrame,
                    accesses: vec![read],
                    depth: false,
                    write_depth: false,
                    refraction: false,
                    images: AfterOpaqueImages::None,
                });
            } else {
                member.opaque_reads.push(read);
            }
            let combined =
                FeatureTable::combined_graph([member_graph(), member, member_graph()]);
            assert_eq!(
                combined.validate().is_ok(),
                id == 0,
                "late={late} resource={id}"
            );
        }
    }
}
#[test]
fn member_compute_chains_need_a_predecessor_in_the_same_member() {
    for index in [0, 1, usize::MAX] {
        let mut member = member_graph();
        member.chained.push(index);
        let graph = FeatureTable::combined_graph([member_graph(), member, member_graph()]);
        assert!(
            graph.validate().is_err(),
            "index {index} crossed a member boundary"
        );
    }
}
#[test]
fn member_provider_handles_never_escape_their_own_table() {
    use super::super::{SunPathResources, ViewVolumeResources};
    for index in [1, usize::MAX] {
        let mut member = member_graph();
        member.sky_overlays.push(index);
        member.sun_paths.push(SunPathResources {
            optical_depth: index,
            mapping: index,
        });
        member.view_volume_media.push(ViewVolumeResources {
            coefficients: index,
            ground_band: Some(index),
        });
        let graph = FeatureTable::combined_graph([member_graph(), member, member_graph()]);
        for id in [
            graph.sky_overlays[0],
            graph.sun_paths[0].optical_depth,
            graph.sun_paths[0].mapping,
            graph.view_volume_media[0].coefficients,
            graph.view_volume_media[0].ground_band.unwrap(),
        ] {
            assert!(
                id >= graph.resources.len(),
                "provider bound to sibling resource {id}"
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn member_timing_uses_the_graph_that_is_about_to_be_published() -> Result<(), FrameError> {
    use crate::contribution::{ContributionCandidate, EffectGraph};
    use crate::timing::{ContributedPass, ContributionOwners, PassOwners, ScenePassContext};
    struct Layer(&'static str, EffectGraph);
    impl RenderFeature for Layer {
        type ViewState = ();
        fn capabilities(&self) -> FeatureCapabilities {
            use crate::contribution::{
                FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
            };
            FeatureCapabilities {
                slot: FeatureSlot::Additional,
                shadows: ShadowCapability::None,
                views: ViewSupport::Primary,
                ray_instances: false,
            }
        }
        fn exchange_view(&mut self, (): &mut Self::ViewState) {}
    }

    impl crate::contribution::FeatureDraw for Layer {
        fn pass_owners(&self, _: ContributedPass) -> PassOwners {
            PassOwners::system(self.0)
        }
    }
    impl crate::contribution::FeatureLate for Layer {}
    impl crate::contribution::FeaturePicking for Layer {}
    impl crate::contribution::FeatureShadows for Layer {}
    impl crate::contribution::FeatureCameras for Layer {}
    impl crate::contribution::FeatureEffects for Layer {
        fn effect_graph(&self) -> EffectGraph {
            self.1.clone()
        }
    }
    impl crate::contribution::FeatureQuality for Layer {}
    impl FeatureEntry for Layer {
        fn passes(&self) -> ContributionPasses {
            ContributionPasses::default()
        }
        fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
            Ok(())
        }
        fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
    }
    let mut group = FeatureTable::new(vec![
        Box::new(Layer("clouds", EffectGraph::default())),
        Box::new(Layer("lake", member_graph())),
    ]);
    let candidate = group.prepare_members(|_| {
        let graph = member_graph();
        Ok(ContributionCandidate::new(
            ContributionPasses::default(),
            graph.clone(),
            move |owner: &mut Layer| owner.1 = graph,
        ))
    })?;
    let read = |owners: &ContributionOwners, index| {
        owners.resolve(
            crate::pass_key::PassKey::Effect(
                crate::pass_key::ContributionIndex::new(index).unwrap(),
            )
            .attribution(),
            ScenePassContext::default(),
        )
    };
    let staged = candidate.owners(&group);
    assert_eq!(read(&staged, 0), PassOwners::system("clouds"));
    assert_eq!(read(&staged, 1), PassOwners::system("lake"));
    candidate.commit(&mut group);
    let installed = ContributionOwners::of(&group, &group.effect_graph());
    for i in [0, 1] {
        assert_eq!(read(&staged, i), read(&installed, i));
    }
    Ok(())
}

#[test]
fn simulate_draw_rules_reject_an_index_into_the_next_member() {
    use super::super::{EffectAccess, EffectCadence, EffectGraph, EffectPass};
    use crate::{
        error::EffectGraphError,
        graph::{AccessKind, ResourceDescriptor, ResourceScope, TextureKind},
    };

    let member = |resource| EffectGraph {
        resources: vec![(
            ResourceDescriptor::Texture {
                dimension: TextureKind::D2,
                width: 4,
                height: 4,
                layers: 1,
                mips: 1,
                samples: 1,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            },
            ResourceScope::Persistent {
                owner: 0,
                epoch: 0,
                initialized: false,
            },
        )],
        passes: vec![EffectPass {
            name: "local draw".into(),
            cadence: EffectCadence::EveryFrame,
            async_eligible: false,
            accesses: vec![EffectAccess {
                resource,
                range: 0..1,
                kind: AccessKind::AttachmentClear,
                view: None,
                history: None,
            }],
        }],
        ..EffectGraph::default()
    };
    assert_eq!(
        FeatureTable::combined_graph([member(0), member(0)]).validate(),
        Ok(())
    );
    let invalid = FeatureTable::combined_graph([member(1), member(0)]);
    assert_eq!(invalid.resources.len(), 2);
    assert_eq!(
        invalid.validate(),
        Err(EffectGraphError::UnknownSimulateResource(
            "effect 0: local draw".into()
        ))
    );
}

#[test]
fn a_tick_pass_can_only_reference_its_own_members_resources() {
    use super::super::{EffectAccess, EffectGraph, TickPass};
    use crate::graph::{AccessKind, ResourceDescriptor, ResourceScope};

    let resource = (
        ResourceDescriptor::Buffer {
            bytes: 4,
            usage: wgpu::BufferUsages::STORAGE,
        },
        ResourceScope::Persistent {
            owner: 0,
            epoch: 0,
            initialized: true,
        },
    );
    let member = |index| EffectGraph {
        resources: vec![resource.clone()],
        tick_passes: vec![TickPass {
            name: "local query".into(),
            reads: vec![EffectAccess {
                resource: index,
                range: 0..4,
                kind: AccessKind::StorageRead,
                view: None,
                history: None,
            }],
        }],
        ..EffectGraph::default()
    };
    let nested = FeatureTable::combined_graph([member(0), member(0)]);
    let valid = FeatureTable::combined_graph([member(0), nested.clone()]);
    assert_eq!(valid.tick_passes[2].reads[0].resource, 2);
    assert_eq!(valid.validate(), Ok(()));
    let invalid = FeatureTable::combined_graph([member(1), nested]);
    assert_eq!(
        invalid.validate(),
        Err(crate::error::EffectGraphError::UnknownEffectResource)
    );
}

#[test]
fn a_nested_list_offsets_passes_and_resources() {
    use crate::{
        contribution::{
            EffectAccess, EffectCadence, EffectGraph, EffectPass, SunPathResources,
        },
        graph::{AccessKind, ResourceDescriptor, ResourceScope, TextureKind},
    };
    let imported = ResourceScope::Imported { initialized: true };
    let buffer = |bytes| {
        (
            ResourceDescriptor::Buffer {
                bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            },
            imported,
        )
    };
    let mapping_bytes = size_of::<crate::atmosphere::GpuSunMapping>() as u64;
    let read = |resource, kind, range| EffectAccess {
        resource,
        kind,
        range,
        view: None,
        history: None,
    };
    let pass = |name: &str| EffectPass {
        name: name.into(),
        cadence: EffectCadence::EveryFrame,
        async_eligible: false,
        accesses: Vec::new(),
    };
    let prefix = EffectGraph {
        resources: vec![buffer(4)],
        passes: vec![pass("prefix")],
        ..EffectGraph::default()
    };
    let provider = EffectGraph {
        resources: vec![
            (
                ResourceDescriptor::Texture {
                    dimension: TextureKind::D2,
                    width: 2,
                    height: 2,
                    layers: 1,
                    mips: 1,
                    samples: 1,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                },
                imported,
            ),
            buffer(mapping_bytes),
        ],
        opaque_reads: vec![
            read(0, AccessKind::SampledRead, 0..1),
            read(1, AccessKind::UniformRead, 0..mapping_bytes),
        ],
        passes: vec![pass("field"), pass("its mips")],
        chained: vec![1],
        sun_paths: vec![SunPathResources {
            optical_depth: 0,
            mapping: 1,
        }],
        ..EffectGraph::default()
    };
    let nested = FeatureTable::combined_graph([prefix.clone(), provider.clone()]);
    let graph = FeatureTable::combined_graph([prefix, nested]);
    assert_eq!(
        graph.sun_paths,
        [SunPathResources {
            optical_depth: 2,
            mapping: 3
        }]
    );
    assert_eq!(graph.chained, [3], "the provider's second pass");
    assert_eq!(graph.opaque_reads[0].resource, 2);
    assert_eq!(graph.opaque_reads[1].resource, 3);
    graph.validate().expect("combined Sun path");
    let duplicate = FeatureTable::combined_graph([provider, graph]);
    assert_eq!(
        duplicate.validate(),
        Err(crate::error::EffectGraphError::DuplicateSunPath)
    );
}

struct Probe(Seen, Option<crate::device::ProductSerial>);

impl Probe {
    fn saw(&self, hook: &'static str) {
        self.0.lock().expect("probe record").push(hook);
    }
}

impl RenderFeature for Probe {
    type ViewState = ();
    fn capabilities(&self) -> FeatureCapabilities {
        use crate::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Additional,
            shadows: ShadowCapability::None,
            views: ViewSupport::Primary,
            ray_instances: false,
        }
    }
    fn exchange_view(&mut self, (): &mut Self::ViewState) {}
}

impl crate::contribution::FeatureDraw for Probe {
    fn draw(&self, _: &mut wgpu::RenderPass<'_>) {
        self.saw("draw");
    }
}
impl crate::contribution::FeatureLate for Probe {}
impl crate::contribution::FeaturePicking for Probe {}
impl crate::contribution::FeatureShadows for Probe {}
impl crate::contribution::FeatureCameras for Probe {}
impl crate::contribution::FeatureEffects for Probe {}
impl crate::contribution::FeatureQuality for Probe {}
impl FeatureEntry for Probe {
    fn passes(&self) -> ContributionPasses {
        self.saw("passes");
        ContributionPasses {
            upload: true,
            compute: true,
        }
    }
    fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
        self.saw("rebuild");
        Ok(())
    }
    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {
        self.saw("encode_upload");
    }
    fn computes(&self, _: &ContributionFrame) -> bool {
        self.saw("computes");
        true
    }
    fn encode_compute(&mut self, _: &mut wgpu::ComputePass<'_>, _: &ContributionFrame) {
        self.saw("encode_compute");
    }
    fn encode_after_compute(&mut self, _: &mut wgpu::CommandEncoder) {
        self.saw("encode_after_compute");
    }
    fn submitted(&mut self, history_advanced: bool) {
        self.saw(if history_advanced {
            "submitted"
        } else {
            "captured"
        });
    }
    fn submit_products(
        &mut self,
        history_advanced: bool,
    ) -> Option<crate::device::ProductSerial> {
        self.submitted(history_advanced);
        self.1.take()
    }
    fn memory(&self) -> Vec<crate::memory::MemoryHeld> {
        self.saw("memory");
        vec![crate::memory::MemoryHeld::unknown(
            "probe",
            "a probe holds nothing",
        )]
    }
}

#[test]
fn a_table_reports_only_products_installed_by_this_submission() {
    let device = crate::device::DevicePool::new(16);
    for advanced in [true, false] {
        let first = device.publish("morning", 8);
        let latest = device.publish_unpooled();
        let seen = Seen::default();
        let mut list = FeatureTable::new(vec![
            Box::new(Probe(Arc::clone(&seen), Some(first.serial()))),
            Box::new(Probe(Arc::clone(&seen), Some(latest))),
            Box::new(Probe(Arc::clone(&seen), None)),
        ]);
        seen.lock().unwrap().clear();
        assert_eq!(list.submit_products(advanced), Some(latest));
        let hook = if advanced { "submitted" } else { "captured" };
        assert_eq!(seen.lock().unwrap().as_slice(), [hook; 3]);
        // Reusing the device in another scene cannot invalidate this one.
        let _other = device.publish("a different room", 8);
        assert_eq!(list.submit_products(advanced), None);
        assert_eq!(seen.lock().unwrap().as_slice(), [hook; 6]);
    }
}

/// Run `call` on the list and require that it reached the probe's `hook`.
fn reaches<T>(seen: &Seen, hook: &'static str, call: impl FnOnce() -> T) -> T {
    seen.lock().expect("probe record").clear();
    let result = call();
    assert!(
        seen.lock().expect("probe record").contains(&hook),
        "FeatureTable did not forward `{hook}` to its member"
    );
    result
}

#[test]
fn new_generation_rebuilds_every_member_even_after_a_post() {
    let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
        "new_generation_rebuilds_every_member_even_after_a_post",
        None,
        crate::capabilities::DeviceProfile::Portable,
        &crate::capabilities::DeviceRestriction {
            features: Some(wgpu::Features::empty()),
            ..Default::default()
        },
    ) else {
        return;
    };
    pollster::block_on(async {
        let scene = crate::synthetic::SyntheticScene::grid(1).expect("scene");
        let first = crate::synthetic::PreparedSynthetic::prepare(&device, &queue, 1, &scene)
            .await
            .expect("first generation");
        let second = crate::synthetic::PreparedSynthetic::prepare(&device, &queue, 2, &scene)
            .await
            .expect("new generation");
        let old = first.scene_surface(&queue);
        let fresh = second.scene_surface(&queue);
        assert_ne!(old.generation, fresh.generation);
        let kept = Seen::default();
        let added = Seen::default();
        let place = FeaturePlace::default();
        let mut list = FeatureTable::new(vec![Box::new(Probe(Arc::clone(&kept), None))]);
        list.push_place(place.clone());
        list.rebuild(&old).expect("before the post");
        kept.lock().unwrap().clear();
        place
            .try_put(Some(Box::new(Probe(Seen::default(), None))))
            .expect("first post");
        list.stage_reprepare(None);
        let mut refresh = old.clone();
        refresh.rebuild = Rebuild::InPlace;
        list.rebuild(&refresh).expect("same surface");
        assert!(
            !kept.lock().unwrap().contains(&"rebuild"),
            "same-view refresh keeps a validated sibling"
        );

        // The very same generation and layout do not imply permission
        // to reuse members during an explicit attachment.
        place
            .try_put(Some(Box::new(Probe(Seen::default(), None))))
            .expect("attachment post");
        list.stage_reprepare(None);
        list.rebuild_for_attachment(&refresh).expect("reattach");
        assert!(kept.lock().unwrap().contains(&"rebuild"));
        kept.lock().unwrap().clear();

        place
            .try_put(Some(Box::new(Probe(Arc::clone(&added), None))))
            .expect("additional feature");
        list.stage_reprepare(None);
        list.rebuild(&fresh).expect("after the post");
        assert!(added.lock().unwrap().contains(&"rebuild"));
        assert!(
            kept.lock().unwrap().contains(&"rebuild"),
            "a post cannot carry generation one resources into generation two"
        );
    });
}

#[test]
fn every_hook_reaches_a_member_behind_the_list() {
    let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
        "every_hook_reaches_a_member_behind_the_list",
        None,
        crate::capabilities::DeviceProfile::Portable,
        &crate::capabilities::DeviceRestriction {
            features: Some(wgpu::Features::empty()),
            ..Default::default()
        },
    ) else {
        return;
    };
    pollster::block_on(async {
        let scene = crate::synthetic::SyntheticScene::grid(1).expect("scene");
        let prepared = crate::synthetic::PreparedSynthetic::prepare(&device, &queue, 1, &scene)
            .await
            .expect("prepared");
        let seen = Seen::default();
        let mut list = FeatureTable::new(vec![Box::new(Probe(Arc::clone(&seen), None))]);
        let frame = prepared.contribution_frame([1, 1]);

        let passes = reaches(&seen, "passes", || list.passes());
        assert!(passes.upload && passes.compute);
        let held = reaches(&seen, "memory", || list.memory());
        assert_eq!(held[0].owner, "probe");
        reaches(&seen, "rebuild", || {
            list.rebuild(&prepared.scene_surface(&queue))
        })
        .expect("rebuild");

        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        reaches(&seen, "encode_upload", || {
            list.encode_upload(&mut encoder, &frame);
        });
        // A missing forward here falls silently to the default.
        assert!(reaches(&seen, "computes", || list.computes(&frame)));
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            reaches(&seen, "encode_compute", || {
                list.encode_compute(&mut pass, &frame);
            });
        }
        reaches(&seen, "encode_after_compute", || {
            list.encode_after_compute(&mut encoder);
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("list probe target"),
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("list probe draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations::default(),
                })],
                ..wgpu::RenderPassDescriptor::default()
            });
            reaches(&seen, "draw", || list.draw(&mut pass));
        }
        queue.submit([encoder.finish()]);
        reaches(&seen, "submitted", || list.submitted(true));
    });
}
