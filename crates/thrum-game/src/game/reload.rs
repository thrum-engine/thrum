//! Capture a live reload, restore the compatible image or restart, and clamp settings.

use std::collections::BTreeMap;
use thrum_core::{
    profile::{StateBytes, StateDecodeError},
    sim::{GameRuntime, RuleSetIdentity},
};

use crate::{
    Error, Result,
    data::ImageContext,
    execution::program::Program,
    runtime::{Authority, AuthorityState},
};
use {
    super::restart,
    crate::{Game, TestGame},
};

pub(super) const RELOAD_IDENTITY: RuleSetIdentity =
    RuleSetIdentity(*b"THRUM-CODE-RELOAD-WORLD-IMAGE-V1");
pub(super) const IMAGE_LIMIT: usize = 64 * 1024 * 1024;

pub(super) use super::session::handoff::{
    RecordingOrigin, ReloadHandoff, ReloadImage, ReloadOutcome, WorldShape,
};
pub(crate) use crate::settings::SettingClamp;

fn solid_layouts(state: &AuthorityState, program: &Program) -> BTreeMap<u128, u64> {
    state
        .environment
        .level
        .solid_layouts(program.level(state.stage.scene).0, &program.content.tiles)
}

fn check_layouts(
    context: &ImageContext,
    image: &ReloadImage,
    state: &AuthorityState,
    program: &Program,
) -> std::result::Result<(), StateDecodeError> {
    if !image.solid_layouts.is_empty() {
        let layouts = solid_layouts(state, program);
        for (key, hash) in &image.solid_layouts {
            if layouts.get(key) != Some(hash) {
                let name = context
                    .map_names
                    .get(key)
                    .map_or("unknown map", String::as_str);
                context
                    .issue
                    .get_or_init(|| format!("map '{name}' changed its solid layout"));
                return Err(StateDecodeError::Invalid);
            }
        }
    }
    Ok(())
}

pub(super) fn restore_reload_image(
    runtime: &mut GameRuntime<Authority>,
    authority: &Authority,
    image: &ReloadImage,
) -> std::result::Result<AuthorityState, String> {
    let limit = IMAGE_LIMIT.saturating_add(runtime.image_storage());
    let mut incoming = authority.incoming_image(RELOAD_IDENTITY, image.tick, &image.bytes, limit);
    image.shape.name_references(&mut incoming.context);
    let actions = image
        .input
        .as_ref()
        .filter(|part| !part.fits(&authority.program.input));
    incoming.restore(runtime, actions, |state, context| {
        check_layouts(context, image, state, &authority.program)
    })
}

