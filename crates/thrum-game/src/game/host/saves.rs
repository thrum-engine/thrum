//! Connect authored capture callbacks and the screen to the run's save coordinator.
use std::{
    any::{Any, TypeId},
    sync::Arc,
};
use {
    crate::definition::restore::SaveRequest,
    crate::execution::{Invocation, ReadFunction},
    crate::game::definition::progress::Owner,
    crate::game::save::{Capture, Captured, Persisted, Target},
    crate::names::type_name,
    crate::save::SlotBytes,
    crate::{
        Error, Game, Loaded, NewGame, PerPlayer, Player, Resource, Result, SaveStatus, SaveType,
        SceneType, Slot, TestGame, TestSetup,
    },
};
macro_rules! progress {
    ($game:ty, $description:tt) => {
        impl $game {
            /// Read a game resource from this slot at startup and persist committed changes.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save, Default)] struct Records(u32);
            /// let _game = Game::new("Ship").saved::<Records>(Slot::new("records"));
            /// ```
            pub fn saved<T: SaveType + Resource + Default>(mut self, slot: Slot) -> Self {
                self.$description
                    .persisted
                    .push(Persisted::new::<T>(slot, Owner::Game));
                self
            }

            /// Register each player's own progress as a `PerPlayer<T>` game resource.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save, Default)] struct Best(u32);
            /// let _game = Game::new("Ship").profile::<Best>(Slot::new("progress"));
            /// ```
            pub fn profile<T: SaveType + Resource + Default>(mut self, slot: Slot) -> Self {
                self.$description
                    .persisted
                    .push(Persisted::new::<T>(slot, Owner::Player));
                self
            }
        }
    };
}

progress!(Game, description);
progress!(NewGame, 0);

impl TestSetup {
    /// Put a version of a save type in a test's slot.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// let _setup = Game::new("Ship").scene(|_: &mut Scene| {}).test_setup()
    ///     .with_save(Slot::AUTO, Checkpoint(2));
    /// ```
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn with_save(mut self, slot: Slot, value: impl SaveType) -> Self {
        self.game
            .description
            .save_setup
            .fixture((Target::Slot(slot), SlotBytes::encode(&value)));
        self
    }

    /// Put raw file bytes in a test slot, for damage or compatibility tests.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _setup = Game::new("Ship").scene(|_: &mut Scene| {}).test_setup()
    ///     .with_save_bytes(Slot::AUTO, b"damaged".to_vec());
    /// ```
    pub fn with_save_bytes(mut self, slot: Slot, bytes: Vec<u8>) -> Self {
        self.game
            .description
            .save_setup
            .fixture((Target::Slot(slot), Ok(SlotBytes(bytes))));
        self
    }

    /// Supply the starting slot value of a saved resource.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save, Default)] struct Points(u32);
    /// let _setup = Game::new("Ship").saved::<Points>(Slot::new("points"))
    ///     .scene(|_: &mut Scene| {}).test_setup().with_saved(Points(1));
    /// ```
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn with_saved(mut self, value: impl SaveType) -> Self {
        self.game.description.save_setup.fixture((
            Target::Resource(Owner::Game, Some(Any::type_id(&value))),
            SlotBytes::encode(&value),
        ));
        self
    }

    /// Supply the starting slot value of the local player's profile.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save, Default)] struct Best(u32);
    /// let _setup = Game::new("Ship").profile::<Best>(Slot::new("best"))
    ///     .scene(|_: &mut Scene| {}).test_setup().with_profile(Best(2));
    /// ```
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn with_profile(mut self, value: impl SaveType) -> Self {
        self.add_profile_fixture(SlotBytes::encode(&value), Some(Any::type_id(&value)));
        self
    }

    pub(in crate::game) fn add_profile_fixture(
        &mut self,
        bytes: Result<SlotBytes>,
        kind: Option<TypeId>,
    ) {
        self.game
            .description
            .save_setup
            .fixture((Target::Resource(Owner::Player, kind), bytes));
    }
}

