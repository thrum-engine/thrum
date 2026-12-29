//! The windowless program that plays trials for `thrum playtest`.

use std::{
    collections::BTreeMap,
    io::{self, BufRead as _, Write as _},
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind},
    process::ExitCode,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

use thrum_playtest::protocol::{
    Answer, BEAT, Better, End, Failure, FailureKind, MARK, Measure, Offered, Play, Settings, Trial,
};

use super::{Bot, Playtest, PlaytestNumber, Scenario, Source};
use crate::{
    Error, Random, Result,
    game::{Game, GameDefinition, Launch, TestGame, recording::Hands, restart, save},
    runtime::Resources,
    settings::{self, Owner, Panel, SettingValue},
};

/// The play and tick this program is in, for the beat.
static PLAY: AtomicUsize = AtomicUsize::new(0);
static TICK: AtomicU64 = AtomicU64::new(0);
/// The words and source line of the first panic of this play.
static PANIC: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);

/// Why a play went no further, and whose code said so.
struct Broken {
    who: Option<String>,
    why: Box<Error>,
}

impl From<Error> for Broken {
    fn from(why: Error) -> Self {
        let why = Box::new(why);
        Self { who: None, why }
    }
}

fn by(who: impl Into<String>) -> impl FnOnce(Error) -> Broken {
    let who = Some(who.into());
    move |why| Broken {
        who,
        why: Box::new(why),
    }
}

