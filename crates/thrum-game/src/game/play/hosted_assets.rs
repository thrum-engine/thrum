#[cfg(not(thrum_flat))]
use thrum_asset_gpu::{CookedAssets, CookedConfig, CookedSource};
use thrum_render::sprite::{
    CookedSpriteSheet, SpriteFrameSelection, SpritePose, SpriteRow, SpriteScene,
};

use super::super::assets::{Assets, Frame};
#[cfg(not(thrum_flat))]
use super::hosted::{loading::Loading, props::Props, scene_state::SceneState, shades::Shades};
#[cfg(not(thrum_flat))]
use crate::game::screen::published::PublishedView;
#[cfg(not(thrum_flat))]
use thrum_render::solid::Solid;

pub(super) fn rejected(error: impl std::fmt::Display) -> thrum_app::GameError {
    thrum_app::GameError::Rejected(error.to_string())
}

pub(super) struct AssetReader {
    pub(super) catalog: Assets,
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) report: Option<(
        std::sync::Arc<std::sync::Mutex<thrum_asset_gpu::CookedStats>>,
        thrum_asset_gpu::ProductLease,
    )>,
    /// What the pictures wait for, in a game with a cooked store.
    #[cfg(not(thrum_flat))]
    pub(super) loading: Option<SceneState<Loading>>,
    /// The catalog's models in a 3D game.
    #[cfg(not(thrum_flat))]
    pub(super) props: Option<Solid<Props>>,
    sheets: Vec<CookedSpriteSheet>,
    /// What lends the sheets, in a game with a cooked store.
    #[cfg(thrum_ui)]
    pub(super) lease: Option<std::sync::Arc<dyn thrum_render::sprite::SpriteSheetSource>>,
    /// The sprite shaders of a 2D game, in the order that its scene counts them.
    pub(super) shader_names: Vec<String>,
    /// What a 3D game does to its own pictures.
    #[cfg(not(thrum_flat))]
    pub(super) shades: Shades,
    #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
    pub(super) pending_shader: Option<Box<super::hosted::promotion::Promotion>>,
}

