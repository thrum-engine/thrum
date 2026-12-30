//! What a running game's pictures need of the cooked store: which models each scene shows, which
//! of them are held, and what the player and the tools are told while some are on their way.
//!
//! A scene begins with the models that stand in it and those it names. Until they are here a game
//! played alone waits, behind a cover with its name and how far the loading is. Then the models of
//! the scenes that may come next are fetched, and those that no scene near needs are given back.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use thrum_asset_gpu::{CookedStats, ModelInstances};

use super::clock::Instant;
use {
    crate::data::Stored,
    crate::definition::model::Solid,
    crate::game::assets::{ModelOrder, Models},
    crate::game::screen::published::PublishedView,
    crate::{Car, Model},
};

/// A cover this old says what it waits for. A shorter wait is one plain moment.
#[cfg(thrum_ui)]
const SAYS_SO: Duration = Duration::from_millis(250);

/// A game waits this long for its models, and then goes on without them and says so.
const PATIENCE: Duration = Duration::from_secs(20);

/// The models of a game, by their index in the catalog.
type Set = BTreeSet<usize>;

/// Which models each scene shows, as far as is known.
struct Plan {
    order: ModelOrder,
    models: Vec<(u128, String)>,
    /// What each scene named, and has shown since the game started.
    shows: Vec<Set>,
    /// The scenes that may follow each.
    leads: Vec<BTreeSet<usize>>,
    /// The models of prefabs that no scene names, which any scene may spawn at any time.
    anywhere: Set,
}

impl Plan {
    fn new(game: PublishedView<'_>, catalog: Option<&Models>) -> Self {
        let Some(models) = catalog.filter(|models| !models.is_empty()) else {
            let scenes = game.definition.views().len();
            return Self {
                order: ModelOrder::default(),
                models: Vec::new(),
                shows: vec![Set::new(); scenes],
                leads: vec![Set::new(); scenes],
                anywhere: Set::new(),
            };
        };
        let index = |id| models.order().position(id);
        let shows: Vec<Set> = game
            .definition
            .views()
            .iter()
            .map(|view| {
                view.models
                    .iter()
                    .filter_map(|m| index(m.name.id()))
                    .collect()
            })
            .collect();
        let last = game.definition.views().len().saturating_sub(1);
        let leads = game
            .definition
            .views()
            .iter()
            .enumerate()
            .map(|(scene, view)| {
                // The scene described next often follows, and costs little when it does not.
                let next = (scene < last).then_some(scene + 1);
                view.leads.iter().copied().chain(next).collect()
            });
        let mut anywhere = Set::new();
        for prefab in game.definition.program().prefabs.prepared() {
            let wheel = prefab.field_ref::<Car>().and_then(Car::wheel_model);
            for model in prefab
                .field_ref::<Model>()
                .into_iter()
                .chain(wheel.as_ref())
            {
                if let Solid::Asset(asset) = model.solid {
                    anywhere.extend(index(asset.name.id()));
                }
            }
        }
        anywhere.retain(|model| !shows.iter().any(|named| named.contains(model)));
        Self {
            order: models.order().clone(),
            models: models
                .iter()
                .map(|model| (model.id, model.name.clone()))
                .collect(),
            leads: leads.collect(),
            shows,
            anywhere,
        }
    }

    /// Include the models standing in this publication and return rows examined
    /// for the two columns. Sheet-only loads need no entity or level walk.
    fn standing(&mut self, game: PublishedView<'_>) -> [usize; 2] {
        if self.models.is_empty() {
            return [0; 2];
        }
        let state = game.state();
        let standing = &mut self.shows[state.stage.scene];
        let mut add = |model: &Model| {
            if let Solid::Asset(asset) = model.solid {
                standing.extend(self.order.position(asset.name.id()));
            }
        };
        let page = game.page();
        let models = page
            .bind::<Stored<Model>>()
            .visit(|_, _, model| add(&model.0));
        let cars = page.bind::<Stored<Car>>().visit(|_, _, car| {
            if let Some(wheel) = car.0.wheel_model() {
                add(&wheel);
            }
        });
        for (_, drawn) in state.environment.level3d.drawn() {
            if let crate::level3d::Drawn::Model(model, _) = drawn {
                add(model);
            }
        }
        for (_, wood) in state.environment.level3d.woods() {
            add(wood.model());
        }
        [models, cars]
    }

