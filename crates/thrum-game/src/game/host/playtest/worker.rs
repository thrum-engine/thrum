//! The windowless program that plays trials for `thrum playtest`.

use std::{
    collections::BTreeMap,
    io::{self, BufRead as _, Write as _},
    process::ExitCode,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

use thrum_playtest::protocol::{
    Answer, BEAT, Better, End, Failure, FailureKind, Measure, Offered, Play, Settings, Trial,
};

use super::{
    Bot, Playtest, PlaytestNumber, Source,
    launch::Trials,
    report::{say, unread},
};
use {
    crate::game::host::recording::{Hands, TrialInputs},
    crate::{Error, Game, Random, Result, TestGame},
};

/// Only the worker loop and its two reporters share this progress.
#[derive(Default)]
struct Progress {
    play: Mutex<Option<usize>>,
    tick: AtomicU64,
}

impl Progress {
    fn start(&self, id: usize) {
        let mut active = self.play.lock().unwrap_or_else(PoisonError::into_inner);
        self.tick.store(0, Ordering::Relaxed);
        *active = Some(id);
    }

    fn finish(&self) {
        *self.play.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn hangs(&self, report: crate::fault::Hang<'_>) {
        let active = self.play.lock().unwrap_or_else(PoisonError::into_inner);
        // The worker can finish a play between the observer waking up
        // and this lock. Recheck the turn while the play ID is fixed.
        if let Some(id) = *active
            && let Some(error) = report.words()
        {
            say(&Answer::Hangs { id, error });
        }
    }

    fn pulse(worker: &Arc<Self>) {
        let worker = Arc::downgrade(worker);
        thread::spawn(move || {
            let mut told = None;
            loop {
                thread::sleep(BEAT);
                let Some(worker) = worker.upgrade() else {
                    return;
                };
                let active = worker.play.lock().unwrap_or_else(PoisonError::into_inner);
                let tick = worker.tick.load(Ordering::Relaxed);
                if let Some(id) = *active
                    && tick > 0
                    && told != Some((id, tick))
                {
                    say(&Answer::Tick { id, tick });
                    told = Some((id, tick));
                }
            }
        });
    }
}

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
                        super::explore::entry::run(name, rate, &Arc::new(trials), &input)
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
        digest.ok_or_else(crate::game::recording::unchecked)
    }

    fn play_trials(self, game: fn() -> Self) -> Result {
        let rules = self.identity()?;
        let progress = Arc::new(Progress::default());
        let hangs = Arc::clone(&progress);
        let _reports =
            crate::fault::Diagnostics::default().reporting(move |report| hangs.hangs(report));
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
        Progress::pulse(&progress);
        while let Ok(line) = plays.recv() {
            let play: Play = serde_json::from_str(&line).map_err(|why| unread(&why))?;
            progress.start(play.id);
            let trial = trial(&mut book, &play, &progress.tick);
            progress.finish();
            say(&Answer::Played { id: play.id, trial });
        }
        Ok(())
    }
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
        hands: &mut Option<TrialInputs>,
    ) -> std::result::Result<Option<End>, Broken> {
        if let Some(Bot::Turn(bot)) = &mut self.bot {
            let player = world.first_here();
            let session = &mut world.session;
            bot(session.bot_turn(player, chances)).map_err(by("the bot"))?;
            session.inbox().clear();
        }
        if let Some(Bot::Legacy(bot)) = &mut self.bot {
            // A step followed by a rewind returns to the same tick, but
            // the trial has counted that step and the branch has changed.
            let state = |game: &TestGame| {
                (
                    game.session.world().runtime().endpoint(),
                    game.session.record().edits,
                )
            };
            let before = state(world);
            bot(world, chances).map_err(by("the bot"))?;
            if state(world) != before {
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
fn trial(game: &mut TrialBook, play: &Play, progress: &AtomicU64) -> Trial {
    let mut world = None;
    // Thousands of plays would say it thousands of times. The trace shows one tick.
    let ended = crate::fault::attempt(true, || run(game, play, &mut world, progress));
    let tick = progress.load(Ordering::Relaxed);
    // A rule's panic leaves the last finished tick as it was. A check's comes after its own tick.
    let ticks = world.as_ref().map_or(0, TestGame::committed_tick);
    let digest = crate::fault::attempt(true, || {
        let world: &TestGame = world.as_ref()?;
        Some(format!("{:016x}", world.digest()))
    });
    let digest = digest.ok().flatten().unwrap_or_default();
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
            let kind = if why.code() == "T0307" {
                FailureKind::Panicked
            } else {
                FailureKind::Refused
            };
            (kind, message, line)
        }
        Err((message, at)) => (FailureKind::Panicked, message, at),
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
    progress: &AtomicU64,
) -> std::result::Result<(End, Vec<Measure>), Broken> {
    let known = game.current.scenarios().iter();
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
    let hands = test.recording.as_deref().map(Hands::read).transpose()?;
    let trials = game.select(hands.as_ref())?;
    let last = test.lasts.ticks(trials.rate()).max(1);
    let started = trials.start_play(
        &mut test,
        &play.settings,
        hands.as_ref(),
        play.record.is_some(),
    )?;
    let world = world.insert(started);
    let mut hands = hands.map(|record| record.play(world));
    #[cfg(feature = "sound")]
    if test.listens {
        world.listen()?;
    }
    let mut chances = Random::for_bot(play.seed);
    let mut end = End::TimeUp;
    for tick in 1..=last {
        progress.store(tick, Ordering::Relaxed);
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
    fn legacy_bot_cannot_hide_a_commit_by_returning_to_the_same_tick() -> crate::Result {
        let trials = Game::new("Clock")
            .scene(|scene: &mut crate::Scene| {
                scene.on_enter(ring);
                scene.rules(ring);
            })
            .trials(crate::ids::Epoch::Canonical)?;
        for replay in [false, true] {
            let mut test = Playtest::bare(17);
            test.count::<Bell>("chimes");
            test.bot(move |game, _| {
                if replay {
                    game.rewind(1)?;
                    assert!(game.replay_next()?);
                } else {
                    game.step()?;
                    game.rewind(1)?;
                }
                Ok(())
            });
            let mut world = trials.start_play(&mut test, &Settings::new(), None, false)?;
            world.step()?;
            let mut random = crate::Random::for_bot(17);
            let failure = test
                .step(&mut world, &mut random, &mut None)
                .expect_err("a bot committed a tick on a discarded branch");
            assert_eq!(failure.who.as_deref(), Some("the bot"));
            assert!(
                failure
                    .why
                    .to_string()
                    .contains("changed the world or stepped it")
            );
            assert_eq!(world.committed_tick(), 1);
        }
        Ok(())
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
        let definition = &first.definition;
        let schedule = first.session.world().runtime().schedule();
        std::thread::scope(|scope| {
            let trials = &trials;
            let settings = &settings;
            for worker in 0..4 {
                scope.spawn(move || {
                    for seed in (worker..1000).step_by(4) {
                        let mut test = trials.scenarios()[0].play(seed);
                        let mut world =
                            trials.start_play(&mut test, settings, None, false).unwrap();
                        assert!(Arc::ptr_eq(definition, &world.definition));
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
    fn reordering_the_seeds_repeats_every_trial_byte() {
        use super::{End, Play, TrialBook, trial};
        use crate::{Scene, ids::Epoch};
        use std::sync::atomic::AtomicU64;

        #[derive(Scene, Default)]
        struct Start(u64);

        fn bells(test: &mut Playtest) {
            test.scene(Start(test.seed()));
            test.turn(|mut turn| {
                let _heard = turn.events::<Bell>();
                let _choice = turn.random().below(37);
                Ok(())
            });
            test.count::<Bell>("chimes");
            test.number("seed", |game| Ok(game.scene::<Start>()?.0));
            test.goal("finished", |game| Ok(game.committed_tick() == 5));
        }

        fn game() -> Game {
            Game::new("Seed order")
                .max_entities(2)
                .scene(|scene: &mut Scene<Start>| {
                    scene.on_enter(ring);
                    scene.rules(ring);
                })
                .playtest(bells)
        }

        let mut book = TrialBook {
            factory: game,
            current: game().trials(Epoch::Canonical).unwrap(),
            original: None,
        };
        let mut play = |seed| {
            let asked = Play {
                id: 0,
                scenario: "bells".to_owned(),
                seed,
                settings: Settings::new(),
                record: None,
            };
            let got = trial(&mut book, &asked, &AtomicU64::default());
            assert_eq!(got.end, End::Goal("finished".to_owned()));
            assert_eq!(got.ticks, 5);
            assert_eq!(got.measures[0].value, Some(6.0));
            assert_eq!(got.measures[2].value, Some(1.0));
            assert_eq!(got.digest.len(), 16);
            serde_json::to_vec(&got).unwrap()
        };
        let first: Vec<_> = (0..32).map(&mut play).collect();
        assert_ne!(first[0], first[1]);
        for (seed, expected) in (0..32).rev().zip(first.into_iter().rev()) {
            assert_eq!(play(seed), expected);
        }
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