impl TestGame {
    /// A time jump starts a new run of this exact build. Loading the last edited
    /// source would replace the catalog even if the host had refused that edit.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(super) fn revisit(&self, handoff: ReloadHandoff) -> Result<(TestGame, ReloadOutcome)> {
        let mut setup = self.session.saves().storage.hand_on();
        setup.options = self.options_now();
        self.definition.start_reloaded(
            crate::game::host::description::Launch {
                diagnostics: crate::fault::Diagnostics::default(),
                value: self.definition.first(),
                #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
                trial_settings: BTreeMap::new(),
                setup,
                crew: None,
                mode: crate::game::session::SessionMode::Solo,
            },
            handoff,
        )
    }

    pub(super) fn world_shape(&self) -> WorldShape {
        WorldShape::from_parts(
            self.definition.capacity(),
            self.definition.program(),
            self.session.world().global_resources(),
        )
    }

    pub(crate) fn take_reload_handoff(&self) -> Result<ReloadHandoff> {
        #[cfg(feature = "multiplayer")]
        if self.session.match_screen().is_some() {
            return Err(Error::refused(
                "T0312",
                "code reload",
                "code reload is refused in a match; every machine must run the same rules",
                "Leave the match or restart the host and players to iterate on multiplayer rules.",
            ));
        }
        #[cfg(all(feature = "dev", feature = "multiplayer"))]
        if !matches!(self.session.dev_access(), super::dev::Access::Solo) {
            return Err(Error::refused(
                "T0312",
                "code reload",
                "code reload is refused in a match; every machine must run the same rules",
                "Leave the match or restart the host and players to iterate on multiplayer rules.",
            ));
        }
        let image = self.world_image("code reload")?;
        let restart = restart::Restart::record_struct(self);
        let beside = match self.session.world().runtime().crew_policy() {
            thrum_core::sim::CrewPolicy::Interactive { beside, .. } => {
                beside.map(|side| match side {
                    thrum_core::sim::CrewSide::First => super::crew::Side::First,
                    thrum_core::sim::CrewSide::Second => super::crew::Side::Second,
                })
            }
            _ => None,
        };
        Ok(ReloadHandoff {
            beside,
            origin: None,
            image,
            restart,
            level: None,
            level_refused: None,
            #[cfg(feature = "dev")]
            weather: None,
            #[cfg(not(thrum_flat))]
            made: {
                let level = self.level3d();
                let world = self.session.world();
                world
                    .candidate()
                    .derived
                    .ground(&world.state().resources, &level)
                    .map_or_else(Vec::new, |ground| ground.hand_over(&level))
            },
            #[cfg(thrum_flat)]
            made: Vec::new(),
            #[cfg(feature = "dev")]
            held: self.held_by_the_tool(),
            #[cfg(feature = "dev")]
            tuned: self.screens.active().tuned().clone(),
            #[cfg(feature = "dev")]
            saved_later: self.session.saves().storage.saved_later(),
            seconds: self.screens.active().primary().seconds_f64,
        })
    }

    /// The handoff for other code of the same game, which the level that stands is brought up to.
    #[cfg(feature = "dev")]
    pub(crate) fn take_code_handoff(&mut self) -> Result<ReloadHandoff> {
        let mut handoff = self.take_content_handoff()?;
        handoff.image.made.before_reload();
        handoff.weather = self.opening_weather().map(|(_, image)| image);
        Ok(handoff)
    }

    /// The same for the code that runs now, after an edit of the game's data alone.
    #[cfg(feature = "dev")]
    pub(crate) fn take_content_handoff(&mut self) -> Result<ReloadHandoff> {
        let mut handoff = self.take_reload_handoff()?;
        let entry = self.session.world().state().stage.scene_entry;
        let behind = self
            .session
            .services()
            .level_behind
            .clone()
            .filter(|(at, _)| *at == entry);
        if let Some((_, level)) = behind {
            handoff.level = Some(level);
            return Ok(handoff);
        }
        match self.entry_level() {
            Ok(level) => {
                handoff.level = level.and_then(|level| {
                    let mut bytes = StateBytes::new(IMAGE_LIMIT);
                    bytes.record(|sink| level.write_image(&mut crate::data::DataWriter::new(sink)));
                    bytes.into_bytes()
                });
            }
            Err(error)
                if self
                    .session
                    .world()
                    .state()
                    .environment
                    .level3d
                    .recipe
                    .used() =>
            {
                handoff.level_refused = Some(error.to_string());
            }
            Err(_) => {}
        }
        Ok(handoff)
    }

    /// The 3D level this code makes when the running scene is entered in the world as it stands.
    /// None when the scene has none.
    #[cfg(feature = "dev")]
    fn entry_level(&mut self) -> Result<Option<crate::level3d::Recipe>> {
        if !self.session.world().state().environment.space3d {
            return Ok(None);
        }
        let built = std::sync::Arc::default();
        let refused = self.edit(crate::runtime::Operation::Level(std::sync::Arc::clone(
            &built,
        )));
        debug_assert!(refused.is_err(), "building a level changes nothing");
        let built = built.lock().expect("built level").take();
        if built.is_none() {
            refused?;
        }
        Ok(built)
    }

    /// Change the level that stands as far as the new code makes another one. What play has put in
    /// or taken out stays so. When the new level is refused, the next save is compared with
    /// `before` again, as the one that stands is still that.
    #[cfg(feature = "dev")]
    fn follow_level(&mut self, before: Vec<u8>) -> Result {
        let followed = self.bring_level_up(&before);
        if followed.is_err() {
            self.session.services_mut().level_behind =
                Some((self.session.world().state().stage.scene_entry, before));
        }
        followed
    }

    /// The weather that this code opens the running scene under, and its image.
    #[cfg(feature = "dev")]
    fn opening_weather(&self) -> Option<(crate::Weather, Vec<u8>)> {
        let state = self.session.world().state();
        let resources = self.definition.program().scene_resources(state.stage.scene);
        let weather = resources
            .iter()
            .find_map(|value| value.any().downcast_ref::<crate::Weather>())?;
        let mut bytes = StateBytes::new(IMAGE_LIMIT);
        bytes.record(|sink| {
            crate::data::Data::write(weather, &mut crate::data::DataWriter::new(sink));
        });
        Some((*weather, bytes.into_bytes()?))
    }

    /// Bring the weather that the new code names into the world that goes on, where the old code
    /// named another. The air blows on, so the clouds change where they stand.
    #[cfg(feature = "dev")]
    fn follow_weather(&mut self, before: &[u8]) -> Result {
        let Some((weather, _)) = self.opening_weather().filter(|(_, now)| now != before) else {
            return Ok(());
        };
        self.run(move |mut standing: crate::ResMut<'_, crate::Weather>| *standing = weather)?;
        self.begin_here()
    }

    /// Let the recording begin with the world as it is now.
    #[cfg(feature = "dev")]
    fn begin_here(&mut self) -> Result {
        self.session.record_mut().initial_image = Some(self.world_image("code reload")?);
        if self.session.record().initial_digest.is_some() {
            self.session.record_mut().initial_digest = Some(self.digest());
        }
        Ok(())
    }

    #[cfg(feature = "dev")]
    fn bring_level_up(&mut self, before: &[u8]) -> Result {
        let before = thrum_core::profile::StateReader::new(before, IMAGE_LIMIT)
            .and_then(|mut reader| crate::level3d::Recipe::read_image(&mut reader, usize::MAX));
        let (Ok(before), Some(after)) = (before, self.entry_level()?) else {
            return Ok(());
        };
        let standing = &self.session.world().state().environment.level3d.recipe;
        let Some(level) = standing.brought_up(&before, &after) else {
            return Ok(());
        };
        let limit = self
            .definition
            .program()
            .level(self.session.world().state().stage.scene)
            .1;
        if level.piece_count() > limit {
            return Err(crate::level3d::full(limit, "piece slots"));
        }
        self.run(move |mut standing: crate::LevelMut3d<'_>| standing.become_level(level.clone()))?;
        self.begin_here()
    }

    /// The committed world as a portable image, the root a reload or a test's change starts a
    /// recording from.
    pub(crate) fn world_image(&self, subject: &str) -> Result<ReloadImage> {
        let shape = self.world_shape();
        let mut buffer = StateBytes::new(IMAGE_LIMIT);
        self.session
            .world()
            .runtime()
            .write_world_image_with(RELOAD_IDENTITY, &mut buffer, |sink| {
                self.session.world().state().write_image(sink);
            })
            .map_err(|why| Error::invalid(subject, why.to_string()))?;
        let bytes = buffer
            .into_bytes()
            .ok_or_else(|| Error::invalid(subject, "world image exceeds the size limit"))?;
        Ok(ReloadImage {
            tick: self.session.world().tick(),
            shape,
            solid_layouts: solid_layouts(self.session.world().state(), self.definition.program()),
            input: Some(crate::input::frame::carry::Part::of(
                &self.session.world().state().players.input,
                &self.session.world().state().players.roster,
            )?),
            #[cfg(feature = "dev")]
            made: {
                let pool = self.session.world().candidate().edit_pool.lock();
                let makers = &pool.expect("structural edit pool").makers;
                let lives = |entity: crate::Entity| {
                    self.session
                        .world()
                        .runtime()
                        .handle(entity.stable())
                        .is_some()
                };
                let environment = &self.session.world().state().environment;
                crate::run::makers::Carried::of(
                    &environment.level,
                    &environment.level3d.recipe,
                    makers,
                    lives,
                )
            },
            bytes,
        })
    }

    /// Export the same world and settings for a tool and for a headless game.
    /// A reload within this process needs neither the extra digest nor the controls.
    pub(super) fn write_handoff(&self, mut handoff: ReloadHandoff) -> Result<(String, u64)> {
        let digest = self.digest();
        handoff.origin = Some(RecordingOrigin::new(digest, Some(self.moved_settings()?)));
        let raw = serde_json::to_string(&handoff)
            .map_err(|error| Error::invalid("code reload", error.to_string()))?;
        Ok((raw, digest))
    }

    /// Capture a portable reload handoff JSON string from this running game.
    ///
    /// ```
    /// let game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// assert!(game.__take_reload_handoff().is_ok());
    /// ```
    ///
    /// # Errors
    /// The game is in a match or the world image cannot be written.
    #[doc(hidden)]
    pub fn __take_reload_handoff(&self) -> Result<String> {
        let (raw, _) = self.write_handoff(self.take_reload_handoff()?)?;
        Ok(raw)
    }

    pub(crate) fn clamp_settings_after_reload(&mut self) -> Result<Vec<SettingClamp>> {
        let (_panel, clamps) = self.settings_panel_clamping(true)?;
        for clamp in &clamps {
            if clamp.shared {
                self.queue_clamped_shared_setting(&clamp.key, clamp.new_value)?;
            } else {
                self.apply_clamped_local_setting(&clamp.key, clamp.new_value)?;
            }
        }
        Ok(clamps)
    }
}

impl crate::TestSetup {
    /// Start this test setup from a serialized reload handoff JSON string.
    ///
    /// ```
    /// let old = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// let handoff = old.__take_reload_handoff().unwrap();
    /// let (_, kept, _, _, _) = thrum::Game::new("Room")
    ///     .scene(|_: &mut thrum::Scene| {})
    ///     .test_setup()
    ///     .__start_for_reload(&handoff)
    ///     .unwrap();
    /// assert!(kept);
    /// ```
    ///
    /// # Errors
    /// The handoff JSON is malformed or the game fails startup validation.
    #[doc(hidden)]
    #[expect(
        clippy::type_complexity,
        reason = "internal reload test harness tuple avoids exposing extra public SDK types"
    )]
    pub fn __start_for_reload(
        self,
        handoff_json: &str,
    ) -> Result<(TestGame, bool, Option<String>, Option<String>, Vec<String>)> {
        self.game.__start_for_reload(handoff_json)
    }

    /// Replay an in-memory recording with this test setup's content fixtures.
    ///
    /// ```
    /// fn replay(setup: thrum::TestSetup, run: thrum::Recording) -> thrum::Result<thrum::TestGame> {
    ///     setup.__play_run(run)
    /// }
    /// ```
    ///
    /// # Errors
    /// Replay refused the recording.
    #[doc(hidden)]
    pub fn __play_run(self, run: super::Recording) -> Result<TestGame> {
        self.game.play_run(run)
    }
}