    /// The models `scene` needs.
    fn needs(&self, scene: usize) -> Set {
        self.shows[scene].union(&self.anywhere).copied().collect()
    }

    /// The models `scene` needs and those of the scenes that may follow it.
    fn needs_with_next(&self, scene: usize) -> Set {
        let mut set = self.needs(scene);
        for next in &self.leads[scene] {
            set.extend(&self.shows[*next]);
        }
        set
    }
}

/// What the renderer and the store say of the models now.
#[derive(Default)]
struct Seen {
    /// The models that the frames submitted now hold, or `None` before the first publication.
    held: Option<Arc<[usize]>>,
    /// Why what was asked for will not come.
    trouble: Option<String>,
}

/// The loading of one running game.
pub(in crate::game::play) struct Loading {
    list: Option<ModelInstances>,
    stats: Arc<Mutex<CookedStats>>,
    plan: Plan,
    /// The scene and the entry into it that `needed` is for.
    entry: (usize, u64),
    needed: Set,
    /// What the store was asked to hold.
    asked: Set,
    held: Option<Arc<[usize]>>,
    /// When something needed was first found missing.
    since: Option<Instant>,
    /// The scene has not been shown yet: the game waits behind a cover.
    opening: bool,
    /// The failures the store had told of when this wait began.
    failures: u64,
    told: Set,
    /// The models whose solid shapes are still to be made ready.
    solids: Vec<u128>,
}

impl Loading {
    /// Follow a game whose pictures `assets` loads for. `opening` says that its scene is yet to be
    /// shown, unlike one whose code was replaced as it ran.
    pub(in crate::game::play) fn new(
        game: PublishedView<'_>,
        models: &Models,
        list: Option<ModelInstances>,
        stats: Arc<Mutex<CookedStats>>,
        opening: bool,
    ) -> Self {
        let state = game.state();
        let mut loading = Self {
            plan: Plan::new(game, list.as_ref().map(|_| models)),
            list,
            stats,
            entry: (state.stage.scene, state.stage.scene_entry),
            needed: Set::new(),
            asked: Set::new(),
            held: None,
            since: None,
            opening,
            failures: 0,
            told: Set::new(),
            solids: Vec::new(),
        };
        loading.enter(game);
        loading
    }

    fn enter(&mut self, game: PublishedView<'_>) {
        let state = game.state();
        let from = self.entry.0;
        self.entry = (state.stage.scene, state.stage.scene_entry);
        if from != state.stage.scene {
            // The way a game went once, it may go again.
            self.plan.leads[from].insert(state.stage.scene);
        }
        self.plan.standing(game);
        self.need();
    }

    /// Wait for what the scene needs, unless it is all here.
    fn need(&mut self) {
        self.needed = self.plan.needs(self.entry.0);
        if self.here() {
            self.settled();
            return;
        }
        // A scene that is yet to begin has the store to itself. One that runs keeps the next ones'.
        self.ask(if self.opening {
            self.needed.clone()
        } else {
            self.plan.needs_with_next(self.entry.0)
        });
        let failures = self.stats().failures;
        self.failures = failures;
        self.since = Some(Instant::now());
    }

    /// The scene can be shown. What the next ones need comes behind it.
    fn settled(&mut self) {
        self.since = None;
        self.opening = false;
        self.ask(self.plan.needs_with_next(self.entry.0));
    }