impl AssetReader {
    #[cfg(thrum_ui)]
    pub(super) fn interface_sheets(&self) -> crate::game::host::screen::interface::Sheets<'_> {
        crate::game::host::screen::interface::Sheets {
            catalog: &self.catalog,
            lease: self.lease.as_ref(),
        }
    }

    #[cfg(not(thrum_flat))]
    pub(super) fn prepare(
        catalog: Assets,
        products: std::sync::Arc<thrum_animation::AssetCache>,
        source: Option<CookedSource>,
        scene: &mut SpriteScene,
        game: PublishedView<'_>,
        spatial: bool,
        opening: bool,
    ) -> Result<(Self, Option<CookedAssets>), thrum_app::GameError> {
        let mut sheets = Vec::new();
        let models = &catalog.models;
        let props = source
            .as_ref()
            .filter(|_| spatial)
            .and_then(|_| Props::new(models, game.definition.art().models))
            .map(Solid::new);
        let assets = if let Some(source) = source {
            let mut config = CookedConfig::new(source, Vec::new());
            config.notes.clone_from(&game.presentation.primary().notes);
            config.use_cache(products);
            config.instances = props.as_deref().map(Props::list);
            for name in &catalog.sheets {
                config.lease_sheet(name);
                sheets.push(scene.add_cooked_sheet(name).map_err(rejected)?);
            }
            let assets = CookedAssets::new(config).map_err(rejected)?;
            scene.set_sheet_source(assets.lease());
            Some(assets)
        } else {
            None
        };
        let waited = assets.as_ref().filter(|_| catalog.has_pictures());
        let loading = waited.map(|assets| {
            let loading = Loading::new(
                game,
                models,
                props.as_deref().map(Props::list),
                assets.stats(),
                opening,
            );
            SceneState::new(loading)
        });
        let refused =
            |why: thrum_render::hook::HookError| thrum_app::GameError::Rejected(why.to_string());
        let mut shades = Shades::default();
        let shader_names = if spatial {
            shades = Shades::new(&catalog.shaders, game).map_err(refused)?;
            Vec::new()
        } else {
            Self::sprite_shaders(&catalog, scene)?
        };
        #[cfg(thrum_ui)]
        #[cfg_attr(
            target_arch = "wasm32",
            expect(
                clippy::arc_with_non_send_sync,
                reason = "the renderer shares its sheets the same way on every device, and a page has one thread"
            )
        )]
        let lease = assets.as_ref().map(
            |assets| -> std::sync::Arc<dyn thrum_render::sprite::SpriteSheetSource> {
                std::sync::Arc::new(assets.lease())
            },
        );
        Ok((
            Self {
                #[cfg(all(feature = "dev", target_os = "macos"))]
                report: assets
                    .as_ref()
                    .map(|assets| (assets.stats(), assets.lease())),
                catalog,
                loading,
                props,
                sheets,
                #[cfg(thrum_ui)]
                lease,
                shader_names,
                shades,
                #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
                pending_shader: None,
            },
            assets,
        ))
    }

    fn sprite_shaders(
        catalog: &Assets,
        scene: &mut SpriteScene,
    ) -> Result<Vec<String>, thrum_app::GameError> {
        let shaders = catalog.shaders.iter().map(|(name, text)| {
            thrum_render::sprite::SpriteShader::new(&format!("assets/{name}.wgsl"), text)
        });
        scene.set_shaders(shaders.collect::<Result<Vec<_>, _>>().map_err(rejected)?);
        Ok(catalog.shaders.keys().cloned().collect())
    }

    #[cfg(thrum_flat)]
    pub(super) fn exported(
        catalog: Assets,
        source: Option<thrum_render::products::CookedSource>,
        scene: &mut SpriteScene,
    ) -> Result<Self, thrum_app::GameError> {
        use thrum_render::products::CookedSource;
        let sheets = catalog
            .sheets
            .iter()
            .map(|name| scene.add_cooked_sheet(name))
            .collect::<Result<Vec<_>, _>>()
            .map_err(rejected)?;
        let lease = if sheets.is_empty() {
            None
        } else {
            let Some(CookedSource::Remote(feed)) = source else {
                return Err(rejected(
                    "the exported page has no store for its sprite sheets",
                ));
            };
            let generation = feed
                .generation()
                .ok_or_else(|| rejected("the exported store has no publication"))?;
            Some(
                scene
                    .bind_exported_sheets(
                        generation.head().generation,
                        thrum_asset::Products::Remote(&generation),
                    )
                    .map_err(rejected)?,
            )
        };
        let shader_names = Self::sprite_shaders(&catalog, scene)?;
        Ok(Self {
            catalog,
            sheets,
            #[cfg(thrum_ui)]
            lease,
            shader_names,
        })
    }

    pub(super) fn frame(&self, frame: &Frame, position: [f64; 2]) -> Option<SpriteRow> {
        let selection = self.selection(frame)?;
        let mut row = SpriteRow::new(selection.frame, position);
        row.sheet = selection.sheet;
        Some(row)
    }

    fn selection(&self, frame: &Frame) -> Option<SpriteFrameSelection> {
        let sheet = self.sheets.get(frame.sheet)?;
        Some(SpriteFrameSelection {
            sheet: sheet.slot(),
            frame: sheet.frame(&frame.cooked_name),
        })
    }

    pub(super) fn sprite(
        &self,
        sprite: crate::Sprite,
        at: crate::Transform2d,
    ) -> Option<SpriteRow> {
        let frame = self.catalog.frames.get(&sprite.asset.id)?;
        let pose = sprite_pose(at);
        let mut row = self.frame(frame, pose.position)?;
        row.rotation = pose.rotation;
        row.scale = pose.scale;
        row.layer = sprite.layer;
        row.tint = sprite.tint.0.map(crate::Num::float);
        row.unlit = if sprite.unlit { 1.0 } else { 0.0 };
        row.additive = sprite.glow.float();
        Some(row)
    }

    pub(super) fn clip_frame(
        &self,
        asset: crate::ClipAsset,
        elapsed: f32,
    ) -> Option<SpriteFrameSelection> {
        self.selection(self.catalog.clips.get(&asset.id)?.frame(elapsed)?)
    }
}

pub(super) fn sprite_pose(at: crate::Transform2d) -> SpritePose {
    let direction = at.turn.direction();
    SpritePose {
        position: [at.position.x.float(), at.position.y.float()].map(f64::from),
        rotation: direction.y.float().atan2(direction.x.float()),
        scale: [at.scale.float(); 2],
    }
}