impl Game {
    /// Start this game from a serialized reload handoff JSON string, returning the game,
    /// whether the world image was kept, any refusal diagnostic, any scene fallback warning,
    /// and any setting range clamp diagnostics.
    ///
    /// ```
    /// let old = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// let handoff = old.__take_reload_handoff().unwrap();
    /// let (_, kept, _, _, _) = thrum::Game::new("Room")
    ///     .scene(|_: &mut thrum::Scene| {})
    ///     .__start_for_reload(&handoff)
    ///     .unwrap();
    /// assert!(kept);
    /// ```
    ///
    /// # Errors
    /// The handoff JSON is malformed or the game fails startup validation.
    #[doc(hidden)]
    #[expect(
        clippy::type_complexity,
        reason = "internal reload test harness tuple avoids exposing extra public SDK types"
    )]
    pub fn __start_for_reload(
        self,
        handoff_json: &str,
    ) -> Result<(TestGame, bool, Option<String>, Option<String>, Vec<String>)> {
        let handoff: ReloadHandoff = serde_json::from_str(handoff_json)
            .map_err(|error| Error::invalid("code reload", error.to_string()))?;
        let (game, outcome) = self.start_for_reload(handoff)?;
        let clamps = outcome
            .setting_clamps
            .iter()
            .map(SettingClamp::diagnostic)
            .collect();
        Ok((
            game,
            outcome.kept_world,
            outcome.diagnostic,
            outcome.restart_warning,
            clamps,
        ))
    }

    pub(crate) fn start_for_reload(
        self,
        handoff: ReloadHandoff,
    ) -> Result<(TestGame, ReloadOutcome)> {
        let first = (self.first)();
        let (definition, launch) = self.compile(first, handoff.image.shape.epoch())?;
        definition.start_reloaded(launch, handoff)
    }
}