    fn ask(&mut self, models: Set) {
        if let Some(list) = &self.list {
            list.keep(models.iter().copied());
        }
        let new = models.difference(&self.asked);
        self.solids
            .extend(new.map(|model| self.plan.models[*model].0));
        self.asked = models;
    }

    fn stats(&self) -> impl std::ops::Deref<Target = CookedStats> + '_ {
        self.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn seen(&self) -> Seen {
        let stats = self.stats();
        let stuck = self.list.as_ref().is_some_and(ModelInstances::stuck);
        Seen {
            held: match &self.list {
                Some(list) => list.resident(),
                None => stats.drawn.map(|_| Arc::default()),
            },
            trouble: (stuck || stats.failures > self.failures)
                .then(|| stats.errors.last().cloned().unwrap_or_default()),
        }
    }

    fn holds(&self, model: usize) -> bool {
        self.held.as_ref().is_some_and(|held| held.contains(&model))
    }

    fn here(&self) -> bool {
        self.held.is_some() && self.needed.iter().all(|model| self.holds(*model))
    }

    /// Follow the game into the scene it is in, and see what has arrived.
    pub(super) fn follow(&mut self, game: PublishedView<'_>) {
        self.see(game, self.seen());
        game.definition
            .program()
            .content
            .scenery
            .make_ready(&mut self.solids);
    }

    fn see(&mut self, game: PublishedView<'_>, seen: Seen) {
        self.held = seen.held;
        let state = game.state();
        if self.entry != (state.stage.scene, state.stage.scene_entry) {
            self.opening = true;
            self.enter(game);
            return;
        }
        let Some(since) = self.since else { return };
        if self.here() {
            self.settled();
        } else if seen.trouble.is_some() || since.elapsed() > PATIENCE {
            let why = seen
                .trouble
                .unwrap_or_else(|| format!("nothing came for {} s", PATIENCE.as_secs()));
            crate::notice::say(&format!(
                "thrum: the game goes on without {}: {why}",
                self.missing().join(", ")
            ));
            // What does arrive later is shown then.
            self.since = None;
            self.opening = false;
        }
    }

    /// Hold a model that a picture was the first to show.
    pub(super) fn shown(&mut self, models: &Set) {
        if models.is_subset(&self.needed) {
            return;
        }
        for model in models - &self.needed {
            if !self.holds(model) && self.told.insert(model) {
                let name = &self.plan.models[model].1;
                crate::notice::say(&format!(
                    "thrum: assets/{name} was first shown while its scene ran, so it is missing \
                     until it has loaded. Name it where the scene is described, with \
                     scene.models([..]), and the scene has it from its start."
                ));
            }
            self.plan.shows[self.entry.0].insert(model);
        }
        self.need();
    }

    /// Whether a picture taken now would lack something that it should show.
    pub(super) fn waits(&self) -> bool {
        self.since.is_some()
    }

    /// Whether the scene has yet to begin.
    pub(super) fn opens(&self) -> bool {
        self.opening && self.since.is_some()
    }

    /// The files a picture taken now lacks, or what stands for them all.
    pub(super) fn missing(&self) -> Vec<String> {
        let missing: Vec<_> = self
            .needed
            .iter()
            .filter(|model| !self.holds(**model))
            .map(|model| format!("assets/{}", self.plan.models[*model].1))
            .collect();
        if missing.is_empty() {
            return vec!["the game's assets".into()];
        }
        missing
    }