impl TestGame {
    /// Read a slot through the same version chain as the running game.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// fn look(game: &thrum::TestGame) -> Loaded<Checkpoint> { game.slot(Slot::AUTO) }
    /// ```
    pub fn slot<T: SaveType>(&self, slot: Slot) -> Loaded<T> {
        match self.session.saves().storage.slot_bytes(slot) {
            Ok(Some(bytes)) => bytes.read_at(
                &self.definition.program().content,
                Some(&self.definition.program().prefabs),
                self.save_tick(),
            ),
            Ok(None) => Loaded::Missing,
            Err(error) => Loaded::Failed(error.why()),
        }
    }

    /// Read the encoded bytes of a test slot for a compatibility fixture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let game = Game::new("Ship").scene(|_: &mut Scene| {}).test()?;
    /// assert_eq!(game.save_bytes(Slot::AUTO)?, None);
    /// # Ok::<(), thrum::Error>(())
    /// ```
    /// # Errors
    /// The slot name or the file could not be read.
    pub fn save_bytes(&self, slot: Slot) -> Result<Option<Vec<u8>>> {
        self.session
            .saves()
            .storage
            .slot_bytes(slot)
            .map(|bytes| bytes.map(|bytes| bytes.0))
    }

    /// Read a saved game resource from the committed world.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Points(u32);
    /// fn points(game: &thrum::TestGame) -> Result<&Points> { game.saved() }
    /// ```
    /// # Errors
    /// The resource is not active.
    pub fn saved<T: SaveType + Resource>(&self) -> Result<&T> {
        self.session
            .world()
            .state()
            .resources
            .get::<T>()
            .ok_or_else(|| Error::invalid(type_name::<T>(), "resource is not active"))
    }

    /// Read the committed profile for one player's stay.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save, Default)] struct Best(u32);
    /// fn best(game: &thrum::TestGame) -> Result<&Best> { game.profile(Player::FIRST) }
    /// ```
    /// # Errors
    /// The profile is not registered, or the stay is not present.
    pub fn profile<T: SaveType + Resource + Default>(&self, player: Player) -> Result<&T> {
        self.session
            .world()
            .state()
            .resources
            .get::<PerPlayer<T>>()
            .and_then(|profiles| profiles.get(player))
            .ok_or_else(|| Error::invalid(type_name::<T>(), "player has no current profile"))
    }
}

macro_rules! captures {
    ($game:ty, $description:tt) => {
        impl $game {
            /// Register the read-only capture for one save type.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save)] struct Checkpoint(u32);
            /// fn capture() -> Checkpoint { Checkpoint(2) }
            /// let _game = Game::new("Ship").save(capture);
            /// ```
            pub fn save<T: SaveType, M>(mut self, capture: impl ReadFunction<M, T>) -> Self {
                self.$description.captures.push(Capture::new(capture));
                self
            }

            /// Register a capture with a shared condition for rule and frame requests.
            ///
            /// ```
            /// use thrum::prelude::*;
            /// #[derive(Save)] struct Checkpoint(u32);
            /// fn capture() -> Checkpoint { Checkpoint(2) }
            /// fn allowed() -> bool { true }
            /// let _game = Game::new("Ship").save_if(capture, allowed);
            /// ```
            pub fn save_if<T: SaveType, M, N>(
                mut self,
                capture: impl ReadFunction<M, T>,
                condition: impl ReadFunction<N, bool>,
            ) -> Self {
                let capture = Capture::new(capture).when(condition);
                self.$description.captures.push(capture);
                self
            }
        }
    };
}

captures!(Game, description);
captures!(NewGame, 0);

impl TestGame {
    fn save_tick(&self) -> crate::Tick {
        let state = self.session.world().state();
        let rate = self.definition.program().rate();
        crate::Tick {
            number: crate::TickNumber(state.tick_number(self.session.world().tick())),
            rate,
            scene_entered: crate::TickNumber(state.stage.scene_entered),
            phase_time: state.stage.phase_clock.time(rate),
        }
    }

