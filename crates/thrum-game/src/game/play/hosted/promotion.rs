//! The device's judgment in flight, owned by this scene's assets.

use super::shades::{Files, Shades};
use std::collections::BTreeMap;
use thrum_render::{
    capabilities::DeviceContext,
    hook::Judged,
    sprite::{SpriteShader, SpriteShaderUpdate},
};

pub(in crate::game::play) struct Promotion {
    pub(super) id: u64,
    pub(super) sources: BTreeMap<String, String>,
    pub(super) update: Update,
}

pub(super) enum Update {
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
        shades: &Shades,
        capabilities: &DeviceContext,
        sources: &BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let files = Files::checked(sources).map_err(|why| why.to_string())?;
        let files = shades.keep(files)?;
        let judged = files.judge(capabilities);
        Ok(Self::Shades(files, judged))
    }
}

impl Promotion {
    /// A candidate remembers the exact source set under judgment. The
    /// active catalog only changes after every device check succeeds.
    pub(super) fn check(
        id: u64,
        sources: BTreeMap<String, String>,
        capabilities: &DeviceContext,
        shades: &Shades,
        names: &[String],
    ) -> Result<Option<Self>, String> {
        let update = if shades.has_files() {
            Update::shades(shades, capabilities, &sources)?
        } else if names.is_empty() {
            return Ok(None);
        } else {
            Update::sprites(&sources, names)?
        };
        Ok(Some(Self {
            id,
            sources,
            update,
        }))
    }
}