impl Game {
    /// Be the worker program of `thrum playtest`, whose arguments say which part of it.
    ///
    /// ```no_run
    /// use thrum::{Game, Scene};
    /// fn game() -> Game { Game::new("Skylark").scene(|_: &mut Scene| {}) }
    /// game().__playtest_worker(game);
    /// ```
    #[doc(hidden)]
    pub fn __playtest_worker(self, game: fn() -> Self) -> ExitCode {
        let mut arguments = std::env::args().skip(1);
        let (part, input) = (arguments.next(), arguments.next().unwrap_or_default());
        let done = match part.as_deref() {
            Some("check") => self.check_candidate(&input),
            Some("offer") => self.offer(&input).map(|offered| say(&offered)),
            Some("play") => self.play_trials(game),
            Some("explore") => {
                let (name, rate) = (self.description.name.clone(), self.description.rate);
                self.trials(crate::ids::Epoch::Canonical)
                    .and_then(|trials| {
                        super::explore::explore(name, rate, &Arc::new(trials), &input)
                    })
            }
            _ => Err(Error::invalid(
                "playtest worker",
                "expected check, offer, play or explore",
            )),
        };
        match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                let _told = writeln!(io::stderr().lock(), "{error}");
                ExitCode::FAILURE
            }
        }
    }

    fn check_candidate(self, pass: &str) -> Result {
        let pass = serde_json::from_str(pass).map_err(|why| unread(&why))?;
        self.verify_dev_rules(&pass)?;
        self.__check_play()
    }

    /// Say what this game has to play, and what the settings asked about come to.
    fn offer(&self, asked: &str) -> Result<Offered> {
        let rules = self.identity()?;
        let (mut scenarios, mut unready) = (Vec::new(), BTreeMap::new());
        for scenario in &self.description.playtests {
            let name = scenario.known()?;
            let test = scenario.play(0);
            test.check(name)?;
            if let Some(Err(why)) = test.recording.as_deref().map(Hands::read) {
                unready.insert(name.to_owned(), why.to_string());
            }
            scenarios.push(name.to_owned());
        }
        let asked: Vec<Settings> = serde_json::from_str(asked).map_err(|why| unread(&why))?;
        let settings = asked
            .into_iter()
            .map(|asked| {
                let (_, panel) = self.with_settings(&asked)?;
                let held = |key: &String| Some((key.clone(), panel.value(key)?.json()));
                Ok(asked.keys().filter_map(held).collect())
            })
            .collect::<Result<_>>()?;
        let (_, panel) = self.with_settings(&Settings::new())?;
        let value = |spec: &thrum_controls::Spec| {
            Some((spec.key().to_owned(), panel.value(spec.key())?.json()))
        };
        Ok(Offered {
            game: self.description.name.clone(),
            rules,
            tick_rate: self.description.rate,
            scenarios,
            unready,
            defaults: panel.controls.specs().iter().filter_map(value).collect(),
            settings,
        })
    }

    /// The rule set's identity, which every recording of a play will hold.
    fn identity(&self) -> Result<String> {
        self.require_rules_module()?;
        let digest = self.__rules_digest().map(str::to_owned);
        digest.ok_or_else(super::super::recording::unchecked)
    }

    fn play_trials(self, game: fn() -> Self) -> Result {
        let rules = self.identity()?;
        std::panic::set_hook(Box::new(|panic| {
            let words = panic.payload_as_str().unwrap_or("a panic with no message");
            let at = panic
                .location()
                .map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column()));
            // A thread that passes a panic on would report it again; the first has the line.
            let mut first = PANIC.lock().unwrap_or_else(PoisonError::into_inner);
            first.get_or_insert_with(|| (words.to_owned(), at));
        }));
        crate::fault::tell_hangs(|error| {
            let id = PLAY.load(Ordering::Acquire);
            say(&Answer::Hangs { id, error });
        });
        let mut book = TrialBook {
            factory: game,
            current: self.trials(crate::ids::Epoch::Canonical)?,
            original: None,
        };
        say(&Answer::Ready { rules });
        let (asked, plays) = mpsc::channel::<String>();
        // The tool closes this program's input when it goes, which must also end a play that hangs.
        thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(io::Result::ok) {
                if asked.send(line).is_err() {
                    break;
                }
            }
            std::process::exit(0);
        });
        thread::spawn(|| {
            let mut told = (usize::MAX, 0);
            loop {
                thread::sleep(BEAT);
                let now = (PLAY.load(Ordering::Acquire), TICK.load(Ordering::Relaxed));
                if now != told && now.1 > 0 {
                    say(&Answer::Tick {
                        id: now.0,
                        tick: now.1,
                    });
                    told = now;
                }
            }
        });
        while let Ok(line) = plays.recv() {
            let play: Play = serde_json::from_str(&line).map_err(|why| unread(&why))?;
            TICK.store(0, Ordering::Relaxed);
            PLAY.store(play.id, Ordering::Release);
            let trial = trial(&mut book, &play);
            // The beat stays quiet between plays, so it never speaks for one that is over.
            TICK.store(0, Ordering::Relaxed);
            say(&Answer::Played { id: play.id, trial });
        }
        Ok(())
    }

    /// The game's shared resources with these settings set, and the controls that hold them.
    fn with_settings(
        &self,
        asked: &Settings,
    ) -> Result<(Vec<crate::data::value::ValueRef>, Panel)> {
        let mut world = Resources::default();
        for resource in &self.description.resources {
            world.install(resource.as_ref(), false);
        }
        shared_panel(world, &self.description.shared_settings, asked)
    }

    pub(super) fn trials(mut self, epoch: crate::ids::Epoch) -> Result<Trials> {
        let scenarios = std::mem::take(&mut self.description.playtests);
        let first = self.first;
        let (definition, launch) = self.compile(first(), epoch)?;
        Ok(Trials {
            definition,
            scenarios,
            first,
            setup: launch.setup,
        })
    }
}

fn shared_panel(
    mut world: Resources,
    shared_settings: &[settings::Shared],
    asked: &Settings,
) -> Result<(Vec<crate::data::value::ValueRef>, Panel)> {
    let mut panel = Panel::default();
    let shared = || shared_settings.iter().copied();
    for setting in shared() {
        panel.register(Owner::Shared(setting), |panel| {
            setting.declare(&world, &[], panel)
        })?;
    }
    let mut changed = Vec::new();
    for (key, value) in asked {
        let (_, field) = settings::split(key)?;
        let held = settings::edit_value(&mut panel, key, value)?;
        if let (SettingValue::Number(held), Some(asked)) = (held, value.as_f64()) {
            #[expect(clippy::cast_possible_truncation, reason = "a setting is an f32")]
            let away = (held - asked as f32).abs();
            if away > 0.001 * held.abs().max(1.0) {
                let why = format!(
                    "{asked} is outside its range or between its steps. The nearest is {held}"
                );
                return Err(Error::invalid(key, why));
            }
        }
        let Some(Owner::Shared(setting)) = panel.owner(key) else {
            return Err(Error::invalid(key, "not a shared setting"));
        };
        let next = (setting.edit)(&world, &[], field, held)?;
        world.install(next.as_ref(), false);
        changed.push(next);
    }
    Ok((changed, panel))
}