    fn invoke_save<O: Send + 'static>(&mut self, callback: Arc<Invocation<O>>) -> Result<O> {
        self.run_invocation(Invocation {
            name: callback.name,
            signature: callback.signature.clone(),
            stream: callback.stream,
            identity: callback.identity,
            invoke: Box::new(move |context, parts, _mode| callback.call(context, parts)),
        })
    }

    fn capture_for(&mut self, kind: TypeId, name: &'static str) -> Result<Captured> {
        let callback = self
            .definition
            .captures()
            .iter()
            .find(|capture| capture.kind() == kind)
            .map(Capture::reader)
            .ok_or_else(|| Error::invalid(name, "register its save capture before play"))?;
        self.invoke_save(callback)
    }

    /// Take a read-only capture at the current committed tick, without writing a slot.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// fn capture() -> Checkpoint { Checkpoint(2) }
    /// let mut game = Game::new("Ship").save(capture).scene(|_: &mut Scene| {}).test()?;
    /// assert_eq!(game.save::<Checkpoint>()?.0, 2);
    /// # Ok::<(), thrum::Error>(())
    /// ```
    /// # Errors
    /// The save type has no capture or a capture parameter is unavailable.
    pub fn save<T: SaveType>(&mut self) -> Result<T> {
        let captured = self.capture_for(TypeId::of::<T>(), crate::names::registered::<T>())?;
        captured.typed()
    }

    pub(in crate::game) fn prepare_save_picture(&mut self) {
        self.session
            .saves()
            .storage
            .publish(self.screens.active_mut().saves_mut());
        if self.session.saves().storage.is_replay() {
            return;
        }
        for index in 0..self.definition.captures().len() {
            let capture = &self.definition.captures()[index];
            let kind = capture.kind();
            if capture
                .condition()
                .is_none_or(|f| self.invoke_save(f).unwrap_or(false))
            {
                self.screens.active_mut().saves_mut().permit(kind);
            }
        }
    }

    /// Rebuild the test fixture at this exact endpoint. Replaying a retained
    /// tick has no permission to write an external file.
    pub(in crate::game) fn settle_replay(&mut self, saves: &[SaveRequest]) {
        if self.session.saves().storage.in_memory() {
            self.settle_saves(saves);
            self.report_notices();
        }
    }

    /// Write what the tick that was just made saved, unless that tick was made before.
    pub(in crate::game) fn settle_saves(&mut self, requests: &[SaveRequest]) {
        if !self.session.owns_local_saves() {
            return;
        }
        let tick = self.session.world().tick();
        #[cfg(feature = "dev")]
        if self.went_as_it_did() {
            self.session.saves_mut().storage.poll();
            let (live, storage) = self.session.checkpoint();
            return storage.go_over(live.state(), tick);
        }
        self.save_committed_requests(requests);
        let oldest = self.session.world().oldest_tick();
        let (live, storage) = self.session.checkpoint();
        storage.confirmed(live.state(), tick, oldest);
    }

    pub(in crate::game) fn save_committed_requests(&mut self, requests: &[SaveRequest]) {
        #[cfg(feature = "dev")]
        if self.stands_in_the_past() {
            return;
        }
        if requests.is_empty() || self.session.saves().storage.is_replay() {
            return;
        }
        // A fresh request for the same slot supersedes its unclaimed receipt.
        // Settle completed writes first, including any failure from the last tick.
        self.session.saves_mut().storage.poll();
        let tick = self.session.world().tick();
        let clock = self.save_tick();
        for request in requests {
            if let Err(why) = self.session.saves().storage.checkpoint(request.slot) {
                self.session
                    .saves_mut()
                    .storage
                    .fail(request.slot.name(), why.to_string());
                continue;
            }
            let condition = self
                .definition
                .captures()
                .iter()
                .find(|capture| capture.kind() == request.kind)
                .and_then(Capture::condition);
            if condition.is_some_and(|f| !self.invoke_save(f).unwrap_or(false)) {
                continue;
            }
            let encoded = self
                .capture_for(request.kind, request.name)
                .and_then(|captured| {
                    let program = self.definition.program();
                    captured.encode(&program.content, &program.prefabs, clock)
                });
            let bytes = match encoded {
                Ok(bytes) => bytes,
                Err(why) => {
                    self.session
                        .saves_mut()
                        .storage
                        .fail(request.slot.name(), why.to_string());
                    continue;
                }
            };
            // Any save type of the game may hold the slot: only what none of them can read is kept.
            let (captures, program) = (self.definition.captures(), self.definition.program());
            self.session
                .saves_mut()
                .storage
                .look_at(request.slot, |held| {
                    let read = |capture: &Capture| {
                        (capture.decoder().read)(held, &program.content, &program.prefabs, clock)
                    };
                    let (own, others): (Vec<_>, Vec<_>) = captures
                        .iter()
                        .partition(|capture| capture.kind() == request.kind);
                    own.into_iter()
                        .map(read)
                        .next()
                        .unwrap_or_else(|| Err(Error::invalid(request.name, "no capture reads it")))
                        .map(drop)
                        .or_else(|why| {
                            let any = others.into_iter().any(|capture| read(capture).is_ok());
                            if any { Ok(()) } else { Err(why) }
                        })
                });
            self.session
                .saves_mut()
                .storage
                .write(request.slot, Ok(bytes), tick);
        }
    }
}

