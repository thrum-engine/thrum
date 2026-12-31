//! One picture of the running game: its frame functions, and the 3D scene it shows.
//!
//! The renderer asks for a view at times when no picture is drawn, such as a resize or a new
//! device. Those answers come from the last picture, so the frame functions run exactly once for
//! each picture the player sees.
use std::sync::Arc;

#[cfg(not(thrum_flat))]
use thrum_app::device_picture;
use thrum_app::{GameError, Gpu};
use thrum_core::sim::PublicationPage;
#[cfg(feature = "dev")]
use thrum_render::governor::{ChangeReason, GivesWay, Order, QualityState};
use thrum_render::{
    abi::AbiError,
    error::RenderError,
    extract::SourceTick,
    runtime::{FrameConfig, FrameError},
};

use super::Source;
#[cfg(not(thrum_flat))]
use super::World;
#[cfg(not(thrum_flat))]
use super::{outdoors, solids::Solids};
#[cfg(not(thrum_flat))]
use crate::frame::draw3d::writer::UsesDraw3d;
#[cfg(not(thrum_flat))]
use thrum_render::runtime::{RenderWorld, SceneFrame};

pub(super) const fn config(gpu: &Gpu<'_>) -> FrameConfig {
    FrameConfig {
        render_extent: gpu.surface.extent,
        surface: Some(gpu.surface),
    }
}

/// Name the limits a game can lower when its rows are more than the device holds.
pub(super) fn too_large(limit: u32, error: FrameError) -> GameError {
    let FrameError::Render(RenderError::Abi(AbiError::TableCapacity)) = error else {
        return error.into();
    };
    let refused = crate::Error::refused(
        "T0217",
        "Game::max_entities",
        format!(
            "this device cannot hold the models of {limit} entities and of the scenes' level_shapes at once"
        ),
        "Lower the number given to Game::max_entities, or to a scene's level_shapes.",
    );
    GameError::Rejected(refused.to_string())
}

/// Prepare the window of a 3D game.
#[cfg(not(thrum_flat))]
pub(super) async fn prepare3d(
    gpu: Gpu<'_>,
    world: World,
    mut source: Source,
    governed: bool,
) -> Result<(RenderWorld<World, Source>, Option<outdoors::Parts>), GameError> {
    let solids = source.solids()?;
    let (look, reconstruction) = solids.look();
    let limit = solids.limit();
    let mut scene = solids.scene().map_err(FrameError::Render)?;
    if source.game.borrow_mut().definition.weather() {
        scene.rain = Some(solids.standing());
    }
    source.assets.shades.prepare(&mut scene);
    let (outdoors, parts) =
        outdoors::prepare(source.game.borrow_mut().published_view(), &mut scene)?;
    source.outdoors = Some(outdoors);
    let mut host = RenderWorld::new_preparing(
        gpu.capabilities,
        gpu.queue,
        config(&gpu),
        world,
        source,
        scene,
        device_picture::FALLBACK_EXPOSURE,
    )
    .await
    .map_err(|error| too_large(limit, error))?;
    if governed {
        device_picture::govern(&look, reconstruction, &mut host)?;
    }
    Ok((host, Some(parts)))
}

/// The governor's answers that an agent reads.
#[cfg(feature = "dev")]
struct Governed {
    state: QualityState,
    order: Order,
    spent: bool,
    budget: std::time::Duration,
}