    /// What covers a scene that has yet to begin: the game's name and a bar, once the wait is long
    /// enough to be read.
    #[cfg(thrum_ui)]
    pub(super) fn cover(&self, name: &str) -> Option<crate::frame::ui::Group> {
        use crate::frame::ui::{Bar, Element, Group, Place, Rank};
        let since = self.since.filter(|_| self.opening)?;
        let elements = if since.elapsed() < SAYS_SO {
            Vec::new()
        } else {
            vec![
                Element::Text(name.into(), Rank::Poster, None),
                Element::Bar(Bar::new(self.stats().arriving.unwrap_or(0.0))),
            ]
        };
        let mut cover = Group::new(Place::Cover);
        cover.elements = elements;
        Some(cover)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{__derive::Declaration, TestGame, game::assets::CatalogModel, prelude::*};

    const CART: ModelAsset = ModelAsset::new("cart", [0.0; 3], [1.0; 3]);
    const TREE: ModelAsset = ModelAsset::new("tree", [0.0; 3], [1.0; 3]);
    const SHOT: ModelAsset = ModelAsset::new("shot", [0.0; 3], [1.0; 3]);
    const BOSS: ModelAsset = ModelAsset::new("boss", [0.0; 3], [1.0; 3]);
    static BULLET: Declaration = Declaration::new("bullet", "", "BULLET", <()>::SCHEMA_ID);
    static BOULDER: Declaration = Declaration::new("boulder", "", "BOULDER", <()>::SCHEMA_ID);

    #[derive(Scene, Default)]
    struct Yard;
    #[derive(Scene)]
    struct Wood;
    #[derive(Scene)]
    struct Cave;

    /// A yard with a cart in it, then a wood that names its tree, and a cave last.
    fn game() -> Result<TestGame> {
        crate::__library_load_scope(|| {
            BULLET.__register();
            BOULDER.__register();
            let place = Transform3d::at(0, 0, 0);
            let [bullet, boulder] = [&BULLET, &BOULDER].map(Prefab::<()>::__declared);
            Game::new("Three places")
                .prefab(bullet, (Model::new(SHOT), place))
                .prefab(boulder, (Model::new(TREE), place))
                .scene(move |scene: &mut Scene<Yard>| {
                    scene.camera(Camera3d::default());
                    scene.on_enter(move |mut entities: Entities<'_>| {
                        entities.spawn((Model::new(CART), place));
                    });
                })
                .scene(|scene: &mut Scene<Wood>| scene.models([TREE]))
                .scene(|scene: &mut Scene<Cave>| scene.models([BOSS]))
                .test()
        })
    }

    fn catalog() -> Models {
        let models: Vec<_> = ["cart", "tree", "shot", "boss", "cart"]
            .map(|name| CatalogModel::new(name.into(), [0.0; 3], [1.0; 3], Vec::new()))
            .into();
        models.into()
    }

    fn loading(game: &TestGame) -> Loading {
        let list = ModelInstances::new(Vec::new());
        Loading::new(
            game.published_view(),
            &catalog(),
            Some(list),
            Arc::default(),
            true,
        )
    }

