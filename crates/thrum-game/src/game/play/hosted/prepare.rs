//! A game made ready to draw: its world, its pictures and the renderer over them.

#[cfg(any(feature = "dev", not(thrum_flat)))]
use std::sync::Arc;
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use thrum_app::GameError;
use thrum_render::runtime::{RenderWorld, SpriteSceneRequests};

#[cfg(thrum_ui)]
use super::interface;
#[cfg(feature = "dev")]
use super::overlay;
use super::{
    AssetReader, Gpu, Prepared, Retained, SceneState, Source, World, bindings::Panel, clock_of,
    picture, scene_lighting, shape_sprite_scene,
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
    assets: super::Assets,
    cooked: Option<super::CookedSource>,
    pub(super) requirements: SceneRequirements,
    opening: bool,
}

/// A replacement has already checked the scene budget against the live
/// renderer before deciding that it needs a fresh set of resources.
#[cfg_attr(not(all(feature = "dev", target_os = "macos")), derive(Clone, Copy))]
pub(super) enum Start {
    Launch,
    #[cfg(all(feature = "dev", target_os = "macos"))]
    Replacement(SceneRequirements),
}

impl SceneAssembly {
    fn admit(&self, gpu: &Gpu<'_>) -> Result<(), GameError> {
        // A replacement has already charged the outgoing host and, if needed,
        // parked its targets. Only a cold entry has the whole device allowance.
        if self.opening {
            self.requirements
                .budget(&self.game, gpu.surface.extent)
                .admit_first(gpu.capabilities)?;
        }
        Ok(())
    }

    pub(super) fn new(
        game: super::RunningGame,
        mut assets: super::Assets,
        cooked: Option<super::CookedSource>,
        start: Start,
    ) -> crate::Result<(Self, Panel)> {
        assets.verify_shaders(&game)?;
        assets.keep_shaders(&game);
        let opening = matches!(start, Start::Launch);
        let requirements = match start {
            Start::Launch => SceneRequirements::of(&game, &assets)?,
            #[cfg(all(feature = "dev", target_os = "macos"))]
            Start::Replacement(requirements) => requirements,
        };
        // A replacement must pass the same settings checks even though
        // the live shell keeps its panel and any edits pending there.
        #[cfg(feature = "dev")]
        let panel = Panel::of(game.settings_panel(true)?.controls)?;
        #[cfg(not(feature = "dev"))]
        let panel = Panel::empty();
        let assembly = Self {
            #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
            dev_entry: None,
            game,
            assets,
            cooked,
            requirements,
            opening,
        };
        Ok((assembly, panel))
    }
}

pub(super) struct FrameStart {
    input: super::input::Inbox,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) pace: super::rules::Pace,
    pub(super) scene_entry: Option<super::super::scene_entry::Report>,
    #[cfg(target_os = "macos")]
    pub(super) proof_input: Option<std::path::PathBuf>,
    #[cfg(target_os = "macos")]
    pub(super) window_record: Option<watched::Record>,
    #[cfg(all(thrum_ui, target_os = "macos"))]
    pub(super) window_interface: Option<super::WindowInterface>,
    #[cfg(feature = "dev")]
    pub(super) dev_frames: Option<Arc<super::DevFrames>>,
    pub(super) pad: Option<Box<dyn super::PadRoute>>,
}

/// A single-use request. Launch and reassembly supply the same device
/// inputs. Neither rendering nor a candidate scene needs the shell.
pub(super) struct Request {
    #[cfg(not(thrum_flat))]
    pub(super) products: Arc<thrum_animation::AssetCache>,
    pub(super) assembly: SceneAssembly,
    pub(super) frame: FrameStart,
    #[cfg(target_os = "macos")]
    pub(super) draw_policy: super::DrawPolicy,
    #[cfg(thrum_ui)]
    pub(super) reader: interface::reader::Reader,
    #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
    pub(super) ticket_clipboard: super::TicketClipboard,
    #[cfg(all(thrum_ui, feature = "dev", target_os = "macos"))]
    pub(super) output: Option<thrum_app::OutputMetrics>,
    #[cfg(target_arch = "wasm32")]
    pub(super) last_particles: std::rc::Rc<Cell<(u64, usize)>>,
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