/// What a governed picture has given up to hold the display's rate, and why.
#[cfg(feature = "dev")]
fn rate(governed: Option<Governed>, screen_hertz: u32) -> serde_json::Value {
    let Some(governed) = governed else {
        return serde_json::json!({
            "governed": false,
            "why": "Only smooth edges in a window, a page or a phone give way. An offscreen picture keeps its full size and quality.",
        });
    };
    let state = governed.state;
    let gave_way: Vec<_> = governed
        .order
        .parts()
        .filter(|part| state.level(*part) > 0)
        .map(|part| match part {
            GivesWay::Size => serde_json::json!({
                "part": part.name(), "to_percent": state.scale.percent(),
            }),
            _ if state.level(part) == 1 => {
                serde_json::json!({"part": part.name(), "how": "a step"})
            }
            _ => serde_json::json!({"part": part.name(), "how": "all it can"}),
        })
        .collect();
    let why = match state.reason {
        _ if gave_way.is_empty() && state.refreshes == 1 => "Nothing gives way.",
        ChangeReason::Thermal => "The device is hot.",
        ChangeReason::Recovery => "Pictures were late, and there is room to give some of it back.",
        ChangeReason::Initial | ChangeReason::OverBudget => "Pictures were late.",
    };
    serde_json::json!({
        "governed": true,
        "screen_hertz": screen_hertz,
        "pictures_a_second": screen_hertz / u32::from(state.refreshes.max(1)),
        "picture_may_take_ms": governed.budget.as_secs_f64() * 1e3,
        "order": governed.order.parts().map(GivesWay::name).collect::<Vec<_>>(),
        "gave_way": gave_way,
        "all_given": governed.spent,
        "limited_by": state.limit.name(),
        "why": why,
    })
}

/// Tell an agent's `status` what a picture gave up to hold the display's rate, when that changes.
#[cfg(feature = "dev")]
fn report_rate(host: &RenderWorld<World, Source>, solids: &Solids) {
    let interval = host.governor_interval();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a display shows a few hundred pictures a second at most"
    )]
    let hertz = interval
        .filter(|interval| !interval.is_zero())
        .map_or(0, |interval| interval.as_secs_f64().recip().round() as u32);
    if !solids.rate_changed(host.governor_state(), hertz) {
        return;
    }
    let governed = host.governor_frame().map(|frame| Governed {
        state: frame.state,
        order: frame.order,
        spent: frame.spent,
        budget: frame.budget,
    });
    let rate = rate(governed, hertz);
    if let Some(link) = host.source().game.borrow_mut().tools.link_mut() {
        link.rate = Some(rate);
    }
}

/// Tell an agent's `status` what each part of the look became, when that changes.
#[cfg(feature = "dev")]
pub(super) fn report_look(host: &RenderWorld<World, Source>) {
    let source = host.source();
    let Some(solids) = &source.solids else {
        return;
    };
    report_rate(host, solids);
    let Some(parts) = solids.report(host.resolved_look()) else {
        return;
    };
    if let Some(link) = source.game.borrow_mut().tools.link_mut() {
        link.look = Some(parts);
    }
}

impl Source {
    /// The page this picture shows, if it is still the published one.
    pub(super) fn page(
        game: crate::game::screen::published::PublishedView<'_>,
        source: SourceTick,
    ) -> Result<Arc<PublicationPage>, String> {
        Some(&game.presentation.published().current().page)
            .filter(|page| super::published_source(page) == source)
            .cloned()
            .ok_or_else(|| "the published pair changed before the frame ran".to_owned())
    }