/// A search shares this immutable value across all its threads. Only the scenario
/// function is called again to create the bot and the measures for each seed.
pub(super) struct Trials {
    definition: Arc<GameDefinition>,
    pub(super) scenarios: Vec<Scenario>,
    first: fn() -> crate::data::value::ValueRef,
    setup: save::Setup,
}

/// A worker compiles the older digest epoch only if it meets a recording made there.
struct TrialBook {
    factory: fn() -> Game,
    current: Trials,
    original: Option<Trials>,
}

impl TrialBook {
    fn select(&mut self, recording: Option<&Hands>) -> Result<&Trials> {
        if recording.is_some_and(|record| record.epoch() == crate::ids::Epoch::Original) {
            if self.original.is_none() {
                self.original = Some((self.factory)().trials(crate::ids::Epoch::Original)?);
            }
            return self
                .original
                .as_ref()
                .ok_or_else(|| Error::invalid("trial", "missing historical game"));
        }
        Ok(&self.current)
    }
}

impl Trials {
    pub(super) fn start_play(
        &self,
        test: &mut Playtest,
        settings: &Settings,
        hands: Option<&Hands>,
        wants_picture: bool,
    ) -> Result<TestGame> {
        let count = test
            .numbers
            .iter()
            .filter_map(|number| match number.source {
                Source::Events(kind) => Some(kind),
                _ => None,
            });
        // Old callbacks can inspect any screen. A narrow turn and event
        // counters need only the session, even when the scene declares frames.
        let viewer = wants_picture
            || hands.is_some()
            || matches!(test.bot, Some(Bot::Legacy(_)))
            || !test.ends.is_empty()
            || test
                .numbers
                .iter()
                .any(|number| !matches!(number.source, Source::Events(_)));
        #[cfg(feature = "sound")]
        let viewer = viewer || test.listens;
        let mode = crate::game::SessionMode::trial(count, test.bot.is_some(), viewer);
        let definition = &self.definition;
        let overrides = if settings.is_empty() {
            Vec::new()
        } else {
            shared_panel(
                definition.defaults(),
                definition.shared_settings(),
                settings,
            )?
            .0
        };
        let set = !overrides.is_empty();
        let value = test.scene.take().unwrap_or_else(self.first);
        definition
            .program()
            .content
            .check_value(value.as_ref(), || value.label().to_owned())?;
        let (entry, setup) = match hands {
            Some(record) => record.entry(),
            None => (restart::Entry::Ordinary, self.setup.for_trial()?),
        };
        let launch = Launch {
            value,
            overrides,
            setup,
            crew: Some(thrum_core::sim::CrewPolicy::Serial),
            mode,
        };
        let mut world = definition.start(launch, test.seed, NonZeroUsize::MIN, &entry)?;
        if set {
            // Settings are part of the world image. The default scene alone cannot recreate them.
            world.session.record_mut().initial_entry = None;
        }
        Ok(world)
    }
}

impl Scenario {
    pub(super) fn known(&self) -> Result<&'static str> {
        match &self.name {
            Ok(name) => Ok(name),
            Err(error) => Err(Error::invalid("playtest", error.why())),
        }
    }
}

impl Playtest {
    /// Refuse a scenario that asks for two things at once, before anything is played.
    fn check(&self, name: &str) -> Result {
        let refuse = |why: String| Err(Error::invalid(format!("playtest {name}"), why));
        if self.recording.is_some() && (self.bot.is_some() || self.scene.is_some()) {
            return refuse(
                "a recording brings its own scene and its own hands. Leave out scene and bot"
                    .into(),
            );
        }
        for (index, number) in self.numbers.iter().enumerate() {
            if number.name == "seconds"
                || self.numbers[..index].iter().any(|n| n.name == number.name)
            {
                return refuse(format!(
                    "`{}` names two numbers. Every play already has `seconds`",
                    number.name
                ));
            }
        }
        Ok(())
    }