    pub(super) fn budget(
        &self,
        game: &super::TestGame,
        extent: [u32; 2],
    ) -> thrum_render::runtime::staging::SceneBudget {
        // Count full-size attachments before dynamic resolution. The two
        // flights share an eye's scratch sequentially across panes. Leave
        // room for the resolve, display and temporal histories as well.
        let eyes = u64::try_from(game.screens.active().count_for(game.definition.recipe()))
            .unwrap_or(4)
            .max(1);
        let rows = u64::from(self.frame_capacity) + u64::from(self.world_capacity);
        let deep = game.is_3d();
        let mut per_pixel = if deep { 112 } else { 24 };
        let mut estimated = rows * 128;
        if deep {
            // Fixed shadow and probe working sets, plus per-eye exposure
            // and culling. Existing device leases retain immutable products.
            let instances =
                u64::from(self.capacity) * size_of::<thrum_render::abi::InstanceRecord>() as u64;
            estimated =
                estimated.saturating_add((48 + 4 * eyes) * 1024 * 1024 + instances * (2 + eyes));
            if game.definition.weather() {
                per_pixel += 8;
                estimated = estimated.saturating_add(32 * 1024 * 1024);
            }
        }
        thrum_render::runtime::staging::SceneFootprint::new(estimated, per_pixel).at(extent)
    }
}

impl FrameStart {
    /// Start with inline ticks. Only the interactive shell may opt into
    /// lending ticks to a worker.
    pub(super) fn new(input: &super::SharedInput) -> Self {
        Self {
            input: input.inbox(),
            #[cfg(not(target_arch = "wasm32"))]
            pace: super::rules::Pace::Inline,
            scene_entry: None,
            #[cfg(target_os = "macos")]
            proof_input: None,
            #[cfg(target_os = "macos")]
            window_record: None,
            #[cfg(all(thrum_ui, target_os = "macos"))]
            window_interface: None,
            #[cfg(feature = "dev")]
            dev_frames: None,
            pad: None,
        }
    }

    pub(super) fn world(
        self,
        game: SceneState<super::RunningGame>,
        #[cfg(thrum_ui)] interface: Option<SceneState<interface::Display>>,
    ) -> Result<World, GameError> {
        let clock = clock_of(&game.borrow_mut())?;
        Ok(World {
            #[cfg(not(target_arch = "wasm32"))]
            pace: self.pace,
            #[cfg(thrum_ui)]
            interface,
            #[cfg(all(thrum_ui, target_os = "macos"))]
            window_interface: self.window_interface,
            #[cfg(all(thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
            pointer_position: [0.0; 2],
            #[cfg(all(thrum_ui, any(target_os = "macos", target_arch = "wasm32")))]
            pointer_buttons: [false; 3],
            scene_entry: self.scene_entry,
            #[cfg(target_os = "macos")]
            proof_input: self.proof_input,
            #[cfg(target_os = "macos")]
            window_record: self.window_record,
            game,
            input: self.input,
            clock,
            #[cfg(feature = "dev")]
            dev_frames: self.dev_frames,
            #[cfg(feature = "dev")]
            next_dev_frame: None,
            #[cfg(feature = "dev")]
            overlay: None,
            pad: self.pad,
            #[cfg(not(thrum_flat))]
            loading: None,
        })
    }
}

impl Request {
    /// A tool may annotate a game with no interface of its own. In that case
    /// the display draws marks but receives none of the game's input.
    #[cfg(thrum_ui)]
    fn display(&self) -> Result<Option<SceneState<interface::Display>>, GameError> {
        #[cfg(feature = "dev")]
        let annotated = self.frame.dev_frames.is_some();
        #[cfg(not(feature = "dev"))]
        let annotated = false;
        if !self.assembly.requirements.interface && !annotated {
            return Ok(None);
        }
        let theme = &self.assembly.game.definition.theme();
        #[cfg(all(feature = "dev", target_os = "macos"))]
        let display = if self.assembly.opening {
            interface::Display::new(theme)?
        } else {
            interface::Display::for_reload(Some(theme), self.output)?.expect("theme present")
        };
        #[cfg(not(all(feature = "dev", target_os = "macos")))]
        let display = interface::Display::new(theme)?;
        Ok(Some(SceneState::new(display.read_by(&self.reader))))
    }