    /// Run the frame functions of one picture, and say how many seconds after the last it is. A
    /// trace already evaluated its own, so its picture shows what they left.
    #[expect(clippy::cast_precision_loss, reason = "surface dimensions fit a float")]
    pub(super) fn draw(
        &self,
        source: SourceTick,
        alpha: f32,
        extent: [u32; 2],
    ) -> Result<f32, String> {
        if let Some(dt) = self.display_dt.get() {
            return Ok(dt);
        }
        let extent = self.display_window.unwrap_or(extent);
        let mut game = self.game.borrow_mut();
        Self::page(game.published_view(), source)?;
        let now = game.screens.active().primary().observed;
        let dt = now.saturating_sub(self.clock.replace(now)).as_secs_f32();
        let extent = extent.map(|axis| axis as f32);
        #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
        let ticket_written = self
            .ticket_clipboard
            .lock()
            .expect("ticket clipboard")
            .written
            .take();
        #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
        if let Some(written) = ticket_written {
            game.session.network_mut().connection.ticket_copy_result = Some(written);
        }
        if game.frozen_trace() {
            // A replay on a page needs the rigs before it can continue.
            #[cfg(not(thrum_flat))]
            if let Some(props) = &self.assets.props {
                props.lend_gaits(
                    &self.assets.catalog.models,
                    game.screens.active_mut().viewers_mut(),
                );
            }
        } else {
            #[cfg(feature = "dev")]
            let dt = game.picture_dt(dt, extent);
            game.draw_sample_with(dt, Some(alpha), Some(extent), |viewers| {
                #[cfg(not(thrum_flat))]
                if let Some(props) = &self.assets.props {
                    props.lend_gaits(&self.assets.catalog.models, viewers);
                }
                #[cfg(thrum_flat)]
                let _ = viewers;
            })
            .map_err(|error| error.to_string())?;
        }
        #[cfg(all(thrum_ui, feature = "multiplayer", target_os = "macos"))]
        if let Some(ticket) = game
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .lobby
            .ticket_copy
            .get_mut()
            .take()
        {
            self.ticket_clipboard.lock().expect("ticket clipboard").copy = Some(ticket);
        }
        #[cfg(all(thrum_ui, feature = "multiplayer", target_arch = "wasm32"))]
        {
            if let Some(written) = self.clipboard_reply.borrow().take() {
                game.session.network_mut().connection.ticket_copy_result = Some(written);
            }
            if let Some(text) = game
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .lobby
                .ticket_copy
                .get_mut()
                .take()
            {
                let answer = std::rc::Rc::new(std::cell::Cell::new(None));
                self.clipboard_reply.replace(std::rc::Rc::clone(&answer));
                super::super::web::clipboard::copy_text(&text, answer);
            }
        }
        self.drawn.set(true);
        if self.display_window.is_some() {
            self.display_dt.set(Some(dt));
        }
        Ok(dt)
    }

    #[cfg(not(thrum_flat))]
    pub(super) fn solids(&self) -> Result<&Solids, FrameError> {
        self.solids
            .as_deref()
            .ok_or(FrameError::InvalidState("the game has a 2D camera"))
    }

    /// Draw one picture of a 3D scene.
    #[cfg(not(thrum_flat))]
    pub(super) fn frame3d(
        &self,
        source: SourceTick,
        alpha: f32,
        extent: [u32; 2],
    ) -> Result<SceneFrame, FrameError> {
        let solids = self.solids()?;
        if let Some(drawn) = &self.drawn3d {
            let game = self.game.borrow_mut();
            let uses = |uses: Option<&UsesDraw3d>| uses.map(|uses| uses.thrown.set(drawn.thrown()));
            game.screens
                .active()
                .eye()
                .with_value::<UsesDraw3d, _>(uses);
        }
        let seconds = self
            .draw(source, alpha, extent)
            .map_err(FrameError::Scene)?;
        self.assets
            .shades
            .show(self.game.borrow_mut().published_view(), solids.layout());
        if let Some(props) = &self.assets.props {
            let models = &self.assets.catalog.models;
            let made = (&models[..], self.assets.shades.surfaces.as_ref());
            let shown = props.show(
                made,
                &solids.cuts(),
                self.game.borrow_mut().published_view(),
                source,
                alpha,
            );
            if let Some(loading) = &self.assets.loading {
                loading.borrow_mut().shown(&shown);
            }
        }
        #[cfg(feature = "dev")]
        self.show_overlay(source, alpha, extent);
        if let Some(outdoors) = &self.outdoors {
            let moment = (source, alpha);
            outdoors.show(
                self.game.borrow_mut().published_view(),
                &self.assets,
                moment,
            )?;
        }
        solids.show_grass(self.game.borrow_mut().published_view(), source, alpha);
        let mut frame = solids.frame(self.game.borrow_mut().published_view(), extent)?;
        frame.view = frame.view.with_picture_seconds(seconds);
        #[cfg(feature = "weather")]
        if let Some(outdoors) = &self.outdoors {
            let moment = (source, alpha);
            frame.view =
                outdoors.rain(self.game.borrow_mut().published_view(), moment, &frame.view)?;
        }
        if let Some(drawn) = &self.drawn3d {
            let game = self.game.borrow_mut();
            drawn.write(game.screens.active().eye(), &self.assets.catalog);
            #[cfg(target_arch = "wasm32")]
            {
                let looks = game.screens.active().eye().looks.borrow();
                let info = looks.particles.as_deref();
                let info = info.map_or((0, 0), |p| (p.last_settle_ns, p.settled3d.len()));
                self.last_particles.set(info);
            }
        }
        Ok(frame)
    }

