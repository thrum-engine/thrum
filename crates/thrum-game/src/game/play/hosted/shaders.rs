//! The dev link queues source only. Validate and promote at the host's next
//! frame boundary, including the browser's asynchronous error-scope result.

use super::{RenderWorld, Source, World, shades::Files};
use std::collections::BTreeMap;
use std::task::Poll;
use thrum_render::{
    capabilities::DeviceContext,
    hook::Judged,
    sprite::{SpriteShader, SpriteShaderUpdate},
};

pub(in crate::game::play) struct Promotion {
    id: u64,
    sources: BTreeMap<String, String>,
    update: Update,
}

enum Update {
    Sprites(SpriteShaderUpdate),
    /// The surfaces and the pictures of a 3D game.
    Shades(Files, Judged),
}

impl Update {
    fn sprites(sources: &BTreeMap<String, String>, slots: &[String]) -> Result<Self, String> {
        let shaders = slots
            .iter()
            .map(|name| {
                let file = format!("assets/{name}.wgsl");
                let body = sources
                    .get(name)
                    .ok_or_else(|| format!("{file}:1:1: the game uses this shader"))?;
                SpriteShader::new(&file, body).map_err(|why| why.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::Sprites(SpriteShaderUpdate::new(shaders)))
    }

    fn shades(
        source: &Source,
        capabilities: &DeviceContext,
        sources: &BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let files = Files::checked(sources).map_err(|why| why.to_string())?;
        let files = source.assets.shades.keep(files)?;
        let judged = files.judge(capabilities);
        Ok(Self::Shades(files, judged))
    }
}

pub(super) fn apply(host: &mut RenderWorld<World, Source>) {
    let capabilities = host.device_capabilities().clone();
    let source = host.continuous_source_mut();
    #[cfg(target_os = "macos")]
    if let Some(link) = &mut source.game.borrow_mut().session.dev_link
        && let Some((_, outcome)) = &mut link.pending_engine_shaders
        && outcome.is_none()
    {
        let session = capabilities.site().shaders().clone();
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || drop(done.send(session.report())));
        *outcome = Some(answer);
    }
    let mut candidate = if let Some(active) = source.assets.pending_shader.take() {
        active
    } else {
        let request = source
            .game
            .borrow_mut()
            .session
            .dev_link
            .as_mut()
            .and_then(|link| link.pending_shader.take());
        let Some((id, mut sources)) = request else {
            return;
        };
        // The watcher sends the entire folder, even files no current scene has
        // assigned a slot. Their presence cannot prove a pipeline was prepared.
        sources.retain(|name, _| source.assets.catalog.shaders.contains_key(name));
        let update = if source.assets.shades.has_files() {
            Update::shades(source, &capabilities, &sources)
        } else if source.assets.shader_names.is_empty() {
            return reply(source, id, Ok(()));
        } else {
            Update::sprites(&sources, &source.assets.shader_names)
        };
        match update {
            Ok(update) => Box::new(Promotion {
                id,
                sources,
                update,
            }),
            Err(error) => return reply(source, id, Err(error)),
        }
    };
    let told = match &mut candidate.update {
        Update::Sprites(update) => match host.apply_sprite_shader(update) {
            Ok(false) => None,
            Ok(true) => Some(Ok(())),
            Err(error) => Some(Err(error.to_string())),
        },
        Update::Shades(files, judged) => match judged.answer() {
            Poll::Pending => None,
            Poll::Ready(Some(why)) => Some(Err(why.to_string())),
            Poll::Ready(None) => {
                host.source().assets.shades.install(std::mem::take(files));
                Some(Ok(()))
            }
        },
    };
    let source = host.continuous_source_mut();
    match told {
        None => source.assets.pending_shader = Some(candidate),
        Some(told) => {
            if told.is_ok() {
                source.assets.catalog.shaders = candidate.sources;
            }
            reply(source, candidate.id, told);
        }
    }
}

fn reply(source: &Source, id: u64, result: Result<(), String>) {
    let mut game = source.game.borrow_mut();
    let tick = game.session.world.runtime.tick();
    if let Some(link) = &mut game.session.dev_link {
        link.send(&match result {
            Ok(()) => {
                serde_json::json!({"id":id,"tick":tick,"result":{"world":"kept","tick":tick}})
            }
            Err(error) => {
                serde_json::json!({"id":id,"tick":tick,"error":error,"error_code":"T0617"})
            }
        });
        link.flush();
    }
}
