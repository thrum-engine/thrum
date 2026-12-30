//! A game made ready to draw: its world, its pictures and the renderer over them.

use std::{
    cell::{Cell, RefCell},
    sync::Arc,
    time::Duration,
};

use thrum_app::GameError;
use thrum_core::sim::PublicationPage;
use thrum_render::runtime::{RenderWorld, SceneSource, SpriteSceneRequests};

#[cfg(thrum_ui)]
use super::interface;
#[cfg(feature = "dev")]
use super::overlay;
use super::{
    AssetReader, Gpu, LiveHost, Prepared, Retained, SceneState, Source, World, clock_of, picture,
    scene_lighting, shape_sprite_scene,
};
#[cfg(target_os = "macos")]
use super::{rejected, watched};

#[cfg(feature = "dev")]
fn adapter_told(capabilities: &thrum_render::capabilities::DeviceContext) -> serde_json::Value {
    let adapter = capabilities.adapter();
    #[cfg(target_os = "macos")]
    let pid = Some(std::process::id());
    #[cfg(not(target_os = "macos"))]
    let pid = None::<u32>;
    serde_json::json!({
        "name":adapter.name,
        "backend":format!("{:?}",adapter.backend),
        "device_type":format!("{:?}",adapter.device_type),
        "fallback":adapter.device_type==wgpu::DeviceType::Cpu,
        "generation":capabilities.generation(),
        "pid":pid,
    })
}

#[cfg(not(thrum_flat))]
use super::{Solid, lands, outdoors, solids};

/// All the inputs that first launch and a replacement must validate before
/// the first GPU allocation. The shell consumes an assembly exactly once.
pub(super) struct SceneAssembly {
    #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
    pub(super) dev_entry: Option<fn() -> crate::Game>,
    pub(super) game: super::RunningGame,
    pub(super) assets: super::Assets,
    pub(super) cooked: Option<super::CookedSource>,
    pub(super) requirements: SceneRequirements,
    #[cfg(not(thrum_flat))]
    pub(super) opening: bool,
    #[cfg(all(thrum_ui, feature = "dev", target_os = "macos"))]
    pub(super) output: Option<thrum_app::OutputMetrics>,
}

pub(super) struct SceneRequirements {
    pub(super) capacity: u32,
    sprite_capacity: u32,
    tile_capacity: u32,
    frame_capacity: u32,
    world_capacity: u32,
    #[cfg(thrum_ui)]
    pub(super) interface: bool,
}

impl SceneRequirements {
    pub(super) fn of(game: &super::TestGame, assets: &super::Assets) -> crate::Result<Self> {
        let full = || crate::Error::invalid("scene capacity", "too many world sprite slots");
        let capacity = u32::try_from(game.session.world().read().capacity()).map_err(|_| full())?;
        // A shape and a cooked sprite can occupy the same entity.
        let sprite_capacity = if assets.frames.is_empty() {
            0
        } else {
            capacity
        };
        let frame_capacity = capacity
            .checked_add(2048)
            .and_then(|n| n.checked_add(game.max_particle_capacity()))
            .ok_or_else(full)?;
        let tile_capacity = if assets.tiles.values().any(|tiles| !tiles.is_empty()) {
            frame_capacity
        } else {
            0
        };
        let world_capacity = capacity
            .checked_add(sprite_capacity)
            .and_then(|n| n.checked_add(tile_capacity))
            .ok_or_else(full)?;
        Ok(Self {
            capacity,
            sprite_capacity,
            tile_capacity,
            frame_capacity,
            world_capacity,
            #[cfg(thrum_ui)]
            interface: assets.has_pictures()
                || game
                    .definition
                    .frames()
                    .iter()
                    .flatten()
                    .any(|frame| frame.uses_ui)
                || game.has_touch_bindings(),
        })
    }

    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn budget(
        &self,
        game: &super::TestGame,
        extent: [u32; 2],
    ) -> thrum_render::runtime::staging::SceneBudget {
        // Count full-size attachments before dynamic resolution. The two
        // flights share an eye's scratch sequentially across panes. Leave
        // room for the resolve, display and temporal histories as well.
        let pixels = u64::from(extent[0]) * u64::from(extent[1]);
        let eyes = u64::try_from(game.screens.active().count_for(&game.definition))
            .unwrap_or(4)
            .max(1);
        let rows = u64::from(self.frame_capacity) + u64::from(self.world_capacity);
        let deep = game.is_3d();
        let targets = pixels.saturating_mul(if deep { 112 } else { 24 });
        let mut estimated = targets.saturating_add(rows * 128);
        if deep {
            // Fixed shadow and probe working sets, plus per-eye exposure
            // and culling. Existing device leases retain immutable products.
            let instances =
                u64::from(self.capacity) * size_of::<thrum_render::abi::InstanceRecord>() as u64;
            estimated =
                estimated.saturating_add((48 + 4 * eyes) * 1024 * 1024 + instances * (2 + eyes));
            if game.definition.weather() {
                estimated = estimated
                    .saturating_add(pixels.saturating_mul(8).saturating_add(32 * 1024 * 1024));
            }
        }
        thrum_render::runtime::staging::SceneBudget {
            estimated,
            allowance: None,
        }
    }
}