impl TestGame {
    #[cfg(feature = "multiplayer")]
    pub(in crate::game) fn stage_match_scene(
        &mut self,
        actions: &mut Vec<crate::input::frame::session::Sample>,
    ) -> Result {
        use crate::input::frame::session::Sample;

        self.retire_requests(&self.input_roster());
        if let Some(intent) = self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .take_if(|intent| intent.restore.is_some())
        {
            self.request_scene(intent);
        }
        if self.session.saves().restoring() {
            self.session
                .saves_mut()
                .stage(actions, self.definition.program());
            return Ok(());
        }
        let budget = Sample::room_in_frame(actions);
        if let Some(intent) = self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .as_ref()
        {
            let scene = &intent.target;
            let action = Sample::scene_request(
                scene.as_ref(),
                self.definition
                    .program()
                    .names()
                    .ordered()
                    .iter()
                    .map(|entry| entry.id),
            )
            .ok_or_else(|| Error::invalid(scene.label(), "scene does not fit a match action"))?;
            if actions.len() < thrum_network::input_batch::MAX_ACTIONS
                && action.wire_bytes() <= budget
            {
                actions.push(action);
                self.screens
                    .active_mut()
                    .primary_mut()
                    .submission
                    .requested_scene
                    .get_mut()
                    .take();
            }
        }
        Ok(())
    }

    fn request_scene(&mut self, intent: crate::runtime::SceneIntent) {
        if let Some(save) = intent.restore {
            let storage = &self.session.saves().storage;
            let bytes = storage
                .checkpoint(save.slot)
                .and_then(|()| storage.slot_bytes(save.slot));
            self.session.saves_mut().queue_restore(
                intent.from,
                intent.target,
                save,
                &self.definition.program().save_decoders,
                bytes,
            );
        } else {
            self.session.controls_mut().inputs.scene = Some(intent.target);
        }
    }

    pub(in crate::game) fn admit_save_input(&mut self) {
        self.session.controls_mut().inputs.scene = None;
        if let Some(intent) = self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut()
            .take()
        {
            self.request_scene(intent);
        }
        self.session.admit_transfer();
    }
    /// Admit a typed save into a scene by stepping the same restore input used in play.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Save)] struct Checkpoint(u32);
    /// #[derive(Scene, Default)] struct Arena;
    /// fn resume(game: &mut thrum::TestGame) -> Result { game.restore(Arena, Checkpoint(9)) }
    /// ```
    /// # Errors
    /// The save cannot be encoded or an ordinary rule refuses a tick.
    /// A refused restore is reported on the slot without failing its tick.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the fixture or restore takes an owned save value"
    )]
    pub fn restore<T: SaveType>(&mut self, scene: impl SceneType, save: T) -> Result {
        let bytes = SlotBytes::encode_at(&save, self.save_tick())?;
        self.session.saves_mut().queue_restore(
            None,
            Arc::new(scene),
            SaveRequest::for_type::<T>(Slot::AUTO),
            &self.definition.program().save_decoders,
            Ok(Some(bytes)),
        );
        while self.session.saves().restoring() {
            self.step()?;
        }
        Ok(())
    }

    /// Read the last save or restore failure for a slot.
    ///
    /// ```
    /// fn save_status(game: &thrum::TestGame) -> thrum::SaveStatus { game.save_status(thrum::Slot::AUTO) }
    /// ```
    pub fn save_status(&self, slot: Slot) -> SaveStatus {
        self.session.saves().storage.status(slot)
    }
}
