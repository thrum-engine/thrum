//! Optional fragment hook on the world sprite pass. Paint lists and scenes
//! that do not opt in continue to compile the original shader verbatim.
use super::{pipeline, scene::SpriteScene, shader::SpriteShader, values};
use crate::{
    capabilities::DeviceContext,
    hook::{HookError, refusal},
};
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Waker},
};

type Layout = crate::device::PipelineInput<wgpu::BindGroupLayout>;
type Pipeline = crate::device::RenderPipeline;

// Auto layouts bind inputs to one particular pipeline. Only scenes that
// opt in need a common layout. Keep the resident textures and every frame
// slot's bind group intact through changes and scene switches.
fn shared_layout(device: &crate::device::PipelineDevice, lit: bool) -> Layout {
    use crate::{binding, records};
    use wgpu::ShaderStages as Stage;
    let mut entries: Vec<_> = (0..13)
        .map(|i| {
            let binding = u32::try_from(i).expect("sprite input slot");
            match binding {
                0 => binding::uniform(binding, Stage::VERTEX_FRAGMENT, pipeline::VIEW_BYTES),
                1 => binding::storage(
                    binding,
                    Stage::VERTEX_FRAGMENT,
                    true,
                    size_of::<records::SpriteRow>() as u64,
                ),
                2 => binding::storage(
                    binding,
                    Stage::VERTEX_FRAGMENT,
                    true,
                    size_of::<records::SpriteFrameRecord>() as u64,
                ),
                3 => binding::storage(binding, Stage::VERTEX, true, 4),
                12 => binding::sampler(
                    binding,
                    Stage::FRAGMENT,
                    wgpu::SamplerBindingType::Filtering,
                ),
                _ => binding::texture(
                    binding,
                    Stage::FRAGMENT,
                    wgpu::TextureSampleType::Float { filterable: true },
                    wgpu::TextureViewDimension::D2Array,
                ),
            }
        })
        .collect();
    if lit {
        entries.push(binding::texture(
            13,
            Stage::FRAGMENT,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2,
        ));
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("sprite hook inputs"),
        entries: &entries,
    })
}

struct Variant {
    pipeline: Pipeline,
    values: Option<Box<values::ShaderValues>>,
}

fn prepare_variant(
    device: &crate::device::PipelineDevice,
    format: wgpu::TextureFormat,
    label: &str,
    shared: &Layout,
    hook: Option<(&SpriteShader, u32)>,
    lit: bool,
) -> (Variant, crate::device::PipelineInput<wgpu::ShaderModule>) {
    let extra = hook.and_then(|(shader, _)| shader.declared().prepare(device));
    let groups = [Some(&**shared), extra.as_ref().map(|(layout, _)| &**layout)];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sprite hook"),
        bind_group_layouts: &groups[..=usize::from(extra.is_some())],
        immediate_size: 0,
    });
    let (pipeline, module) = pipeline::world(device, format, label, Some(&layout), hook, lit);
    (
        Variant {
            pipeline,
            values: extra.map(|(_, values)| values),
        },
        module,
    )
}

pub(super) struct Pipelines {
    builtin: Pipeline,
    layout: Layout,
    lit: bool,
    variants: Vec<Variant>,
    selected: Option<usize>,
}

impl Pipelines {
    pub(super) fn prepare(
        device: &crate::device::PipelineDevice,
        format: wgpu::TextureFormat,
        label: &str,
        scene: &SpriteScene,
    ) -> Self {
        let lit = scene.lighting().is_some();
        let layout = shared_layout(device, lit);
        let prepare = |hook| prepare_variant(device, format, label, &layout, hook, lit).0;
        let builtin = prepare(None).pipeline;
        let variants = scene
            .shaders()
            .iter()
            .map(|shader| prepare(Some((shader, scene.world_capacity))))
            .collect();
        Self {
            builtin,
            layout,
            lit,
            variants,
            selected: None,
        }
    }

    pub(super) fn select(&mut self, slot: Option<usize>, active: &mut Pipeline) {
        if self.selected != slot {
            self.selected = slot;
            *active = self.active().clone();
        }
    }

