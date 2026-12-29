//! Optional fragment hook on the world sprite pass. Paint lists and scenes
//! that do not opt in continue to compile the original shader verbatim.
use super::{SpriteScene, pass::SpritePass, values};
use crate::{
    capabilities::DeviceContext,
    hook::{HookError, ShaderInputField, refusal},
    shaders::FlatShader,
};
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Waker},
};

// A second entry point leaves the built-in shader and its pipeline unchanged.
// Reuse the pass's pixel-centre projection for the interpolated world point.
const ENTRY: &str = r"
override thrum_world_slots: u32 = 0u;

@fragment fn shade_world_sprite(input: Vertex) -> @location(0) vec4<f32> {
    return shade_world(input);
}

fn shade_world(input: Vertex) -> vec4<f32> {
    let base = sprite_colour(input);
    if input.row_index >= thrum_world_slots {
        return base;
    }
    let row = rows[input.row_index];
    let frame = frames[row.frame];
    let pixel = projected_pixels(input.clip.xy) / view.pixels_per_unit;
    let world_xy = (pixel + view.centre_low) + view.centre_high;
    return shade_sprite(SpriteSample(base,
        input.texel / vec2<f32>(frame.size), row.tint, world_xy));
}
";

// A lit scene's variant multiplies the shader's colour by the light buffer.
const LIT_ENTRY: &str = r"
@fragment fn shade_world_sprite_lit(input: Vertex) -> @location(0) vec4<f32> {
    return lit_colour(shade_world(input), input.row_index, input.clip);
}
";

/// A game-authored WGSL function taking a SpriteSample and returning a
/// premultiplied, linear fragment color. The interface pass is unaffected.
#[derive(Clone, Debug)]
pub struct SpriteShader {
    source: Arc<str>,
    declared: values::Declared,
}

impl SpriteShader {
    pub(super) fn keeps_changing(&self) -> bool {
        self.declared.0.clocks().contains(&true)
    }

    /// Link the checked CPU fragment with the renderer's sprite entry.
    /// # Errors
    /// Reports a declaration, signature or syntax error at its location in the asset.
    pub fn new(name: &str, hook: &str) -> Result<Self, HookError> {
        let checked = thrum_shader_check::SpriteShader::new(name, hook)?;
        let source = Self::compose_with(checked.head()).into();
        Ok(Self {
            source,
            declared: values::Declared(checked),
        })
    }

    /// Fields and offsets in the game's uniform block.
    pub fn inputs(&self) -> &[ShaderInputField] {
        self.declared.0.inputs()
    }

    /// Whether this file declares an input block.
    pub fn declares_inputs(&self) -> bool {
        self.declared.0.declares_inputs()
    }

    pub(crate) fn source(&self) -> &str {
        &self.source
    }
    /// The module a lit scene submits: the same module with the light applied after the hook.
    pub(crate) fn lit_source(&self) -> String {
        Self::lit(&self.source)
    }
    fn lit(module: &str) -> String {
        format!(
            "{module}{}{LIT_ENTRY}",
            crate::shaders::wgsl!("sprite/lit.wgsl")
        )
    }
    /// The module of a hook that reads none of the engine's values.
    pub(crate) fn compose(hook: &str) -> String {
        Self::compose_with(&thrum_shader_check::SpriteShader::plain(hook))
    }
    // The engine's declarations follow the hook, so the hook's lines keep their numbers.
    fn compose_with(head: &str) -> String {
        format!("{head}{}\n{ENTRY}", FlatShader::Sprite.source())
    }
    pub(crate) fn compose_lit(hook: &str) -> String {
        Self::lit(&Self::compose(hook))
    }
}

impl SpriteScene {
    /// Prepare a fixed set of optional world fragment hooks. The scene source
    /// selects one slot per world publication. No hooks is the default.
    pub fn set_shaders(&mut self, shaders: Vec<SpriteShader>) {
        self.shaders = shaders;
    }
}

type Layout = crate::runtime::PipelineInput<wgpu::BindGroupLayout>;
type Pipeline = crate::runtime::RenderPipeline;

// Auto layouts bind inputs to one particular pipeline. Only scenes that
// opt in need a common layout. Keep the resident textures and every frame
// slot's bind group intact through changes and scene switches.
fn shared_layout(device: &crate::runtime::PipelineDevice, lit: bool) -> Layout {
    use crate::{binding, records};
    use wgpu::ShaderStages as Stage;
    let mut entries: Vec<_> = (0..13)
        .map(|i| {
            let binding = u32::try_from(i).expect("sprite input slot");
            match binding {
                0 => binding::uniform(binding, Stage::VERTEX_FRAGMENT, super::pass::VIEW_BYTES),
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
    device: &crate::runtime::PipelineDevice,
    format: wgpu::TextureFormat,
    label: &str,
    shared: &Layout,
    hook: Option<(&SpriteShader, u32)>,
    lit: bool,
) -> (Variant, crate::runtime::PipelineInput<wgpu::ShaderModule>) {
    let extra = hook.and_then(|(shader, _)| shader.declared.prepare(device));
    let groups = [Some(&**shared), extra.as_ref().map(|(layout, _)| &**layout)];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sprite hook"),
        bind_group_layouts: &groups[..=usize::from(extra.is_some())],
        immediate_size: 0,
    });
    let (pipeline, module) =
        SpritePass::hook_pipeline(device, format, label, Some(&layout), hook, lit);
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
        device: &crate::runtime::PipelineDevice,
        format: wgpu::TextureFormat,
        label: &str,
        scene: &SpriteScene,
    ) -> Self {
        let lit = scene.lighting.is_some();
        let layout = shared_layout(device, lit);
        let prepare = |hook| prepare_variant(device, format, label, &layout, hook, lit).0;
        let builtin = prepare(None).pipeline;
        let variants = scene
            .shaders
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
        values.upload(queue, picture, &scene.shaders[slot].declared)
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
#[cfg(target_arch = "wasm32")]
type Validation = Pin<Box<dyn Future<Output = Option<crate::runtime::FrameError>>>>;
#[cfg(not(target_arch = "wasm32"))]
type Validation = Pin<Box<dyn Future<Output = Option<crate::runtime::FrameError>> + Send>>;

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
        pass: &mut SpritePass,
        scene: &mut SpriteScene,
    ) -> Poll<Result<(), crate::runtime::FrameError>> {
        use crate::runtime::FrameError;
        let Some(hooks) = pass
            .hooks
            .as_mut()
            .filter(|_| scene.shaders.len() == self.shaders.len())
        else {
            return Poll::Ready(Err(FrameError::InvalidState(
                "a sprite hook update must keep the prepared slots",
            )));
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
            for (slot, (old, new)) in scene.shaders.iter().zip(&self.shaders).enumerate() {
                if old.source != new.source {
                    let (replacement, module) = prepare_variant(
                        device,
                        crate::render_config::SCENE_FORMAT,
                        super::pass::PASS,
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
                        if let Some(why) = refusal(hook.declared.0.placed(), &module).await {
                            return Some(FrameError::Scene(why.to_string()));
                        }
                    }
                    Some(crate::error::RenderError::Gpu(error).into())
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
        pass.pipeline = hooks.active().clone();
        scene.shaders.clone_from(&self.shaders);
        Poll::Ready(Ok(()))
    }
}