    fn step(
        &mut self,
        world: &mut TestGame,
        chances: &mut Random,
        hands: &mut Option<Hands>,
    ) -> std::result::Result<Option<End>, Broken> {
        if let Some(Bot::Turn(bot)) = &mut self.bot {
            let player = world.first_here();
            let session = &mut world.session;
            bot(session.bot_turn(player, chances)).map_err(by("the bot"))?;
            session.inbox().clear();
        }
        if let Some(Bot::Legacy(bot)) = &mut self.bot {
            let before = (world.committed_tick(), world.session.record().edits);
            bot(world, chances).map_err(by("the bot"))?;
            if (world.committed_tick(), world.session.record().edits) != before {
                let why = Error::invalid(
                    "bot",
                    "it changed the world or stepped it. A bot only reads the game and works its controls",
                );
                return Err(by("the bot")(why));
            }
        }
        match hands {
            Some(hands) => {
                if !hands.step(world)? {
                    return Ok(Some(End::InputOver));
                }
            }
            None => world.step()?,
        }
        // Every number sees the tick that ends the play, wherever its goal was declared.
        let mut reached = None;
        for number in &mut self.numbers {
            let end = number
                .after_tick(world)
                .map_err(|why| by(number.name.as_str())(why))?;
            reached = reached.or(end);
        }
        if reached.is_some() {
            return Ok(reached);
        }
        for over in &self.ends {
            if over(world).map_err(by("ends_when"))? {
                return Ok(Some(End::Ended));
            }
        }
        Ok(None)
    }
}

impl PlaytestNumber {
    fn after_tick(&mut self, world: &TestGame) -> Result<Option<End>> {
        match &mut self.source {
            Source::Goal { met, reached } => {
                *reached = met(world)?;
                return Ok(reached.then(|| End::Goal(self.name.clone())));
            }
            Source::Times { met, held, count } => {
                let holds = met(world)?;
                *count += u64::from(holds && !*held);
                *held = holds;
            }
            Source::Last(_) | Source::Events(_) => {}
        }
        Ok(None)
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a play's events are far below 2^53"
    )]
    fn at_end(self, world: &TestGame) -> std::result::Result<Measure, Broken> {
        let goal = matches!(self.source, Source::Goal { .. });
        let value = match self.source {
            Source::Goal { reached, .. } => Some(f64::from(u8::from(reached))),
            Source::Last(read) => read(world).map_err(by(self.name.as_str()))?,
            Source::Events(kind) => Some(world.session.mode().count(kind) as f64),
            Source::Times { count, .. } => Some(count as f64),
        };
        Ok(Measure {
            name: self.name,
            goal,
            better: self
                .more_is_better
                .map(|more| if more { Better::More } else { Better::Less }),
            value,
        })
    }
}

/// Play one trial to its end, whatever that is.
fn trial(game: &mut TrialBook, play: &Play) -> Trial {
    *PANIC.lock().unwrap_or_else(PoisonError::into_inner) = None;
    let mut world = None;
    // Thousands of plays would say it thousands of times. The trace of one tick shows what it says.
    let play = || crate::fault::quietly(|| run(game, play, &mut world));
    let ended = catch_unwind(AssertUnwindSafe(play));
    let tick = TICK.load(Ordering::Relaxed);
    // A rule's panic leaves the last finished tick as it was. A check's comes after its own tick.
    let ticks = world.as_ref().map_or(0, TestGame::committed_tick);
    let digest = catch_unwind(AssertUnwindSafe(|| {
        let world: &TestGame = world.as_ref()?;
        Some(format!("{:016x}", world.digest()))
    }));
    let digest = digest.ok().flatten().unwrap_or_default();
    let first = PANIC.lock().unwrap_or_else(PoisonError::into_inner).take();
    let (kind, message, at) = match ended {
        Ok(Ok((end, measures))) => {
            return Trial {
                ticks,
                digest,
                end,
                measures,
            };
        }
        Ok(Err(Broken { who, why })) => {
            let message = who.map_or_else(|| why.to_string(), |who| format!("{who}: {why}"));
            // The world turns a rule's panic into an error that names the rule and the line.
            let line = why.fault().and_then(|fault| fault.line.clone());
            match first {
                Some((_, at)) => (FailureKind::Panicked, message, line.or(at)),
                None if why.code() == "T0307" => (FailureKind::Panicked, message, line),
                None => (FailureKind::Refused, message, line),
            }
        }
        Err(_) => {
            let (message, at) = first.unwrap_or_else(|| ("a panic with no message".into(), None));
            (FailureKind::Panicked, message, at)
        }
    };
    Trial::failed(
        Failure {
            kind,
            message,
            at,
            tick,
        },
        ticks,
        digest,
    )
}