impl crate::game::host::handle::GameDefinition {
    fn start_reloaded(
        self: &std::sync::Arc<Self>,
        mut launch: crate::game::host::description::Launch,
        handoff: ReloadHandoff,
    ) -> Result<(TestGame, ReloadOutcome)> {
        #[cfg(not(thrum_flat))]
        let mut handoff = handoff;
        if let Some(side) = handoff.beside {
            launch
                .crew
                .get_or_insert_with(|| super::crew::interactive(Some(side)));
        }
        let seconds = handoff.seconds;
        #[cfg(not(thrum_flat))]
        let ground = std::mem::take(&mut handoff.made);
        #[cfg(feature = "dev")]
        let (level, refused) = (handoff.level.take(), handoff.level_refused.take());
        #[cfg(feature = "dev")]
        let weather = handoff.weather.take();
        #[cfg(feature = "dev")]
        let held = std::mem::take(&mut handoff.held);
        #[cfg(feature = "dev")]
        let tuned = std::mem::take(&mut handoff.tuned);
        #[cfg(feature = "dev")]
        let saved_later = std::mem::take(&mut handoff.saved_later);
        let mut game = self.start(
            launch,
            0,
            super::DEFAULT_HISTORY,
            &restart::Entry::Reload(Box::new(handoff)),
        )?;
        #[cfg_attr(
            not(feature = "dev"),
            expect(unused_mut, reason = "the tools note a level")
        )]
        let mut outcome = game
            .session
            .services_mut()
            .reload_outcome
            .take()
            .expect("reload entry records outcome");
        #[cfg(feature = "dev")]
        {
            *game.screens.active_mut().tuned_mut() = tuned;
        }
        if outcome.kept_world {
            #[cfg(not(thrum_flat))]
            game.session
                .world()
                .candidate()
                .derived
                .navigation
                .take_over(ground);
            game.screens.active_mut().primary_mut().set_clock(seconds);
            #[cfg(feature = "dev")]
            {
                game.session.services_mut().held_before = held;
                let (live, storage) = game.session.checkpoint();
                storage.go_on_with(saved_later, live.state());
            }
        }
        #[cfg(feature = "dev")]
        if outcome.kept_world {
            if let Some(weather) = weather {
                game.follow_weather(&weather)?;
            }
            let refused = level.map_or(refused, |level| {
                game.follow_level(level)
                    .err()
                    .map(|error| error.to_string())
            });
            if let Some(refused) = refused {
                outcome.restart_warning = Some(format!("the level stands as it was: {refused}"));
            }
        }
        Ok((game, outcome))
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[test]
    fn a_waiting_hand_only_continues_with_a_dealer_for_its_choices() -> Result {
        fn receipts(mut offers: Offers<'_, u32>) {
            let _ = offers.accept().count();
        }
        let hand = |offers: Offers<'_, u32>| {
            let hand = offers.pending(Player::FIRST).expect("dealt hand");
            (hand.offer, hand.choices().to_vec())
        };
        let original = {
            fn prizes() -> [u32; 2] {
                [21, 22]
            }
            fn open(mut offers: Offers<'_, u32>) {
                offers.open(Offer::to(Player::FIRST).choices([11, 12]));
                offers.open(Offer::to(Player::FIRST).choices_with(prizes));
            }
            || {
                Game::new("Deals").scene(|scene: &mut Scene| {
                    scene.deals(prizes);
                    scene.on_enter(open);
                    scene.rules(receipts);
                })
            }
        };
        let mut before = original().test()?;
        let (id, first) = before.run(hand)?;
        assert_eq!(first, [11, 12]);
        let image = before.take_reload_handoff()?;
        let (mut after, same) = original().start_for_reload(image.clone())?;
        assert!(same.kept_world);
        after.screen().reply(id, 12_u32);
        after.step()?;
        assert_eq!(after.run(hand)?.1, [21, 22]);

        // Both games still read u32 offers and have a function with the same full path.
        let changed = {
            fn prizes() -> [u64; 2] {
                [21, 22]
            }
            fn open(mut offers: Offers<'_, u32>) {
                offers.open(Offer::to(Player::FIRST).choices([11, 12]));
            }
            Game::new("Deals").scene(|scene: &mut Scene| {
                scene.deals(prizes);
                scene.on_enter(open);
                scene.rules(receipts);
            })
        };
        let (_, outcome) = changed.start_for_reload(image)?;
        assert!(!outcome.kept_world);
        let why = outcome.diagnostic.unwrap_or_default();
        assert!(
            why.contains("prizes") && why.contains("different type"),
            "{why}"
        );
        Ok(())
    }

    #[test]
    fn a_new_random_rule_cannot_inherit_another_rules_run_count() -> Result {
        fn blue(_: Random) {}
        fn green(_: Random) {}
        fn red(_: Random) {}

        let harbour = |changed: bool| {
            Game::new("Harbour").scene(move |scene: &mut Scene| {
                if changed {
                    scene.rules((green, red));
                } else {
                    scene.rules((blue, green, blue));
                }
            })
        };
        let mut game = harbour(false).test()?;
        game.step()?;
        let source = &game.session.world().state().random.random_runs;
        assert_eq!(source.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [2, 1]);
        let handoff = game.take_reload_handoff()?;
        let (continued, same) = harbour(false).start_for_reload(handoff.clone())?;
        assert!(same.kept_world);
        assert_eq!(continued.digest(), game.digest());

        // Both games have two stream counters. Only green is the same rule.
        let (after, changed) = harbour(true).start_for_reload(handoff)?;
        let assigned = &after.session.world().state().random.random_runs;
        assert!(
            !changed.kept_world,
            "positional restore assigned {source:?} as {assigned:?}"
        );
        let why = changed.diagnostic.unwrap_or_default();
        assert!(why.contains("Random"), "{why}");
        Ok(())
    }

    #[test]
    fn old_handoffs_without_stream_names_keep_their_image_layout() -> Result {
        fn tide(_: Random) {}
        let make = || Game::new("Breakwater").scene(|scene: &mut Scene| scene.rules(tide));
        let mut game = make().test()?;
        game.step()?;
        let handoff = game.take_reload_handoff()?;
        // Strip just the optional list from the actual wire text. JSON
        // values cannot represent every 128-bit schema and content ID.
        let encoded = serde_json::to_string(&handoff).unwrap();
        let start = encoded.find(",\"random_rules\":[").unwrap();
        let end = start + encoded[start..].find(']').unwrap() + 1;
        let old = format!("{}{}", &encoded[..start], &encoded[end..]);
        assert!(!old.contains("random_rules"));
        let legacy = serde_json::from_str(&old).unwrap();
        let (continued, outcome) = make().start_for_reload(legacy)?;
        assert!(outcome.kept_world);
        assert_eq!(continued.digest(), game.digest());
        Ok(())
    }

    #[test]
    fn a_first_or_last_use_of_3d_space_is_named() -> Result {
        fn still(_: Query<'_, &Transform3d>) {}
        fn look(space: Space3d<'_>) {
            let _near = space.within(Vec3::ZERO, 1).count();
        }
        let yard = |looks: bool| {
            Game::new("Yard").scene(move |scene: &mut Scene| {
                scene.rules(still);
                if looks {
                    scene.rules(look);
                }
            })
        };
        for (before, says) in [
            (false, "now use 3D space"),
            (true, "no longer use 3D space"),
        ] {
            let handoff = yard(before).test()?.take_reload_handoff()?;
            let (_, outcome) = yard(!before).start_for_reload(handoff)?;
            assert!(!outcome.kept_world);
            let why = outcome.diagnostic.unwrap_or_default();
            assert!(why.contains(says), "{why}");
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "dev"))]
mod known_tests;