    pub(super) fn upload(
        &mut self,
        queue: &wgpu::Queue,
        picture: values::SpritePictureShader<'_>,
        scene: &SpriteScene,
    ) -> usize {
        let Some(slot) = self.selected else { return 0 };
        let Some(values) = self.variants.get_mut(slot).and_then(|v| v.values.as_mut()) else {
            return 0;
        };
        values.upload(queue, picture, scene.shaders()[slot].declared())
    }

    fn selected(&self) -> Option<&Variant> {
        self.selected.and_then(|i| self.variants.get(i))
    }

    pub(super) fn value_group(&self) -> Option<&wgpu::BindGroup> {
        Some(&self.selected()?.values.as_ref()?.group)
    }

    pub(super) fn active(&self) -> &Pipeline {
        self.selected()
            .map_or(&self.builtin, |variant| &variant.pipeline)
    }
}
pub(crate) enum UpdateError {
    SlotLayout,
    Hook(HookError),
    Gpu(wgpu::Error),
}

#[cfg(target_arch = "wasm32")]
type Validation = Pin<Box<dyn Future<Output = Option<UpdateError>>>>;
#[cfg(not(target_arch = "wasm32"))]
type Validation = Pin<Box<dyn Future<Output = Option<UpdateError>> + Send>>;

struct Candidate {
    owner: Arc<()>,
    replacements: Vec<(usize, Variant)>,
    validation: Validation,
}

/// A replacement requested between submissions. Dropping it leaves the current pass in place.
pub struct SpriteShaderUpdate {
    shaders: Vec<SpriteShader>,
    pending: Option<Candidate>,
}

impl SpriteShaderUpdate {
    /// Replace the hooks in the same slot order as the prepared sprite scene.
    #[must_use]
    pub const fn new(shaders: Vec<SpriteShader>) -> Self {
        Self {
            shaders,
            pending: None,
        }
    }

    pub(super) fn poll(
        &mut self,
        capabilities: &DeviceContext,
        owner: &Arc<()>,
        hooks: Option<&mut Pipelines>,
        scene: &mut SpriteScene,
    ) -> Poll<Result<Pipeline, UpdateError>> {
        let Some(hooks) = hooks.filter(|_| scene.shaders().len() == self.shaders.len()) else {
            return Poll::Ready(Err(UpdateError::SlotLayout));
        };
        if self
            .pending
            .as_ref()
            .is_none_or(|p| !Arc::ptr_eq(&p.owner, owner))
        {
            let device = capabilities.site();
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut replacements = Vec::new();
            let mut changed = Vec::new();
            for (slot, (old, new)) in scene.shaders().iter().zip(&self.shaders).enumerate() {
                if old.source() != new.source() {
                    let (replacement, module) = prepare_variant(
                        device,
                        crate::render_config::SCENE_FORMAT,
                        pipeline::PASS,
                        &hooks.layout,
                        Some((new, scene.world_capacity)),
                        hooks.lit,
                    );
                    replacements.push((slot, replacement));
                    changed.push((new.clone(), module));
                }
            }
            let validation = validation.pop();
            self.pending = Some(Candidate {
                owner: Arc::clone(owner),
                replacements,
                validation: Box::pin(async move {
                    let error = validation.await?;
                    for (hook, module) in changed {
                        if let Some(why) = refusal(hook.declared().0.placed(), &module).await {
                            return Some(UpdateError::Hook(why));
                        }
                    }
                    Some(UpdateError::Gpu(error))
                }),
            });
        }
        let pending = self.pending.as_mut().expect("prepared candidate");
        let mut cx = Context::from_waker(Waker::noop());
        if let Some(error) = std::task::ready!(pending.validation.as_mut().poll(&mut cx)) {
            self.pending = None;
            return Poll::Ready(Err(error));
        }
        for (slot, variant) in self
            .pending
            .take()
            .expect("validated candidate")
            .replacements
        {
            hooks.variants[slot] = variant;
        }
        scene.accept_shaders(&self.shaders);
        Poll::Ready(Ok(hooks.active().clone()))
    }
}
