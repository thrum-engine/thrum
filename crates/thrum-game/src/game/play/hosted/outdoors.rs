//! Base 3D draws the woods. Weather and water can each be left out of a page.
//! Their places are chosen when preparing the scene, including for a player who
//! joins from an image and never ran the rules that poured its lakes.

use thrum_app::GameError;
use thrum_render::{
    contribution::{FeatureEntry, FeaturePlace, FeatureTable},
    extract::SourceTick,
    runtime::{FrameError, FrameWorld, RenderWorld, SceneSource},
    synthetic::SyntheticScene,
};

use super::super::hosted_assets::AssetReader;

#[cfg(feature = "weather")]
mod clouds;
#[cfg(feature = "weather")]
mod rain;
#[cfg(feature = "water")]
mod water;
mod wood;

/// What is drawn beside the rows of a scene that is no weather, no water and no wood.
pub(super) struct Made {
    /// The game's model files.
    pub(super) models: Option<thrum_asset_gpu::CookedAssets>,
    /// The hills it stands on.
    pub(super) hills: Option<thrum_land_gpu::Ground>,
    /// Whether shapes may wear a surface shader of the game's.
    pub(super) shaded: bool,
}

/// Attach what is drawn beside the rows of a scene: the game's model files, the hills it stands on, its
/// woods, its water, the clouds over that, and what is drawn `late`: a sea of cloud below it all, then
/// what `Draw3d` drew, which hangs before all of them, the falling rain, and over the whole picture what
/// the tools show.
pub(super) fn attach<W: FrameWorld, V: SceneSource<W::Page>>(
    host: &mut RenderWorld<W, V>,
    made: Made,
    parts: Option<Parts>,
    late: [Option<Box<dyn FeatureEntry>>; 3],
) -> Result<(), GameError> {
    let shapes = made
        .shaded
        .then(thrum_asset_gpu::shaded::ShadedShapes::default);
    let beside = made
        .models
        .map(member)
        .into_iter()
        .chain(shapes.map(member));
    let mut members: Vec<_> = beside.chain(made.hills.map(member)).collect();
    if let Some(parts) = parts {
        // A wood hides much of the ground, which is then never lit.
        let mut list = FeatureTable::new(Vec::new());
        list.push_place(parts.wood);
        for part in members {
            list.push(part);
        }
        #[cfg(feature = "water")]
        list.push_place(parts.water);
        #[cfg(feature = "weather")]
        if let Some(shade) = parts.sky {
            list.push(member(shade));
        }
        let [below, drawn, over] = late;
        for part in below.into_iter().chain(drawn) {
            list.push(part);
        }
        #[cfg(feature = "weather")]
        list.push_place(parts.rain);
        if let Some(over) = over {
            list.push(over);
        }
        return Ok(host.set_scene_contribution(Box::new(list))?);
    }
    members.extend(late.into_iter().flatten());
    match members.len() {
        0 => {}
        1 => host.set_scene_contribution(members.remove(0))?,
        _ => host.set_scene_contribution(Box::new(FeatureTable::new(members)))?,
    }
    Ok(())
}

fn member(part: impl FeatureEntry + 'static) -> Box<dyn FeatureEntry> {
    Box::new(part)
}

/// The publishers run each frame. The scene holds the matching places.
pub(super) struct Outdoors {
    woods: wood::Woods,
    #[cfg(feature = "water")]
    lakes: water::Lakes,
    #[cfg(feature = "weather")]
    clouds: Option<clouds::Clouds>,
    #[cfg(feature = "weather")]
    rains: rain::Rains,
}

pub(super) struct Parts {
    wood: FeaturePlace,
    #[cfg(feature = "water")]
    water: FeaturePlace,
    #[cfg(feature = "weather")]
    sky: Option<thrum_clouds::Shade>,
    #[cfg(feature = "weather")]
    rain: FeaturePlace,
}