#[cfg(all(test, feature = "dev"))]
mod level_tests {
    use crate::prelude::*;

    const SOLID: Layer = Layer::new("solid");

    /// A yard of three posts, and then as many more as `heights` has.
    fn yard(color: Color, heights: &'static [i32]) -> Game {
        Game::new("Yard").scene(move |scene: &mut Scene| {
            scene.camera(Camera3d::default());
            scene.ground(Ground::flat().on(SOLID));
            scene.on_enter(
                move |mut level: LevelMut3d<'_>, mut entities: Entities<'_>| {
                    for (x, height) in (0..).zip(heights) {
                        let post = Model::cuboid(1, *height, 1).standing().material(color);
                        level.add(post, vec3(x * 4, 0, 0), SOLID);
                    }
                    entities.spawn((Transform3d::at(0, 5, 0),));
                },
            );
        })
    }

    #[test]
    fn a_saved_weather_shows_in_the_world_that_goes_on() -> Result {
        let field = |weather: Weather, tall: i32| {
            Game::new("Field").scene(move |scene: &mut Scene| {
                scene.weather(weather);
                scene.on_enter(move |mut entities: Entities<'_>| {
                    entities.spawn((Transform3d::at(0, tall, 0),));
                });
            })
        };
        let mut game = field(Weather::fair(), 1).test()?;
        game.step_ticks(5)?;
        let handoff = game.take_code_handoff()?;
        let (next, outcome) = field(Weather::storm(), 1).start_for_reload(handoff)?;
        assert!(outcome.kept_world && next.session.world().tick() == game.session.world().tick());
        let now = next.resource::<Weather>()?;
        assert_eq!(now.rain_now(), Weather::storm().rain_now());
        assert_eq!(
            now.air(),
            game.resource::<Weather>()?.air(),
            "the air blows on"
        );

