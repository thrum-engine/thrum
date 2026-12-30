//! A native host can lend one admitted tick to its rules thread. Only the
//! simulation and the buffers for that call cross the thread boundary.
//! The recording, save backend and queues of later requests stay at home.

use std::time::{Duration, Instant};

use thrum_core::sim::RuntimeEndpoint;
use thrum_render::frame::{FrameWorker, SendFault};

use {
    crate::game::host::admission::Admission,
    crate::game::seat::Borrower,
    crate::game::session::Trip,
    crate::run::input::TickInputs,
    crate::{Error, Result, TestGame},
};

struct Return {
    trip: Trip,
    result: Result<RuntimeEndpoint>,
    elapsed: Duration,
}

fn execute(mut trip: Trip) -> Return {
    let start = Instant::now();
    let result = trip.execute();
    Return {
        trip,
        result,
        elapsed: start.elapsed(),
    }
}

pub(super) struct RulesWorker {
    lane: FrameWorker<Trip, Return>,
    borrower: Borrower,
    input: Option<Box<TickInputs>>,
    pending: Option<Admission>,
}

impl RulesWorker {
    pub(super) fn open() -> std::io::Result<Self> {
        let mut policy = thrum_core::sim::FrameThread::default();
        Ok(Self {
            borrower: Borrower::default(),
            lane: FrameWorker::start(
                "thrum-rules",
                move |trip| {
                    policy.starting();
                    execute(trip)
                },
                || {},
            )?,
            input: Some(Box::default()),
            pending: None,
        })
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// The request is flushed before the worker can take it. The original
    /// stays available for restore fallback and settlement by the session.
    pub(super) fn send(&mut self, game: &mut TestGame) -> Result {
        if self.busy() || game.session.local().is_none() {
            return Err(Error::invalid("rules", "a tick is already in flight"));
        }
        game.session.world_mut().prepare_worker_publication();
        game.prepare_lent_display();
        let admission = game.admit_tick()?;
        let input = self.input.take().expect("one free input per idle worker");
        let trip = game
            .session
            .lend(&self.borrower, input, admission.needs_digest());
        match self.lane.try_send(trip) {
            Ok(()) => {
                self.pending = Some(admission);
                Ok(())
            }
            Err(SendFault::Busy(trip) | SendFault::Closed(trip)) => {
                // A failed handoff still owes the recorder exactly one outcome.
                self.complete(game, admission, execute(trip)).map(drop)
            }
        }
    }

    pub(super) fn poll(&mut self, game: &mut TestGame) -> Result<Option<Duration>> {
        // Check before consuming either the reply or its recording admission.
        if self.busy() && !game.session.awaits(&self.borrower) {
            return Err(Error::invalid("rules", "this trip belongs to another game"));
        }
        let Some(reply) = self.lane.try_recv() else {
            if self.busy() && self.lane.is_closed() {
                return Err(Error::invalid(
                    "rules",
                    "the rules worker stopped during a tick",
                ));
            }
            return Ok(None);
        };
        let admission = self.pending.take().expect("one admission for every return");
        self.complete(game, admission, reply).map(Some)
    }

    fn complete(
        &mut self,
        game: &mut TestGame,
        admission: Admission,
        returned: Return,
    ) -> Result<Duration> {
        let Return {
            trip,
            result,
            elapsed,
        } = returned;
        self.input = Some(game.session.receive(trip));
        game.settle_tick(admission, result)?;
        game.settle_lent_display()?;
        Ok(elapsed)
    }
}

/// Keep light games inline. A measured tick that spends at least a quarter
/// of a 120 Hz picture on rules makes the next tick eligible for a trip.
#[derive(Default)]
pub(super) enum Pace {
    #[default]
    Inline,
    Measuring,
    Threaded(Box<RulesWorker>),
}

impl Pace {
    pub(super) fn live(interactive: bool) -> Self {
        if interactive {
            Self::Measuring
        } else {
            Self::Inline
        }
    }