impl LiveHost {
    /// Only editing source needs a way to build another game.
    #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
    pub(in crate::game::play) fn install_entry(&mut self, entry: Option<fn() -> crate::Game>) {
        self.assembly
            .as_mut()
            .expect("the host has not been prepared")
            .dev_entry = entry;
    }

    fn world(
        &mut self,
        game: SceneState<super::RunningGame>,
        #[cfg(thrum_ui)] interface: Option<SceneState<interface::Display>>,
    ) -> Result<World, GameError> {
        let clock = clock_of(&game.borrow_mut())?;
        #[cfg(target_os = "macos")]
        let interactive =
            !self.offscreen && self.proof_input.is_none() && self.window_witness.is_none();
        #[cfg(all(thrum_ui, target_os = "macos"))]
        let interactive = interactive && self.interface_script.is_none();
        #[cfg(target_os = "ios")]
        let interactive = true;
        Ok(World {
            #[cfg(not(target_arch = "wasm32"))]
            pace: super::rules::Pace::live(interactive),
            #[cfg(thrum_ui)]
            interface,
            #[cfg(all(thrum_ui, target_os = "macos"))]
            window_interface: self
                .interface_script
                .as_ref()
                .map(|_| Arc::clone(&self.window_interface)),
            #[cfg(all(thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
            pointer_position: [0.0; 2],
            #[cfg(all(thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
            pointer_buttons: [false; 3],
            scene_entry: self.scene_entry.take(),
            #[cfg(target_os = "macos")]
            proof_input: self.proof_input.take(),
            #[cfg(target_os = "macos")]
            window_record: self
                .window_witness
                .as_ref()
                .map(watched::Watched::record)
                .transpose()
                .map_err(rejected)?,

            game,
            input: Arc::clone(&self.input),
            clock,
            host_paused: false,
            #[cfg(feature = "dev")]
            dev_frames: self.dev_frames.clone(),
            #[cfg(feature = "dev")]
            next_dev_frame: None,
            #[cfg(feature = "dev")]
            overlay: None,
            overload: None,
            pad: self.pad.take(),
            #[cfg(not(thrum_flat))]
            loading: None,
            held: false,
        })
    }