        // What the game made of its weather stays, for as long as the code says the same of it.
        game.run(|mut weather: ResMut<'_, Weather>| *weather = Weather::overcast())?;
        let handoff = game.take_code_handoff()?;
        let (next, _) = field(Weather::fair(), 2).start_for_reload(handoff)?;
        assert_eq!(next.digest(), game.digest());
        Ok(())
    }

    #[test]
    fn a_saved_level_shows_in_the_world_that_goes_on() -> Result {
        let mut game = yard(Color::WHITE, &[1, 2, 3]).test()?;
        game.step_ticks(5)?;
        // Play takes the middle post out and puts a wall in.
        let pieces: Vec<_> = game
            .session
            .world()
            .state()
            .environment
            .level3d
            .drawn()
            .map(|(id, _)| id)
            .collect();
        let middle = pieces[1];
        game.run(move |mut level: LevelMut3d<'_>| {
            assert!(level.remove(middle));
            level.add(Model::cuboid(1, 9, 1).standing(), vec3(0, 0, 8), SOLID);
        })?;

        let digest = game.digest();
        let handoff = game.take_code_handoff()?;
        assert_eq!(game.digest(), digest, "the running world is as it was");
        let (again, _) = yard(Color::WHITE, &[1, 2, 3]).start_for_reload(handoff.clone())?;
        assert_eq!(again.digest(), digest, "the same code changes nothing");