fn run(
    game: &mut TrialBook,
    play: &Play,
    world: &mut Option<TestGame>,
) -> std::result::Result<(End, Vec<Measure>), Broken> {
    let known = game.current.scenarios.iter();
    let scenario = known
        .clone()
        .find(|scenario| {
            scenario
                .name
                .as_ref()
                .is_ok_and(|name| *name == play.scenario)
        })
        .ok_or_else(|| {
            let known = known.filter_map(|scenario| scenario.name.as_ref().ok().copied());
            crate::error::unknown_name("playtest", &play.scenario, known)
        })?;
    let mut test = scenario.play(play.seed);
    test.check(&play.scenario)?;
    let mut hands = test.recording.as_deref().map(Hands::read).transpose()?;
    let trials = game.select(hands.as_ref())?;
    let last = test.lasts.ticks(trials.definition.program().rate()).max(1);
    let started = trials.start_play(
        &mut test,
        &play.settings,
        hands.as_ref(),
        play.record.is_some(),
    )?;
    let world = world.insert(started);
    #[cfg(feature = "sound")]
    if test.listens {
        world.listen()?;
    }
    let mut chances = Random::for_bot(play.seed);
    let mut end = End::TimeUp;
    for tick in 1..=last {
        TICK.store(tick, Ordering::Relaxed);
        if let Some(record) = &play.record {
            if tick == record.from + 1 {
                world.record_to_file(&record.file)?;
            } else if record.until.is_some_and(|last| tick == last + 1) {
                world.session.record_mut().recording = None;
                world.session.record_mut().recorded_file = None;
            }
        }
        if let Some(over) = test.step(world, &mut chances, &mut hands)? {
            end = over;
            break;
        }
    }
    let numbers = std::mem::take(&mut test.numbers);
    let measures = numbers.into_iter().map(|number| number.at_end(world));
    Ok((end, measures.collect::<std::result::Result<_, _>>()?))
}

/// Write one marked line. What the game printed before it may have left a line open.
pub(super) fn say(value: &impl serde::Serialize) {
    if let Ok(json) = serde_json::to_string(value) {
        let mut out = io::stdout().lock();
        let _told = out.write_all(format!("\n{MARK}{json}\n").as_bytes());
        let _sent = out.flush();
    }
}

pub(super) fn unread(why: &serde_json::Error) -> Error {
    Error::invalid("playtest worker", why.to_string())
}

#[cfg(test)]
mod tests {
    use super::{Game, Playtest, Settings};

    #[derive(crate::Event)]
    struct Bell([u64; 32]);

    fn ring(mut events: crate::Emit<'_, Bell>) {
        events.send(Bell([17; 32]));
    }

    fn counted() -> (f64, usize) {
        let game = Game::new("Clock")
            .max_entities(1)
            .scene(|scene: &mut crate::Scene| {
                scene.on_enter(ring);
                scene.rules(ring);
            });
        let mut test = Playtest::bare(17);
        test.count::<Bell>("chimes");
        let mut world = game
            .trials(crate::ids::Epoch::Canonical)
            .unwrap()
            .start_play(&mut test, &Settings::new(), None, false)
            .unwrap();
        assert!(world.screens.get().is_none());
        let mut hands = None;
        let mut random = crate::Random::for_bot(17);
        for _ in 0..1024 {
            assert!(matches!(
                test.step(&mut world, &mut random, &mut hands),
                Ok(None)
            ));
        }
        let count = test
            .numbers
            .pop()
            .unwrap()
            .at_end(&world)
            .ok()
            .unwrap()
            .value
            .unwrap();
        let retained_trial_event_bytes = world.events::<Bell>().len() * size_of::<Bell>();
        (count, retained_trial_event_bytes)
    }