    pub(super) fn observe(&mut self, time: Duration, ticks: u32) {
        if matches!(self, Self::Measuring)
            && ticks > 0
            && time / ticks >= Duration::from_micros(2083)
        {
            *self =
                RulesWorker::open().map_or(Self::Inline, |worker| Self::Threaded(Box::new(worker)));
        }
    }

    pub(super) fn worker(&mut self) -> Option<&mut RulesWorker> {
        match self {
            Self::Threaded(worker) => Some(worker.as_mut()),
            Self::Measuring | Self::Inline => None,
        }
    }

    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Threaded(worker) if worker.busy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Game, Scene};

    #[test]
    fn picture_readings_stay_on_the_published_model_during_a_rules_trip() -> Result {
        use crate::{Camera3d, Color, Material, Model, Spot3d, Transform3d};
        #[derive(crate::Settings)]
        struct Ambience {
            #[slider(0.0..=1.0, default = 0.25)]
            light: crate::Num,
        }
        let mut game = Game::new("Last picture")
            .settings::<Ambience>()
            .scene(|scene: &mut Scene| scene.camera(Camera3d::default()))
            .test()?;
        let item = game.spawn((
            Transform3d::at(2, 1, 0),
            Model::cuboid(1, 1, 1).material(Color::RED),
        ))?;
        game.screen().edit_setting("ambience.light", 0.75)?;
        game.step()?;
        game.screen().picture(true)?;
        let inspect = |game: &mut TestGame| {
            let screen = game.screen();
            assert_eq!(
                screen.settings_panel().unwrap().value("ambience.light"),
                Some(0.75.into())
            );
            assert_eq!(
                screen.model_look(item).unwrap().material,
                Material::matte(Color::RED)
            );
            assert_eq!(screen.model_pose(item).unwrap().position, [2.0, 1.0, 0.0]);
            assert_eq!(
                screen.spot(Spot3d::on(item, [0.0, 0.0, -0.5])),
                Some([2.0, 1.0, -0.5])
            );
        };
        inspect(&mut game);
        let mut rules = RulesWorker::open().unwrap();
        rules.send(&mut game)?;
        assert!(game.session.local().is_none());
        inspect(&mut game);
        let start = Instant::now();
        while rules.poll(&mut game)?.is_none() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        Ok(())
    }