        let (mut next, outcome) = yard(Color::RED, &[4, 2, 3, 6]).start_for_reload(handoff)?;
        assert!(outcome.kept_world && outcome.restart_warning.is_none());
        assert_eq!(
            (
                next.session.world().tick(),
                next.count::<With<Transform3d>>()
            ),
            (game.session.world().tick(), 1)
        );
        let height = |game: &crate::TestGame, x: i32, z: i32| game.level3d().ground_height(x, z);
        assert_eq!(
            height(&next, 0, 0),
            Some(num(4.0)),
            "the first post is higher"
        );
        assert_eq!(
            height(&next, 4, 0),
            Some(Num::ZERO),
            "the middle one is still out"
        );
        assert_eq!(height(&next, 8, 0), Some(num(3.0)));
        assert_eq!(height(&next, 12, 0), Some(num(6.0)), "a new one stands");
        assert_eq!(height(&next, 0, 8), Some(num(9.0)), "and what play put in");
        let shown: Vec<_> = next
            .session
            .world()
            .state()
            .environment
            .level3d
            .drawn()
            .collect();
        let red = |index: usize| {
            matches!(shown[index].1, crate::level3d::Drawn::Model(model, _)
                if model.material == Color::RED.into())
        };
        assert_eq!([0, 1, 2, 3].map(red), [true, true, false, true]);
        assert_eq!(
            shown[0].0, pieces[0],
            "a rule's handle still names its piece"
        );
        next.step()?;