/// Test the state too. A scene or an incoming image may add a lake after startup.
#[cfg(not(all(feature = "weather", feature = "water")))]
fn missing(game: crate::game::screen::published::PublishedView<'_>) -> Result<(), String> {
    let refusal = |name, feature| {
        crate::Error::refused(
            "T0623",
            name,
            format!("this 3D scene needs {feature}, and this engine has no part that draws it"),
            format!(
                "Depend on the one crate thrum, or turn on the {feature} feature of thrum-game."
            ),
        )
        .to_string()
    };
    #[cfg(not(feature = "weather"))]
    if game.definition.weather() {
        return Err(refusal("scene.weather", "weather"));
    }
    #[cfg(not(feature = "water"))]
    if game.state().environment.level3d.flooded().is_some() {
        return Err(refusal("level.pour", "water"));
    }
    Ok(())
}

pub(super) fn prepare(
    game: crate::game::screen::published::PublishedView<'_>,
    scene: &mut SyntheticScene,
) -> Result<(Outdoors, Parts), GameError> {
    #[cfg(not(all(feature = "weather", feature = "water")))]
    missing(game).map_err(GameError::Rejected)?;
    #[cfg(not(any(feature = "weather", feature = "water")))]
    let _ = scene;
    #[cfg(feature = "weather")]
    let (clouds, sky) = clouds::prepare(game, scene)?.unzip();
    #[cfg(feature = "water")]
    let (lakes, water) = water::prepare(game, scene)?;
    let (woods, wood) = wood::prepare(game);
    #[cfg(feature = "weather")]
    let (rains, rain) = prepare_rain(game);
    Ok((
        Outdoors {
            woods,
            #[cfg(feature = "water")]
            lakes,
            #[cfg(feature = "weather")]
            clouds,
            #[cfg(feature = "weather")]
            rains,
        },
        Parts {
            wood,
            #[cfg(feature = "water")]
            water,
            #[cfg(feature = "weather")]
            sky,
            #[cfg(feature = "weather")]
            rain,
        },
    ))
}

#[cfg(feature = "weather")]
fn prepare_rain(
    game: crate::game::screen::published::PublishedView<'_>,
) -> (rain::Rains, FeaturePlace) {
    rain::prepare(
        game.state().weather(),
        game.state().environment.level3d.land().is_some(),
    )
}

#[cfg(feature = "weather")]
fn show_rain(
    rains: &rain::Rains,
    game: crate::game::screen::published::PublishedView<'_>,
    (source, alpha): (SourceTick, f32),
    view: &thrum_render::synthetic::SyntheticView,
) -> Result<thrum_render::synthetic::SyntheticView, FrameError> {
    let air = super::lands::air(game, source, alpha);
    let looks = game.presentation.eye().looks.borrow();
    let input = rain::Input {
        weather: game.state().weather(),
        has_land: game.state().environment.level3d.land().is_some(),
        air,
        detail: game.presentation.look().weather,
        lights: &looks.lamps.lights,
    };
    rains.over(input, view)
}

impl Outdoors {
    pub(super) fn show(
        &self,
        game: crate::game::screen::published::PublishedView<'_>,
        assets: &AssetReader,
        (source, alpha): (SourceTick, f32),
    ) -> Result<(), FrameError> {
        #[cfg(not(all(feature = "weather", feature = "water")))]
        missing(game).map_err(FrameError::Scene)?;
        #[cfg(feature = "weather")]
        if let Some(clouds) = &self.clouds {
            clouds.show(game, source.tick)?;
        }
        #[cfg(feature = "water")]
        self.lakes.show(game);
        self.woods.show(game, assets, source, alpha);
        Ok(())
    }