    #[test]
    fn only_the_borrowing_session_may_collect_a_rules_trip() -> Result {
        let template = || Game::new("Two lanes").scene(|_: &mut Scene| {}).test();
        let mut first = template()?;
        let mut second = template()?;
        first.step()?;
        let mut a = RulesWorker::open().unwrap();
        let mut b = RulesWorker::open().unwrap();
        a.send(&mut first)?;
        assert!(
            b.send(&mut first).is_err(),
            "a second lane cannot take an absent world"
        );
        b.send(&mut second)?;
        let start = Instant::now();
        let wrong = loop {
            let answer = a.poll(&mut second);
            if !matches!(answer, Ok(None)) {
                break answer;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        };
        assert!(
            wrong.is_err() && a.busy() && b.busy(),
            "a foreign poll returned {wrong:?} and left the second game at published tick {}",
            second.published_view().tick()
        );
        for (lane, home, tick) in [(&mut b, &mut second, 1), (&mut a, &mut first, 2)] {
            while lane.poll(home)?.is_none() {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::yield_now();
            }
            assert_eq!(home.published_view().tick(), tick);
        }
        Ok(())
    }

    #[test]
    fn one_worker_keeps_one_world_across_ticks_and_a_display_can_read_the_other_endpoint() -> Result
    {
        let template = || Game::new("One lane").scene(|_: &mut Scene| {}).test();
        let mut direct = template()?;
        let mut hosted = template()?;
        let mut rules = RulesWorker::open().unwrap();
        let world = std::ptr::from_ref(hosted.session.world());
        for tick in 0..64 {
            direct.step()?;
            rules.send(&mut hosted)?;
            assert!(rules.busy());
            assert!(hosted.session.local().is_none());
            assert!(rules.send(&mut hosted).is_err());
            assert_eq!(hosted.published_view().tick(), tick);
            hosted
                .driver()
                .render(1.0 / 120.0, Some(1.0), Some([160.0, 90.0]), true)?;
            let start = Instant::now();
            while rules.poll(&mut hosted)?.is_none() {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::yield_now();
            }
            assert_eq!(std::ptr::from_ref(hosted.session.world()), world);
            assert!(!rules.busy());
            assert_eq!(hosted.published_view().tick(), tick + 1);
            assert_eq!(hosted.digest(), direct.digest());
        }
        Ok(())
    }

    #[test]
    fn held_sticks_advance_on_every_picture_while_the_world_is_away() -> Result {
        let template = || Game::new("One lane").scene(|_: &mut Scene| {}).test();
        let mut direct = template()?;
        let mut hosted = template()?;
        let mut rules = RulesWorker::open().unwrap();
        for game in [&mut direct, &mut hosted] {
            game.screen().pad_stick(crate::Pad::RIGHT_STICK, 1.0, 0.0);
        }
        rules.send(&mut hosted)?;
        for _ in 0..3 {
            direct.draw_sample(1.0 / 120.0, Some(1.0), Some([160.0, 90.0]))?;
            hosted.draw_sample(1.0 / 120.0, Some(1.0), Some([160.0, 90.0]))?;
        }
        assert!(hosted.session.local().is_none());
        let shown = |game: &TestGame| game.screens.active().primary().input.pad.turned[2];
        assert!(shown(&direct) > 0.0);
        assert_eq!(
            shown(&hosted).to_bits(),
            shown(&direct).to_bits(),
            "a rules trip must not stop a held stick, hosted = {}, direct = {}",
            shown(&hosted),
            shown(&direct)
        );
        Ok(())
    }

    #[test]
    fn a_secondary_pause_reaches_the_same_device_after_a_rules_trip() -> Result {
        use crate::{Key, LocalPlayers, Me, Pad, Pause, Player, Split, Transform2d};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let asking = Arc::new(AtomicBool::new(false));
        let template = || {
            let switch = Arc::clone(&asking);
            Game::new("Relay")
                .local_players(LocalPlayers::up_to(2))
                .scene(move |scene: &mut Scene| {
                    scene.players().spawn(|| (Transform2d::at(0, 0),));
                    scene.split(Split::per_player());
                    let switch = Arc::clone(&switch);
                    scene.each_frame(move |me: Me, pause: Pause<'_>| {
                        if me.player() != Player::FIRST && switch.load(Ordering::Relaxed) {
                            pause.on();
                        }
                    });
                })
                .test()
        };
        let mut direct = template()?;
        let mut hosted = template()?;
        let picture =
            |game: &mut TestGame| game.draw_sample(1.0 / 120.0, Some(1.0), Some([160.0, 90.0]));
        for game in [&mut direct, &mut hosted] {
            for down in [true, false] {
                game.screen().key(Key::D, down);
                game.step()?;
                game.screen().advance(crate::seconds(0.016))?;
            }
            let pad = game.plug_in_pad();
            for button in [Pad::START, Pad::SOUTH] {
                game.pad(pad).press(button);
                game.step()?;
                game.screen().advance(crate::seconds(0.016))?;
            }
            game.step()?;
            picture(game)?;
            assert_eq!(game.screens.active().viewers().len(), 2);
        }
        let mut rules = RulesWorker::open().unwrap();
        asking.store(true, Ordering::Relaxed);
        direct.step()?;
        rules.send(&mut hosted)?;
        picture(&mut direct)?;
        picture(&mut hosted)?;
        let start = Instant::now();
        while rules.poll(&mut hosted)?.is_none() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        let playing = |game: &TestGame| {
            game.screens.active().primary().input.friends[0]
                .input
                .accepts_play_presses()
        };
        assert_eq!(direct.session.controls().inputs.pause.len(), 1);
        assert_eq!(hosted.session.controls().inputs.pause.len(), 1);
        assert!(!playing(&direct));
        assert_eq!(
            playing(&hosted),
            playing(&direct),
            "the pausing player's next press belongs to the menu"
        );
        Ok(())
    }
}
