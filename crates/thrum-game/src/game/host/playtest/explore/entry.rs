//! Run a search, compare it with the last one and send the completed report to the caller.

use std::{
    io::Read as _,
    sync::{Arc, RwLock},
    thread,
    time::Instant,
};
use thrum_playtest::explore::{Archive, Ask, Explored, Said};

use super::{
    FEWEST, Search,
    crew::{self, Done, Table, Task},
    hands::Habits,
    player::Player,
    sight::{self, Known, WHICH},
};
use crate::{
    Result,
    game::host::playtest::{
        launch::Trials,
        report::{say, unread},
    },
};

/// Be the worker of a search: play, say what was found, and keep it for the next one.
pub(in crate::game::host::playtest) fn run(
    name: String,
    rate: u32,
    trials: &Arc<Trials>,
    asked: &str,
) -> Result {
    let ask: Ask = serde_json::from_str(asked).map_err(|why| unread(&why))?;
    // The tool closes this program's input when it goes, which must end a search as well.
    thread::spawn(|| {
        let _over = std::io::stdin().lock().read_to_end(&mut Vec::new());
        std::process::exit(0);
    });
    let _reports = crate::fault::Diagnostics::default().reporting(|report| {
        if let Some(error) = report.words() {
            say(&Said::Hangs(error));
        }
    });
    let explored = search(name, rate, trials, ask)?;
    say(&Said::Explored(Box::new(explored)));
    Ok(())
}

fn search(name: String, rate: u32, trials: &Arc<Trials>, ask: Ask) -> Result<Explored> {
    let alone = Arc::default();
    let (ask, began) = (Arc::new(ask), Instant::now());
    let table = RwLock::new(Table {
        archive: Archive::new(FEWEST),
        known: Arc::new(Known::default()),
        habits: Habits::default(),
    });
    let recruit = |known, beat| {
        Player::new(
            Arc::clone(trials),
            Arc::clone(&ask),
            known,
            beat,
            began,
            Arc::clone(&alone),
        )
    };
    crew::with_crew(recruit, &ask, &table, began, say, |crew| {
        let Done::Met(known) = crew.one(Task::Meet(ask.seed))? else {
            unreachable!("a task's own answer")
        };
        crew.table().known = Arc::new(*known);
        let mut search = Search::new(crew, &ask, began, rate);
        search.start(ask.seed)?;
        search.play()?;
        search.tell(name)
    })
}

impl Search<'_> {
    /// Look again at what seems wrong, and put everything into a report.
    fn tell(mut self, game: String) -> Result<Explored> {
        let (before, uncompared) = match self.earlier() {
            Ok(before) => (before, None),
            Err(why) => (None, Some(why)),
        };
        if let Some(before) = &before {
            self.try_old_ways(before)?;
        }
        let dry = self.quiet >= super::DRY;
        let shut = self.shut_in()?;
        self.differs()?;
        let slow = self.slow()?;
        let milestones = self.milestones();
        let mut findings = self.findings()?;
        findings.extend(shut);
        findings.extend(slow);
        findings.sort_by(|a, b| {
            (a.fault, a.by, std::cmp::Reverse(a.times), a.tick).cmp(&(
                b.fault,
                b.by,
                std::cmp::Reverse(b.times),
                b.tick,
            ))
        });
        let milestones = self.record_milestones(milestones)?;
        let goals = self.goals(&milestones);
        let levels = self.levels()?;
        let since = before
            .map(|before| self.since(&before, &milestones, &mut findings))
            .transpose()?;
        self.keep(&findings)?;
        let table = self.crew.look();
        let known = Arc::clone(&table.known);
        let mut words: Vec<_> = self
            .values
            .iter()
            .filter(|(name, (path, _))| !known.idle.contains(name) && !path.starts_with(WHICH))
            .map(|(_, (path, values))| (path.clone(), values.iter().cloned().collect()))
            .collect();
        words.sort();
        Ok(Explored {
            game,
            version: self.ask.version.clone(),
            seed: self.ask.seed,
            worlds: self.worlds.clone(),
            ticks: self.ticks,
            attempts: self.attempts,
            dry,
            cut_short: self.cut_short,
            gave_up: false,
            controls: known
                .controls
                .iter()
                .map(|c| format!("{}.{}", sight::short(&c.map), c.field))
                .collect(),
            player: known.player.clone(),
            words,
            goals,
            milestones,
            cell: known.cell,
            states: table.archive.states().len(),
            levels,
            findings,
            since,
            uncompared,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Ask, search};
    use crate::{Game, Scene, ids::Epoch};

    #[test]
    fn one_and_four_players_report_the_same_attempts() {
        #[derive(crate::Actions)]
        struct Tap {
            #[bind(crate::Key::Space)]
            tap: crate::Button,
        }

        fn press(at: &mut crate::Transform2d, controls: &Tap) {
            at.position.x = crate::num(if controls.tap.pressed { 0.125 } else { 0.0 });
        }

        let game =
            Game::new("One round")
                .max_entities(2)
                .tick_rate(1)
                .scene(|scene: &mut Scene| {
                    scene
                        .players()
                        .spawn(|| (crate::Transform2d::ORIGIN,))
                        .control(press);
                });
        let trials = Arc::new(game.trials(Epoch::Canonical).unwrap());
        let scratch = thrum_test_support::Scratch::new("same-attempts");
        let play = |jobs| {
            let ask = Ask {
                version: "first".to_owned(),
                seed: 37,
                ticks: 80,
                seconds: 300.0,
                settings: thrum_playtest::protocol::Settings::new(),
                scenario: None,
                goal: None,
                jobs,
                stuck_after: 300.0,
                skip: Vec::new(),
                slowly: None,
                until: Some(8),
                folder: scratch.path().to_owned(),
                before: None,
            };
            let report = search("One round".to_owned(), 1, &trials, ask).unwrap();
            assert_eq!(report.controls.len(), 1);
            assert_eq!(report.attempts, 64);
            assert!(report.ticks > 0);
            assert!(!report.cut_short);
            serde_json::to_value(report).unwrap()
        };
        assert_eq!(play(1), play(4));
    }
}