    #[cfg(feature = "weather")]
    pub(super) fn rain(
        &self,
        game: crate::game::screen::published::PublishedView<'_>,
        moment: (SourceTick, f32),
        view: &thrum_render::synthetic::SyntheticView,
    ) -> Result<thrum_render::synthetic::SyntheticView, FrameError> {
        show_rain(&self.rains, game, moment, view)
    }

    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn draws(
        outside: Option<&Self>,
        game: crate::game::screen::published::PublishedView<'_>,
    ) -> bool {
        #[cfg(not(all(feature = "weather", feature = "water")))]
        if missing(game).is_err() {
            return false;
        }
        #[cfg(feature = "weather")]
        return outside
            .is_some_and(|drawing| drawing.clouds.is_some() == game.definition.weather());
        #[cfg(not(feature = "weather"))]
        outside.is_some()
    }

    #[cfg(any(feature = "weather", feature = "water"))]
    pub(super) fn take_notice(&self) -> Option<String> {
        #[cfg(feature = "weather")]
        if let Some(notice) = self.clouds.as_ref().and_then(clouds::Clouds::take_notice) {
            return Some(notice);
        }
        #[cfg(feature = "water")]
        return self.lakes.take_notice();
        #[cfg(not(feature = "water"))]
        None
    }
}

#[cfg(test)]
mod tests {
    use thrum_render::synthetic::SyntheticScene;

    #[cfg(not(feature = "water"))]
    use crate::Water;
    #[cfg(not(feature = "weather"))]
    use crate::Weather;
    use crate::{Game, Layer, LevelMut3d, Model, Plants, Scene, Terrain};

    #[test]
    fn drawing_a_wood_needs_only_play() {
        use thrum_render::contribution::{FeatureSlot, FeatureTable, RenderFeature, ViewSupport};

        for planted in [false, true] {
            let mut scene = SyntheticScene::grid(1).expect("a scene");
            let game = Game::new("Wood")
                .scene(move |scene: &mut Scene| {
                    scene.on_enter(move |mut level: LevelMut3d<'_>| {
                        level.load(&Terrain::flat(64), Layer::new("ground"));
                        if planted {
                            level.plant(Plants::of(Model::cone(2, 7)).apart(20));
                        }
                    });
                })
                .test()
                .expect("a game");
            let (_, parts) = super::prepare(game.published_view(), &mut scene).expect("a wood");
            // Both levels reserve the role. Only the planted one should install a drawer.
            let mut table = FeatureTable::default();
            table.push_place(parts.wood);
            assert_eq!(table.position(FeatureSlot::Woods), Some(0));
            let feature = table.capabilities();
            let views = if planted {
                ViewSupport::Secondary
            } else {
                ViewSupport::Primary
            };
            assert_eq!(feature.views, views);
            assert_eq!(feature.shadows.sun(), planted);
            assert_eq!(feature.shadows.lamp(), planted);
        }
    }

    #[cfg(not(all(feature = "weather", feature = "water")))]
    fn missing(game: Game, name: &str, feature: &str) {
        let mut scene = SyntheticScene::grid(1).expect("a scene");
        let game = game.test().expect("a game");
        let words = super::prepare(game.published_view(), &mut scene)
            .err()
            .expect("a refusal")
            .to_string();
        for part in ["T0623", name, feature] {
            assert!(words.contains(part), "{words}");
        }
    }

    #[cfg(not(feature = "weather"))]
    #[test]
    fn a_game_with_weather_says_which_feature_draws_it() {
        missing(
            Game::new("Sky").scene(|scene: &mut Scene| scene.weather(Weather::fair())),
            "scene.weather",
            "weather feature",
        );
    }

    #[cfg(not(feature = "water"))]
    #[test]
    fn a_game_with_water_says_which_feature_draws_it() {
        missing(
            Game::new("Pond").scene(|scene: &mut Scene| {
                scene.on_enter(|mut level: LevelMut3d<'_>| {
                    level.load(&Terrain::flat(64), Layer::new("ground"));
                    level.pour(Water::lake((0, 0)).dug(12, 2));
                });
            }),
            "level.pour",
            "water feature",
        );
    }
}