        // A save whose level is refused changes nothing and says so. The one that puts it right is
        // compared with the level that stands.
        let digest = next.digest();
        let mut standing = next;
        for (heights, code) in [(&[4, 2, 0, 6][..], "T0609"), (&[1; 300][..], "T0607")] {
            let handoff = standing.take_code_handoff()?;
            let (bad, outcome) = yard(Color::BLUE, heights).start_for_reload(handoff)?;
            let said = outcome.restart_warning.unwrap_or_default();
            assert!(outcome.kept_world && said.contains(code), "{said:?}");
            assert_eq!(bad.digest(), digest);
            standing = bad;
        }
        let handoff = standing.take_code_handoff()?;
        let (mut next, outcome) = yard(Color::RED, &[5, 2, 3, 6]).start_for_reload(handoff)?;
        assert!(outcome.restart_warning.is_none());
        assert_eq!(height(&next, 0, 0), Some(num(5.0)));
        assert_eq!(height(&next, 4, 0), Some(Num::ZERO));

        // The next save starts from the level that stands now.
        let handoff = next.take_code_handoff()?;
        let (last, _) = yard(Color::RED, &[4, 2]).start_for_reload(handoff)?;
        assert_eq!(height(&last, 8, 0), Some(Num::ZERO));
        assert_eq!(height(&last, 0, 8), Some(num(9.0)));
        Ok(())
    }

    #[test]
    fn a_piece_changes_after_others_were_put_in_before_it() -> Result {
        /// Balls up in the air, and then two posts.
        fn posts(color: Color, balls: i32) -> Game {
            Game::new("Yard").scene(move |scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.on_enter(move |mut level: LevelMut3d<'_>| {
                    for x in 0..balls {
                        level.place(Model::sphere(1), vec3(x, 9, 0));
                    }
                    for x in 0..2 {
                        level.add(
                            Model::cuboid(1, 2, 1).material(color),
                            vec3(x * 4, 0, 0),
                            SOLID,
                        );
                    }
                });
            })
        }
        let mut game = posts(Color::WHITE, 0).test()?;
        for (color, balls) in [(Color::WHITE, 5), (Color::RED, 0), (Color::RED, 1)] {
            let handoff = game.take_code_handoff()?;
            game = posts(color, balls).start_for_reload(handoff)?.0;
            let solids = |game: &crate::TestGame| {
                let level = &game.session.world().state().environment.level3d;
                let drawn = level.drawn().map(|(_, drawn)| format!("{drawn:?}"));
                let mut drawn: Vec<_> = drawn.collect();
                drawn.sort();
                drawn
            };
            assert_eq!(solids(&game), solids(&posts(color, balls).test()?));
        }
        Ok(())
    }

    #[test]
    fn a_saved_level_leaves_one_that_a_rule_has_loaded_alone() -> Result {
        let mut game = yard(Color::WHITE, &[1, 2]).test()?;
        game.run(|mut level: LevelMut3d<'_>| {
            level.clear();
            level.add(Model::cuboid(1, 9, 1).standing(), vec3(0, 0, 8), SOLID);
        })?;
        let digest = game.digest();
        let handoff = game.take_code_handoff()?;
        let (next, _) = yard(Color::WHITE, &[1, 2, 3]).start_for_reload(handoff)?;
        assert_eq!(next.digest(), digest);
        Ok(())
    }
}