    #[cfg(debug_assertions)]
    #[test]
    fn loading_without_a_model_list_skips_both_columns() -> Result {
        let mut game = Game::new("Carts")
            .max_entities(1024)
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
            })
            .test()?;
        for i in 0..1024 {
            game.spawn((Transform3d::at(i, 0, 0), Model::new(CART)))?;
        }
        game.step()?;
        let view = game.published_view();
        let page = view.page();
        let before = page.columns_resolved();
        let mut sheets = Loading::new(view, &catalog(), None, Arc::default(), true);
        assert_eq!(sheets.plan.standing(view), [0, 0]);
        assert_eq!(page.columns_resolved(), before);
        assert!(sheets.asked.is_empty() && sheets.waits());
        sheets.see(view, held(&[]));
        assert!(!sheets.waits());
        let mut plan = Plan::new(view, Some(&catalog()));
        assert_eq!(plan.standing(view), [1024, 0]);
        assert_eq!(page.columns_resolved() - before, 2);
        assert_eq!(plan.shows[0], Set::from([0]));
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_loader_and_verifier_can_read_while_the_rules_own_the_world() -> Result {
        use super::super::rules::RulesWorker;
        use crate::game::assets::Assets;
        let mut game = game()?;
        let mut rules = RulesWorker::open().unwrap();
        rules.send(&mut game)?;
        assert!(game.session.local().is_none());
        let mut load = loading(&game);
        load.follow(game.published_view());
        assert_eq!(load.asked, Set::from([0, 2]));
        assert_eq!(load.missing(), ["assets/cart", "assets/shot"]);
        let mut assets = Assets {
            models: catalog(),
            store: Some("example".into()),
            ..Assets::default()
        };
        assets.verify(&game)?;
        assets.models = vec!["tree", "shot", "boss"]
            .into_iter()
            .map(|name| CatalogModel::new(name.into(), [0.0; 3], [1.0; 3], Vec::new()))
            .collect::<Vec<_>>()
            .into();
        let error = assets.verify(&game).unwrap_err().to_string();
        assert!(
            error.contains("T0614") && error.contains("entity"),
            "{error}"
        );
        let start = Instant::now();
        while rules.poll(&mut game)?.is_none() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        Ok(())
    }

    fn held(models: &[usize]) -> Seen {
        Seen {
            held: Some(models.into()),
            trouble: None,
        }
    }

    #[test]
    fn a_scene_waits_for_its_own_models_and_has_the_next_ones_fetched() -> Result {
        let mut game = game()?;
        let mut loading = loading(&game);
        // The cart stands in the yard, and any scene may spawn the bullet. The wood names the
        // boulder's model, so that one is its own.
        assert_eq!(loading.asked, Set::from([0, 2]));
        assert!(loading.opens() && loading.waits());
        loading.see(game.published_view(), held(&[2]));
        assert!(loading.opens());
        assert_eq!(loading.missing(), ["assets/cart"]);
        loading.see(game.published_view(), held(&[0, 2]));
        assert!(!loading.opens() && !loading.waits());
        assert_eq!(loading.asked, Set::from([0, 1, 2]), "the wood is next");

        // The wood's models are here already, and the yard's are given back.
        game.go_to(Wood)?;
        game.step()?;
        loading.see(game.published_view(), held(&[0, 1, 2]));
        assert!(!loading.waits());
        assert_eq!(loading.asked, Set::from([1, 2, 3]));

        // Nobody knew that the cave leads to the yard, until the game went there once.
        game.go_to(Cave)?;
        game.step()?;
        loading.see(game.published_view(), held(&[1, 2, 3]));
        assert_eq!(loading.asked, Set::from([2, 3]));
        game.go_to(Yard)?;
        game.step()?;
        loading.see(game.published_view(), held(&[2, 3]));
        assert!(loading.opens(), "the cart was given back");
        loading.see(game.published_view(), held(&[0, 2]));
        game.go_to(Cave)?;
        game.step()?;
        loading.see(game.published_view(), held(&[0, 2, 3]));
        assert_eq!(loading.asked, Set::from([0, 2, 3]));
        Ok(())
    }

    #[test]
    fn a_model_that_nobody_named_loads_behind_the_running_scene() -> Result {
        let game = game()?;
        let mut loading = loading(&game);
        loading.see(game.published_view(), held(&[0, 2]));
        loading.shown(&Set::from([0]));
        assert!(!loading.waits());
        loading.shown(&Set::from([0, 3]));
        assert!(loading.waits() && !loading.opens(), "the game runs on");
        assert_eq!(loading.asked, Set::from([0, 1, 2, 3]), "the wood stays");
        loading.see(game.published_view(), held(&[0, 2, 3]));
        assert!(!loading.waits());
        Ok(())
    }

    #[test]
    fn a_game_goes_on_without_what_will_not_come() -> Result {
        let game = game()?;
        let mut loading = loading(&game);
        #[cfg(thrum_ui)]
        assert!(loading.cover("Three places").is_some());
        let trouble = Some("assets/cart is damaged".into());
        loading.see(
            game.published_view(),
            Seen {
                held: None,
                trouble,
            },
        );
        assert!(!loading.opens() && !loading.waits());
        #[cfg(thrum_ui)]
        assert_eq!(loading.cover("Three places"), None);
        Ok(())
    }
}