    pub(super) async fn prepare_scene<V: SceneSource<Arc<PublicationPage>>>(
        &mut self,
        gpu: Gpu<'_>,
        map_source: impl FnOnce(Source) -> V,
    ) -> Result<Prepared<World, V>, GameError> {
        let SceneAssembly {
            #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
            dev_entry,
            game,
            assets,
            cooked,
            requirements,
            #[cfg(not(thrum_flat))]
            opening,
            #[cfg(all(thrum_ui, feature = "dev", target_os = "macos"))]
            output,
        } = self
            .assembly
            .take()
            .ok_or_else(|| GameError::Rejected("game was already prepared".into()))?;
        let SceneRequirements {
            capacity,
            sprite_capacity,
            tile_capacity,
            frame_capacity,
            world_capacity,
            #[cfg(thrum_ui)]
                interface: _,
        } = requirements;
        let game = SceneState::new(game);
        #[cfg(feature = "dev")]
        if let Some(link) = game.borrow_mut().session.link_mut() {
            link.adapter = Some(adapter_told(gpu.capabilities));
        }
        #[cfg(thrum_ui)]
        let bare = {
            #[cfg(feature = "dev")]
            {
                !self.has_interface && self.dev_frames.is_some()
            }
            #[cfg(not(feature = "dev"))]
            false
        };
        #[cfg(thrum_ui)]
        let interface = (self.has_interface || bare)
            .then(|| {
                let game = game.borrow_mut();
                let theme = &game.definition.theme();
                #[cfg(all(feature = "dev", target_os = "macos"))]
                if !opening {
                    return interface::Display::for_reload(Some(theme), output)
                        .map(|display| display.expect("theme present"));
                }
                interface::Display::new(theme)
            })
            .transpose()?
            .map(|display| SceneState::new(display.read_by(&self.reader)));
        let mut world = self.world(
            game.clone(),
            #[cfg(thrum_ui)]
            interface.clone().filter(|_| !bare),
        )?;
        if let Some(entry) = &mut world.scene_entry {
            entry.publish(&game.borrow_mut());
        }
        let mut scene = shape_sprite_scene(frame_capacity);
        scene.set_lighting(scene_lighting(game.borrow_mut().definition.views()));
        scene.world_capacity = world_capacity;
        #[cfg(not(thrum_flat))]
        let source_store = cooked.clone();
        #[cfg(not(thrum_flat))]
        let (assets, contribution) =
            AssetReader::prepare(assets, cooked, &mut scene, (&game.borrow_mut(), opening))?;
        #[cfg(not(thrum_flat))]
        let products = contribution.as_ref();
        #[cfg(not(thrum_flat))]
        world.loading.clone_from(&assets.loading);
        #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
        if let Some(link) = game.borrow_mut().session.link_mut() {
            link.cooked = products.map(thrum_asset_gpu::CookedAssets::stats);
            if let Some(frames) = &self.dev_frames {
                frames.costs.lock().expect("frame costs").lease =
                    products.map(thrum_asset_gpu::CookedAssets::lease);
            }
        }
        #[cfg(not(thrum_flat))]
        let (drawn, drawer) = game.borrow_mut().prepare_drawn(products).unzip();
        #[cfg(feature = "dev")]
        let over = overlay::over(&game.borrow_mut(), &mut world);
        #[cfg(not(feature = "dev"))]
        #[cfg(not(thrum_flat))]
        let over = None;
        #[cfg(not(thrum_flat))]
        let solids = {
            let game = game.borrow_mut();
            game.is_3d().then(|| {
                Solid::new(solids::Solids::new(
                    game.render_setup(),
                    capacity,
                    gpu.capabilities,
                    source_store,
                    products,
                ))
            })
        };
        #[cfg(thrum_flat)]
        let assets = AssetReader::exported(assets, cooked, &mut scene)?;
        let source = Source {
            #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
            dev_entry,
            #[cfg(all(thrum_ui, feature = "multiplayer", target_arch = "wasm32"))]
            clipboard_reply: RefCell::default(),
            game,
            #[cfg(not(thrum_flat))]
            solids,
            #[cfg(not(thrum_flat))]
            drawn3d: drawn,
            #[cfg(not(thrum_flat))]
            outdoors: None,
            #[cfg(feature = "dev")]
            overlay: world.overlay.clone(),
            clock: Cell::new(Duration::ZERO),
            drawn: Cell::new(false),
            display_window: None,
            display_dt: Cell::new(None),
            picture: None,
            rows: Vec::with_capacity(capacity as usize + 32),
            changes: Vec::new(),
            lights: Vec::new(),
            shader_values: Vec::new(),
            prior_submission: Cell::new(None),
            #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
            ticket_clipboard: Arc::clone(&self.ticket_clipboard),
            #[cfg(thrum_ui)]
            interface,
            #[cfg(all(feature = "dev", thrum_ui))]
            bare,
            #[cfg(feature = "dev")]
            asked: None,
            #[cfg(all(feature = "dev", thrum_ui, target_os = "macos"))]
            reader: self.reader.clone(),
            #[cfg(all(feature = "dev", thrum_ui, target_os = "macos"))]
            interface_output: None,
            #[cfg(all(feature = "dev", target_os = "macos"))]
            draw_policy: (self.offscreen, self.still),
            assets,
            retained: RefCell::new(Retained::new(capacity, sprite_capacity, tile_capacity)),
            reload_generation: 0,
            dropped_drawn: 0,
            #[cfg(target_arch = "wasm32")]
            last_particles: std::rc::Rc::clone(&self.last_particles),
        };
        let flat = |world, source, scene| {
            RenderWorld::new_2d_preparing(
                gpu.capabilities,
                gpu.queue,
                picture::config(&gpu),
                world,
                source,
                scene,
                SpriteSceneRequests::default(),
            )
        };
        #[cfg(thrum_flat)]
        let mut host = flat(world, map_source(source), scene).await?;
        #[cfg(not(thrum_flat))]
        let mut host = {
            #[cfg(target_os = "macos")]
            if let Some(record) = &world.window_record {
                record.device(gpu.capabilities).map_err(rejected)?;
            }
            #[cfg(target_os = "macos")]
            let governed = !self.offscreen;
            #[cfg(not(any(target_os = "macos", thrum_flat)))]
            let governed = true;
            #[cfg(target_os = "macos")]
            let still = self.still;
            #[cfg(not(target_os = "macos"))]
            let still = false;
            let hills = lands::ground(source.solids.as_deref(), still);
            let shaded = source.assets.shades.surfaces.is_some();
            let sea = source.solids.as_ref().and_then(|solids| solids.cloud_sea());
            let (mut host, parts) = if source.solids.is_some() {
                Box::pin(picture::prepare3d(gpu, world, source, governed, map_source)).await?
            } else {
                let host = flat(world, map_source(source), scene).await?;
                (host, None)
            };
            let made = outdoors::Made {
                models: contribution,
                hills,
                shaded,
            };
            outdoors::attach(&mut host, made, parts, [sea, drawer, over])?;
            host
        };
        host.finish_preparation();
        Ok(Prepared::inline(host))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::{Assets, FrameWorld, rules::RulesWorker, waiting_for_rules};
    use super::*;
    use crate::{Game, Scene};

    #[test]
    fn a_pause_does_not_change_the_source_of_an_outstanding_picture() -> crate::Result {
        let mut game = Game::new("Time").scene(|_: &mut Scene| {}).test()?;
        game.step()?;
        game.pause();
        game.step()?;
        game.step()?;
        game.unpause();
        game.step()?;
        let committed = game.committed_tick();
        #[cfg(feature = "multiplayer")]
        let game = super::super::RunningGame::Solo(Box::new(game));
        let mut host = LiveHost::assembling(game, Assets::default(), None)?;
        let game = SceneState::new(host.assembly.take().unwrap().game);
        let world = host
            .world(
                game.clone(),
                #[cfg(thrum_ui)]
                None,
            )
            .unwrap();
        let before = world.source();
        assert_eq!(before.tick, committed);
        let mut worker = RulesWorker::open().unwrap();
        worker.send(&mut game.borrow_mut())?;
        let source = world.source();
        let game = game.borrow_mut();
        let view = game.published_view();
        let advance = waiting_for_rules(&game, &world.clock, 0, Duration::ZERO);
        assert_eq!(view.tick(), 2, "animation skipped the two paused ticks");
        assert_eq!(source, before);
        assert!(Source::page(view, source).is_ok());
        assert!(
            Source::page(
                view,
                super::super::SourceTick {
                    tick: view.tick(),
                    ..source
                }
            )
            .is_err()
        );
        assert_eq!(advance.tick, committed);
        Ok(())
    }
}
