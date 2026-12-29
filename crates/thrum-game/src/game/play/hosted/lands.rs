//! The hills a 3D scene stands on, for the part of the picture that draws them.
use std::sync::Arc;

use thrum_asset_gpu::CookedSource;
use thrum_land_gpu::{Feed, Ground, MadeSoil, Pictures, Shown, SoilLook};

use thrum_render::extract::SourceTick;

use super::solids::Solids;
use crate::{
    Entity, Model, Terrain, Transform3d, WeatherDetail,
    game::TestGame,
    level3d::{Held, Recipe, Soil, SoilAsset},
};

mod meadow;
mod pictures;
use meadow::Trodden;
pub(super) use meadow::air;
pub(super) use pictures::Cooked;

/// What a scene's ground is made of, kept while it is shown.
#[derive(Clone)]
pub(super) struct Lands {
    executor: thrum_core::sim::Executor,
    feed: Feed,
    shown: Option<Shown>,
    cooked: Cooked,
    trodden: Trodden,
    /// The level whose pieces the grass keeps clear of.
    clear_of: Option<Arc<Recipe>>,
    /// Blade density percentage derived from `Look::weather`.
    grass_percent: u32,
}

/// Blade density in hundredths of full coverage for a weather detail tier.
const fn grass_percent_for(detail: WeatherDetail) -> u32 {
    match detail {
        WeatherDetail::Low => 26,
        WeatherDetail::Medium => 55,
        WeatherDetail::High | WeatherDetail::Ultra => 100,
    }
}

/// The soils that Thrum makes, in the order `SoilAsset::MADE` has them.
pub(super) const MADE: [MadeSoil; SoilAsset::MADE.len()] = [
    MadeSoil::Grass,
    MadeSoil::Rock,
    MadeSoil::Mud,
    MadeSoil::Snow,
    MadeSoil::Sand,
    MadeSoil::Gravel,
];

impl Lands {
    /// For a game that has hills in a scene, or stands on some with soils already.
    pub(super) fn of(game: &TestGame, cooked: Option<CookedSource>) -> Option<Self> {
        Self::needed(game).then(|| {
            let mut lands = Self {
                executor: thrum_core::sim::Executor::for_world(
                    game.session.world.runtime.crew_policy(),
                ),
                feed: Feed::default(),
                shown: None,
                cooked: Cooked::new(cooked),
                trodden: Trodden::default(),
                clear_of: None,
                grass_percent: grass_percent_for(game.presentation.look.weather),
            };
            lands.follow(&game.session.world.authority.state.environment.level3d);
            lands
        })
    }

    /// For the game that a reload brings, which whatever draws the last one's hills shows next.
    #[cfg(feature = "dev")]
    pub(super) fn again(last: Option<&Self>, game: &TestGame) -> Option<Self> {
        let Some(last) = last.filter(|_| Self::needed(game)) else {
            return Self::of(game, None);
        };
        let mut lands = last.clone();
        lands.executor =
            thrum_core::sim::Executor::for_world(game.session.world.runtime.crew_policy());
        lands.grass_percent = grass_percent_for(game.presentation.look.weather);
        lands.follow(&game.session.world.authority.state.environment.level3d);
        Some(lands)
    }