    #[test]
    fn trial_counts_from_the_first_scene_entry() {
        assert_eq!(counted().0, 1025.0);
    }

    #[test]
    fn trial_without_a_reader_retains_no_unread_event_bytes() {
        assert_eq!(counted().1, 0);
    }

    #[test]
    fn reading_a_bot_inbox_does_not_consume_a_counter() {
        let game = Game::new("One reader").scene(|scene: &mut crate::Scene| {
            scene.on_enter(ring);
            scene.rules(ring);
        });
        let mut test = Playtest::bare(1);
        test.turn(|mut turn| {
            if turn.committed_tick() != 1 {
                assert_eq!(turn.events::<Bell>().len(), 1);
            }
            Ok(())
        });
        test.count::<Bell>("chimes");
        let mut world = game
            .trials(crate::ids::Epoch::Canonical)
            .unwrap()
            .start_play(&mut test, &Settings::new(), None, false)
            .unwrap();
        assert!(world.screens.get().is_none());
        let mut hands = None;
        let mut random = crate::Random::for_bot(1);
        for _ in 0..12 {
            assert!(matches!(
                test.step(&mut world, &mut random, &mut hands),
                Ok(None)
            ));
        }
        let count = test.numbers.pop().unwrap().at_end(&world).ok().unwrap();
        assert_eq!(count.value, Some(13.0));
    }

    #[test]
    fn a_thousand_seeds_share_one_program_and_schedule_across_workers() {
        use crate::{ResMut, Resource, Scene};
        use std::sync::Arc;
        #[derive(Scene, Default)]
        struct Round(u64);
        #[derive(Resource)]
        struct Meter(u64);
        fn seeded(test: &mut Playtest) {
            test.scene(Round(test.seed()));
        }
        let game = Game::new("One schedule")
            .max_entities(2)
            .resource(Meter(0))
            .scene(|scene: &mut Scene<Round>| {
                scene.rules(|mut meter: ResMut<'_, Meter>| meter.0 += 1);
            })
            .playtest(seeded);
        let trials = game.trials(crate::ids::Epoch::Canonical).unwrap();
        let settings = Settings::new();
        let first = trials
            .start_play(&mut Playtest::bare(0), &settings, None, false)
            .unwrap();
        let schedule = first.session.world().runtime().schedule();
        std::thread::scope(|scope| {
            let trials = &trials;
            let settings = &settings;
            for worker in 0..4 {
                scope.spawn(move || {
                    for seed in (worker..1000).step_by(4) {
                        let mut test = trials.scenarios[0].play(seed);
                        let mut world =
                            trials.start_play(&mut test, settings, None, false).unwrap();
                        assert!(Arc::ptr_eq(&trials.definition, &world.definition));
                        assert!(std::ptr::eq(
                            schedule,
                            world.session.world().runtime().schedule()
                        ));
                        assert_eq!(world.scene::<Round>().unwrap().0, seed);
                        world.step().unwrap();
                        assert_eq!(world.resource::<Meter>().unwrap().0, 1);
                    }
                });
            }
        });
        assert_eq!(first.resource::<Meter>().unwrap().0, 0);
    }

    #[test]
    fn a_trial_borrows_no_helpers() {
        let game = Game::new("one trial").scene(|_: &mut crate::Scene| {});
        let world = game
            .trials(crate::ids::Epoch::Canonical)
            .unwrap()
            .start_play(&mut Playtest::bare(17), &Settings::new(), None, false)
            .unwrap();
        assert_eq!(
            world.session.world().runtime().crew_policy(),
            thrum_core::sim::CrewPolicy::Serial
        );
    }
}
