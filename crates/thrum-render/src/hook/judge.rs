//! The last word on shader files that a maker saves while the game runs. A browser's own compiler has it, and
//! says it later; everywhere else the file was judged when it was read.

use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};

use super::{HookError, PictureShader, SurfaceShader};
use crate::capabilities::DeviceCapabilities;

/// Files that a compiler is still judging.
pub struct Judged(Answer);

#[cfg(target_arch = "wasm32")]
type Answer = Pin<Box<dyn Future<Output = Option<HookError>>>>;
#[cfg(not(target_arch = "wasm32"))]
type Answer = std::future::Ready<Option<HookError>>;

impl Judged {
    /// Ask about these files.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn ask(_: &DeviceCapabilities, _: &[SurfaceShader], _: &[PictureShader]) -> Self {
        Self(std::future::ready(None))
    }

    /// Ask about these files.
    #[cfg(target_arch = "wasm32")]
    #[must_use]
    pub fn ask(
        capabilities: &DeviceCapabilities,
        surfaces: &[SurfaceShader],
        pictures: &[PictureShader],
    ) -> Self {
        let device = capabilities.site();
        // What is wrong is asked of each module, and nothing of it reaches the page as a failure.
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = |text: String| {
            let text = wgpu::ShaderSource::Wgsl(text.into());
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("a saved shader"),
                source: text,
            })
        };
        let surfaces: Vec<_> = surfaces
            .iter()
            .map(|shader| (shader.clone(), module(shader.head().into())))
            .collect();
        let pictures: Vec<_> = pictures
            .iter()
            .map(|shader| {
                let text = crate::synthetic::display::made::source(Some(shader), true);
                (shader.clone(), module(text))
            })
            .collect();
        let scope = scope.pop();
        Self(Box::pin(async move {
            let error = scope.await?;
            for (shader, module) in &surfaces {
                if let Some(why) = shader.refusal(module).await {
                    return Some(why);
                }
            }
            for (shader, module) in &pictures {
                if let Some(why) = shader.refusal(module).await {
                    return Some(why);
                }
            }
            Some(HookError {
                file: "a shader of the game".into(),
                line: 1,
                column: 1,
                message: error.to_string(),
            })
        }))
    }

    /// What was wrong, or nothing, once it is known. Ask no more after an answer.
    pub fn answer(&mut self) -> Poll<Option<HookError>> {
        let mut context = Context::from_waker(Waker::noop());
        Pin::new(&mut self.0).poll(&mut context)
    }
}