    pub(super) async fn prepare(self, gpu: Gpu<'_>) -> Result<Prepared<World, Source>, GameError> {
        self.assembly.admit(&gpu)?;
        #[cfg(thrum_ui)]
        let interface = self.display()?;
        let SceneAssembly {
            #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
            dev_entry,
            game,
            assets,
            cooked,
            requirements,
            #[cfg(not(thrum_flat))]
            opening,
            #[cfg(thrum_flat)]
                opening: _,
        } = self.assembly;
        let SceneRequirements {
            capacity,
            sprite_capacity,
            tile_capacity,
            frame_capacity,
            world_capacity,
            #[cfg(thrum_ui)]
                interface: has_interface,
        } = requirements;
        let game = SceneState::new(game);
        #[cfg(feature = "dev")]
        if let Some(link) = game.borrow_mut().tools.link_mut() {
            link.adapter = Some(adapter_told(gpu.capabilities));
        }
        #[cfg(all(feature = "dev", thrum_ui))]
        let bare = !has_interface && interface.is_some();
        let mut world = self.frame.world(
            game.clone(),
            #[cfg(thrum_ui)]
            interface.clone().filter(|_| has_interface),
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
        let (assets, contribution) = {
            let game = game.borrow_mut();
            AssetReader::prepare(
                assets,
                self.products,
                cooked,
                &mut scene,
                game.published_view(),
                game.is_3d(),
                opening,
            )?
        };
        #[cfg(not(thrum_flat))]
        let products = contribution.as_ref();
        #[cfg(not(thrum_flat))]
        world.loading.clone_from(&assets.loading);
        #[cfg(all(feature = "dev", any(target_os = "macos", target_arch = "wasm32")))]
        if let Some(link) = game.borrow_mut().tools.link_mut() {
            link.cooked = products.map(thrum_asset_gpu::CookedAssets::stats);
            if let Some(frames) = &world.dev_frames {
                frames.costs().lease = products.map(thrum_asset_gpu::CookedAssets::lease);
            }
        }
        #[cfg(not(thrum_flat))]
        let (drawn, drawer) = {
            let game = game.borrow_mut();
            game.definition
                .art()
                .drawn
                .filter(|_| game.is_3d())
                .and_then(|initialize| {
                    super::drawn3d::prepare(initialize, products, game.max_particle_capacity())
                })
                .unzip()
        };
        #[cfg(feature = "dev")]
        let over = world.dev_frames.as_ref().and_then(|frames| {
            let (overlay, entry) = overlay::over(frames, game.borrow_mut().is_3d());
            world.overlay = Some(overlay);
            entry
        });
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
            ticket_clipboard: self.ticket_clipboard,
            #[cfg(thrum_ui)]
            interface,
            #[cfg(all(feature = "dev", thrum_ui))]
            bare,
            #[cfg(feature = "dev")]
            asked: None,
            #[cfg(all(feature = "dev", thrum_ui, target_os = "macos"))]
            reader: self.reader,
            #[cfg(all(feature = "dev", thrum_ui, target_os = "macos"))]
            interface_output: None,
            #[cfg(all(feature = "dev", target_os = "macos"))]
            draw_policy: self.draw_policy,
            assets,
            retained: RefCell::new(Retained::new(capacity, sprite_capacity, tile_capacity)),
            reload_generation: 0,
            dropped_drawn: 0,
            #[cfg(target_arch = "wasm32")]
            last_particles: self.last_particles,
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
        let mut host = flat(world, source, scene).await?;
        #[cfg(not(thrum_flat))]
        let mut host = {
            #[cfg(target_os = "macos")]
            if let Some(record) = &world.window_record {
                record.device(gpu.capabilities).map_err(rejected)?;
            }
            #[cfg(target_os = "macos")]
            let governed = self.draw_policy == super::DrawPolicy::Window;
            #[cfg(not(any(target_os = "macos", thrum_flat)))]
            let governed = true;
            #[cfg(target_os = "macos")]
            let still = self.draw_policy.needs_settled_ground();
            #[cfg(not(target_os = "macos"))]
            let still = false;
            let hills = source.solids.as_deref().and_then(solids::Solids::hills);
            let hills = lands::ground(hills, still);
            let shaded = source.assets.shades.surfaces.is_some();
            let sea = source.solids.as_ref().and_then(|solids| solids.cloud_sea());
            let (mut host, parts) = if source.solids.is_some() {
                Box::pin(picture::prepare3d(gpu, world, source, governed)).await?
            } else {
                let host = flat(world, source, scene).await?;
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
    use super::super::{
        Assets, DeviceEvent, FrameWorld, SharedInput, rules::RulesWorker, waiting_for_rules,
    };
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
        let (assembly, _) = SceneAssembly::new(game, Assets::default(), None, Start::Launch)?;
        let game = SceneState::new(assembly.game);
        let input = SharedInput::default();
        let mut world = FrameStart::new(&input)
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
        input.push(DeviceEvent::FocusLost);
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
        // Asking about the picture cannot take events needed by the next frame.
        let mut queued = world.input.drain();
        assert!(matches!(queued.next(), Some(DeviceEvent::FocusLost)));
        assert!(queued.next().is_none());
        Ok(())
    }
}