    /// Read the pictures of soils from here, which a reload may bring.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn read(&mut self, cooked: Option<CookedSource>, level: &Held) {
        self.cooked = Cooked::new(cooked);
        self.follow(level);
    }

    /// Whether a game shows any ground that this draws.
    pub(super) fn needed(game: &TestGame) -> bool {
        let mut grounds = game
            .definition
            .views
            .iter()
            .filter_map(|view| view.ground.as_ref());
        grounds.any(|ground| ground.land().is_some())
            || game
                .session
                .world
                .authority
                .state
                .environment
                .level3d
                .land()
                .is_some()
    }

    /// What draws it, for the scene to take.
    pub(super) fn ground(&self) -> Ground {
        Ground::new(self.feed.clone())
            .with_executor(self.executor)
            .with_grass_percent(self.grass_percent)
    }

    /// Show what the level stands on now, in the soils as they were last cooked.
    pub(super) fn follow(&mut self, level: &Held) {
        let land = level.land();
        let same = match (land, &self.shown) {
            (Some(land), Some(shown)) => Arc::ptr_eq(land.land(), &shown.land),
            (None, None) => true,
            _ => false,
        };
        let saved = {
            let soils = land.map_or(&[][..], |land| land.soils());
            self.cooked.follow(soils.iter().map(|soil| soil.made_of))
        };
        if !same || saved {
            self.shown = land.map(|land| self.look(land));
        }
        // Another build of the game may have shown its own since.
        self.feed.show(self.shown.clone());
        let known = |clear_of: &Arc<Recipe>| Arc::ptr_eq(clear_of, &level.recipe);
        if self.has_grass() && !self.clear_of.as_ref().is_some_and(known) {
            self.clear_of = Some(Arc::clone(&level.recipe));
            let pieces = level.shapes().map(|placed| meadow::piece(&placed));
            self.feed.build(pieces.collect());
        }
    }

    /// Ask anew who stands in the grass near an eye, or anywhere while nobody has looked yet.
    pub(super) fn ask_who_stands(&mut self, game: crate::game::PublishedView<'_>) {
        let grass = self.has_grass();
        self.trodden.ask(grass, meadow::Eyes::of(game));
    }

    /// Somebody stands here in a tick, and may have moved in it.
    pub(super) fn stands(&mut self, entity: Entity, model: &Model, at: Transform3d, moved: bool) {
        self.trodden.stands(entity, model, at, moved);
    }

    /// Tell the grass of a picture what blows over it and who walks through it.
    pub(super) fn show_grass(
        &mut self,
        game: crate::game::PublishedView<'_>,
        source: SourceTick,
        alpha: f32,
    ) {
        if self.has_grass() {
            self.feed.blow(air(game, source, alpha));
            let walkers = self.parted(game, source, alpha);
            self.feed.part(walkers);
        }
    }

    /// Round whom the grass of a picture parts.
    pub(super) fn parted(
        &mut self,
        game: crate::game::PublishedView<'_>,
        source: SourceTick,
        alpha: f32,
    ) -> Vec<thrum_land_gpu::Walker> {
        self.trodden.walkers(game, source, alpha)
    }

    fn has_grass(&self) -> bool {
        let shown = self.shown.as_ref();
        shown.is_some_and(|shown| shown.soils.iter().any(|soil| soil.grass.is_some()))
    }

    fn look(&self, terrain: &Terrain) -> Shown {
        Shown {
            land: Arc::clone(terrain.land()),
            soils: terrain.soils().iter().map(|soil| self.soil(soil)).collect(),
        }
    }

    fn soil(&self, soil: &Soil) -> SoilLook {
        let place = SoilAsset::MADE
            .iter()
            .position(|(made, _)| *made == soil.made_of);
        let plain = soil.made_of.material();
        let [r, g, b, _] = plain.color.0.map(crate::Num::float);
        let made = place.map(|place| (Pictures::Made(MADE[place]), [r, g, b]));
        let pictured = made.or_else(|| {
            let held = self.cooked.pictures(soil.made_of)?;
            Some((Pictures::Held(Arc::clone(held)), held.far_colour()))
        });
        let (pictures, colour, far_colour) = match pictured {
            // A picture has its own colours.
            Some((pictures, far_colour)) => (pictures, [1.0; 3], far_colour),
            None => (Pictures::None, [r, g, b], [r, g, b]),
        };
        SoilLook {
            pictures,
            covers: soil.covers.float(),
            colour,
            far_colour,
            roughness: plain.roughness.float(),
            metal: if plain.metal { 1.0 } else { 0.0 },
            cliff: soil.is_steep(),
            grass: soil
                .grown()
                .map(|grown| meadow::look(grown, soil.made_of, far_colour)),
        }
    }
}

/// What draws the hills a scene stands on, for a game with some. A `still` waits in every picture until
/// all of its ground is there.
pub(super) fn ground(solids: Option<&Solids>, still: bool) -> Option<Ground> {
    let hills = solids.and_then(Solids::hills)?;
    hills.feed().wait(still);
    Some(hills)
}

#[cfg(test)]
mod tests {
    use thrum_render::contribution::FeatureQuality as _;

    use super::*;
    use crate::{Game, Layer, Look, Scene};

    #[test]
    fn weather_detail_maps_to_expected_grass_percent() {
        assert_eq!(grass_percent_for(WeatherDetail::Low), 26);
        assert_eq!(grass_percent_for(WeatherDetail::Medium), 55);
        assert_eq!(grass_percent_for(WeatherDetail::High), 100);
        assert_eq!(grass_percent_for(WeatherDetail::Ultra), 100);
    }

    #[test]
    fn lands_ground_wires_grass_percent_from_look_weather() {
        const LAYER: Layer = Layer::new("ground");
        for (detail, expected) in [
            (WeatherDetail::Low, 26),
            (WeatherDetail::Medium, 55),
            (WeatherDetail::High, 100),
            (WeatherDetail::Ultra, 100),
        ] {
            let game = Game::new("Meadow")
                .look(Look::standard().weather(detail))
                .scene(|scene: &mut Scene| {
                    scene.ground(Terrain::flat(64).on(LAYER));
                })
                .test()
                .expect("a game");
            let lands = Lands::of(&game, None).expect("lands");
            let ground = lands.ground();
            let knob = &ground.quality_knobs()[0];
            assert_eq!(knob.value, expected, "{detail:?}");
            let steps = knob.governor_steps.expect("governor steps");
            assert!(
                steps.iter().all(|&step| step <= expected),
                "{detail:?}: {steps:?}"
            );
        }
    }
}