    /// The view of the last picture, or of a scene's first one, for a target that is being
    /// prepared.
    #[cfg(not(thrum_flat))]
    pub(super) fn view3d(&self, extent: [u32; 2]) -> Result<SceneFrame, FrameError> {
        self.solids()?
            .frame(self.game.borrow_mut().published_view(), extent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_the_device_cannot_hold_names_the_limit_to_lower() {
        let full = || FrameError::Render(RenderError::Abi(AbiError::TableCapacity));
        let said = too_large(900_000, full()).to_string();
        assert!(said.contains("T0217") && said.contains("900000"), "{said}");
        assert!(said.contains("Game::max_entities"), "{said}");
        let other = too_large(9, FrameError::InvalidState("busy")).to_string();
        assert!(other.contains("busy"), "{other}");
    }
    /// What an agent reads after a second of pictures that each took the graphics chip and the
    /// slowest thread so long, on a 120 Hz screen.
    #[cfg(feature = "dev")]
    fn told(graphics_ms: u64, processor_ms: u64) -> serde_json::Value {
        use std::time::Duration;
        use thrum_render::{
            governor::{DisplayRecord, FrameCost, Governor, ThermalState, TimingSource},
            synthetic::RenderScale,
        };

        let display = DisplayRecord {
            interval: Duration::from_secs_f64(1.0 / 120.0),
            thermal: ThermalState::Nominal,
        };
        let order = Order::new(&[GivesWay::Air, GivesWay::Size]);
        let mut governor =
            Governor::new(RenderScale::Native, display).with_order(order, &GivesWay::ALL);
        for picture in 1..=8_u64 {
            let now = display.interval * u32::try_from(picture).expect("a few pictures");
            governor.boundary(now, display, false);
            let graphics = Duration::from_millis(graphics_ms);
            governor.observe(
                picture,
                governor.mark(),
                FrameCost {
                    elapsed: graphics,
                    scale_dependent: graphics,
                    processor: Duration::from_millis(processor_ms),
                    world: Duration::ZERO,
                    updates: 0,
                    source: TimingSource::Gpu,
                },
            );
            governor.commit(now);
        }
        rate(
            Some(Governed {
                state: governor.state(),
                order: governor.order(),
                spent: governor.spent(),
                budget: governor.budget(),
            }),
            120,
        )
    }

    #[cfg(feature = "dev")]
    #[test]
    fn status_says_what_gave_way_and_what_held_the_pictures_up() {
        let heavy = told(20, 2);
        assert_eq!(heavy["order"], serde_json::json!(["air", "size"]));
        assert_eq!(heavy["limited_by"], "the graphics chip", "{heavy}");
        assert_eq!(heavy["gave_way"][0]["part"], "air", "{heavy}");
        assert_eq!(heavy["why"], "Pictures were late.", "{heavy}");
        assert_eq!(heavy["screen_hertz"], 120, "{heavy}");

        // A slow thread takes no quality with it.
        let slow = told(2, 20);
        assert_eq!(slow["gave_way"], serde_json::json!([]), "{slow}");
        assert_ne!(slow["limited_by"], heavy["limited_by"], "{slow}");

        assert_eq!(rate(None, 0)["governed"], false);
    }
}
