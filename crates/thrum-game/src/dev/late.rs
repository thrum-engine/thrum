//! The pictures of the last minutes: how long each stood, at which tick, and for one that came late what held it
//! up. A game keeps them while a tool is attached, so that somebody who says "it just hitched" can ask why.
//!
//! A picture stands from one call of the game to the next. What the call did is measured as it goes: each tick,
//! rule and frame function, and what [`noted`] tells of shaders and loads. Of a usual picture one short row
//! remains. Of a late one everything remains, and [`Late::told`] says in a sentence what took the time.

use std::{collections::VecDeque, time::Duration};

use serde_json::{Value, json};
use thrum_core::noted::{self, Noted, Work};

use super::Instant;

/// How far back the pictures go, in milliseconds.
const KEPT: u32 = 300_000;
/// The most rows, at 120 pictures a second for so long.
const ROWS: usize = 36_000;
/// The most late pictures. The least late makes room.
const LATE: usize = 96;
/// How many an answer lists, unless it is asked for more.
const LISTED: usize = 8;
/// The usual picture is the middle one of so many.
const PACE: usize = 63;
/// The pace of a game without a display, which nobody holds to one.
const NO_DISPLAY: Duration = Duration::from_nanos(16_666_667);
/// What a late picture's list of names keeps of each kind.
const NAMES: usize = 6;
const ALL_OVER: &str =
    "no one thing: all of it was slower, as when something else has the processor";
/// Something else that takes longer than usual when a shader is new.
const RECORDS: &str = "recording the picture's passes";
/// For so many pictures a browser can be at shaders that it said were built.
const STILL_BUILDS: u32 = 12;
/// So many entities at once are worth a word.
const CROWD: u32 = 100;

/// How long parts of one picture took, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stages {
    /// Making the picture's rows from the world, and sending them to the graphics chip.
    pub(crate) upload: u32,
    /// Recording the passes.
    pub(crate) encode: u32,
    /// Waiting for the display to take a picture.
    pub(crate) wait: u32,
}

/// One picture, for as long as they are kept.
#[derive(Clone, Copy, Debug, Default)]
struct Row {
    /// Milliseconds since the first.
    at: u32,
    tick: u32,
    /// How long it stood, in microseconds.
    took: u32,
    /// How long the game was at work on it.
    busy: u32,
    ticks: u32,
    draw: u32,
    stages: Stages,
    /// The end of its submission's number, by which the stages find it when they are known.
    submission: u32,
}

/// A rule in one picture, before anybody looks its name up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ran {
    pub(crate) index: usize,
    pub(crate) nanos: u64,
    pub(crate) runs: u32,
    pub(crate) spawned: u32,
}

/// The picture that is being made, and the last one until the next begins.
#[derive(Default)]
struct Open {
    began: Option<Instant>,
    /// The display's clock at its start.
    now: Duration,
    busy: Duration,
    /// The last tick, and the longest with its time.
    tick: u64,
    longest: (u64, Duration),
    ticks: Duration,
    /// How long of that something was made ready.
    loads: Duration,
    draw: Duration,
    rules: Vec<Ran>,
    notes: Vec<Noted>,
    submission: Option<u64>,
    stages: Stages,
    /// The game stood still for a tool or a menu.
    still: bool,
}

/// A picture that came late, with everything that is known of it.
struct Slow {
    row: Row,
    /// The tick to go to.
    tick: u64,
    usual: u32,
    /// How long its ticks were at making something ready.
    loads: u32,
    rules: Vec<(String, Ran)>,
    notes: Vec<Noted>,
    /// What changed much of the world at once in it or in the one before: a crowd, or another level.
    crowd: Option<String>,
    /// The shaders that a picture shortly before had built.
    built: Option<String>,
}

/// What a game remembers of its pictures.
#[derive(Default)]
pub(crate) struct Late {
    notes: noted::Notes,
    began: Option<Instant>,
    arrived: Option<Instant>,
    /// Room for what comes from [`noted`], which goes to the picture that is being made.
    later: Vec<Noted>,
    rows: VecDeque<Row>,
    slow: Vec<Slow>,
    pace: VecDeque<u32>,
    open: Open,
    /// The same of the picture before.
    crowd: Option<String>,
    submitted: Option<u64>,
    /// The shaders that were built last, and for how many more pictures a browser can still be at them.
    built: (u32, String),
    /// The passes of the last picture that the graphics chip timed, the longest first.
    passes: Vec<(String, f64)>,
    pictures: u64,
    /// What keeping it all has cost.
    own: Duration,
    timed: u32,
}

fn micros(time: Duration) -> u32 {
    u32::try_from(time.as_micros()).unwrap_or(u32::MAX)
}

/// Told apart from those of the last seconds by its last bits.
#[expect(clippy::cast_possible_truncation, reason = "its last bits are enough")]
const fn short(submission: u64) -> u32 {
    submission as u32
}

fn ms(micros: u32) -> f64 {
    (f64::from(micros) / 100.0).round() / 10.0
}

impl Late {
    /// A new screen, including one installed by a successful reload, owns its own observations.
    pub(crate) fn follow(&mut self, notes: &noted::Notes) {
        self.notes.clone_from(notes);
    }

    /// A call of the game begins at this time of its display, which ends the picture before. `name` gives the
    /// name of a rule.
    pub(crate) fn begin(&mut self, now: Duration, display: bool, name: impl Fn(usize) -> String) {
        let start = Instant::now();
        self.notes.listen(move || start.elapsed());
        self.began.get_or_insert(start);
        if self.open.began.is_some() {
            self.close(now, display, name);
        }
        let Open {
            mut rules,
            mut notes,
            ..
        } = std::mem::take(&mut self.open);
        rules.clear();
        notes.clear();
        self.open = Open {
            began: self.arrived.take().or(Some(start)),
            now,
            rules,
            notes,
            ..Open::default()
        };
        self.own += start.elapsed();
    }

    /// The host has come to the game, which begins a moment later.
    pub(crate) fn arrive(&mut self) {
        self.arrived = Some(Instant::now());
    }

    /// The game stood behind something or was put away, so nobody waited for the last picture.
    pub(crate) fn forget_last(&mut self) {
        self.open.began = None;
    }

    pub(crate) fn ticked(&mut self, tick: u64, took: Duration) {
        self.open.tick = tick;
        self.open.ticks += took;
        if took >= self.open.longest.1 {
            self.open.longest = (tick, took);
        }
    }

    /// The world has gone as far as it does for this picture.
    pub(crate) fn advanced(
        &mut self,
        tick: u64,
        rules: impl IntoIterator<Item = Ran>,
        still: bool,
    ) {
        self.open.tick = tick;
        self.open.rules.extend(rules);
        self.notes.take(&mut self.later);
        let loads = self.later.iter().filter(|note| note.work == Work::Load);
        self.open.loads += loads.map(|note| note.took).sum::<Duration>();
        self.open.notes.append(&mut self.later);
        self.open.still = still;
    }

    /// The frame functions ran, and what the scene shows was gathered.
    pub(crate) fn drew(&mut self, took: Duration) {
        self.open.draw += took;
    }

    /// The picture is on its way to the display.
    pub(crate) fn submitted(&mut self, submission: Option<u64>) {
        let start = Instant::now();
        // A page looks again before its next picture, with nothing new submitted.
        let new = submission.is_none() || submission != self.submitted;
        if let Some(began) = self.open.began.filter(|_| new) {
            self.submitted = submission;
            self.open.busy = start.duration_since(began);
            self.open.submission = submission;
            self.notes.take(&mut self.later);
            self.open.notes.append(&mut self.later);
        }
        self.own += start.elapsed();
    }

    /// What the renderer says of a submission, once the graphics chip has done it.
    pub(crate) fn measured(&mut self, submission: u64, stages: Stages) {
        if self.open.submission == Some(submission) {
            self.open.stages = stages;
        }
        let same = |row: &&mut Row| row.submission == short(submission);
        if let Some(row) = self.rows.iter_mut().rev().take(64).find(same) {
            row.stages = stages;
        }
        let mut slow = self.slow.iter_mut().rev().take(8).map(|slow| &mut slow.row);
        if let Some(row) = slow.find(same) {
            row.stages = stages;
        }
    }

    /// The passes that the graphics chip timed in one picture.
    pub(crate) fn passes(&mut self, mut passes: Vec<(String, f64)>) {
        passes.sort_by(|a, b| b.1.total_cmp(&a.1));
        passes.truncate(NAMES);
        self.passes = passes;
    }

    /// Whether the next picture should be timed by the graphics chip. One in many is, which costs nothing.
    pub(crate) fn times_passes(&mut self) -> bool {
        self.timed = (self.timed + 1) % 256;
        self.timed == 0
    }

    fn usual(&self) -> Option<u32> {
        let mut pace: Vec<_> = self.pace.iter().copied().collect();
        pace.sort_unstable();
        // The first pictures of a game are no measure of the rest.
        (pace.len() >= 9).then(|| pace[pace.len() / 2])
    }

    /// What each part of a usual picture takes.
    fn usual_stages(&self) -> Row {
        let middle = |of: fn(&Row) -> u32| {
            // The last minute is as good a measure as all of them.
            let mut all: Vec<_> = self.rows.iter().rev().take(3600).map(of).collect();
            all.sort_unstable();
            all.get(all.len() / 2).copied().unwrap_or(0)
        };
        Row {
            draw: middle(|row| row.draw),
            stages: Stages {
                upload: middle(|row| row.stages.upload),
                encode: middle(|row| row.stages.encode),
                wait: middle(|row| row.stages.wait),
            },
            ..Row::default()
        }
    }

    fn close(&mut self, now: Duration, display: bool, name: impl Fn(usize) -> String) {
        let open = &mut self.open;
        // A page that is not ready for another picture lets the game go on without one.
        open.busy = open.busy.max(open.ticks + open.draw);
        let took = if display {
            now.saturating_sub(open.now).max(open.busy)
        } else {
            open.busy
        };
        let most = open.rules.iter().max_by_key(|ran| ran.spawned);
        let most = most.filter(|ran| ran.spawned >= CROWD);
        let crowd = most.map(|ran| {
            let (rule, born) = (name(ran.index), ran.spawned);
            format!("the rule `{rule}` had just spawned {born} entities, and ")
        });
        let shaders = open.notes.iter().filter(|note| note.work == Work::Shader);
        let shaders = list(shaders.map(|note| &*note.name));
        let built = (self.built.0 > 0).then(|| self.built.1.clone());
        self.built = match shaders {
            none if none.is_empty() => (
                self.built.0.saturating_sub(1),
                std::mem::take(&mut self.built.1),
            ),
            some => (STILL_BUILDS, some),
        };
        let level = |note: &Noted| note.name == noted::LEVEL && micros(note.took) >= 500;
        let level = open.notes.iter().any(level);
        let crowd =
            crowd.or_else(|| level.then(|| "the level had just been changed, and ".to_owned()));
        let before = std::mem::replace(&mut self.crowd, crowd.clone());
        let began = self.began.unwrap_or_else(Instant::now);
        let row = Row {
            at: u32::try_from(began.elapsed().as_millis()).unwrap_or(u32::MAX),
            tick: u32::try_from(open.tick).unwrap_or(u32::MAX),
            took: micros(took),
            busy: micros(open.busy),
            ticks: micros(open.ticks),
            draw: micros(open.draw),
            stages: open.stages,
            submission: open.submission.map_or(0, short),
        };
        self.pictures += 1;
        while self.rows.len() >= ROWS || self.rows.front().is_some_and(|old| old.at + KEPT < row.at)
        {
            self.rows.pop_front();
        }
        self.rows.push_back(row);
        let first = row.at.saturating_sub(KEPT);
        let usual = self.usual();
        if self.pace.len() == PACE {
            self.pace.pop_front();
        }
        self.pace.push_back(row.took);
        let Some(usual) = usual else { return };
        let floor = if display {
            usual + 4000
        } else {
            micros(NO_DISPLAY)
        };
        if row.took <= floor.max(usual + usual / 2) || self.open.still && row.busy < 50_000 {
            return;
        }
        let mut rules = std::mem::take(&mut self.open.rules);
        rules.sort_by_key(|ran| std::cmp::Reverse(ran.nanos));
        rules.truncate(NAMES);
        let mut notes = std::mem::take(&mut self.open.notes);
        notes.sort_by_key(|note| std::cmp::Reverse(note.took));
        let slow = Slow {
            row,
            tick: if self.open.longest.1.is_zero() {
                self.open.tick
            } else {
                self.open.longest.0
            },
            usual,
            loads: micros(self.open.loads),
            rules: rules
                .into_iter()
                .map(|ran| (name(ran.index), ran))
                .collect(),
            notes,
            crowd: crowd.or(before),
            built,
        };
        self.slow.retain(|slow| slow.row.at >= first);
        if self.slow.len() == LATE {
            let least = (0..LATE).min_by_key(|at| self.slow[*at].over());
            self.slow.remove(least.expect("some that are late"));
        }
        self.slow.push(slow);
    }

    /// The worst of the last minutes with the cause of each, or every picture about a tick.
    pub(crate) fn told(&self, all: bool, about: Option<u64>) -> Value {
        let Some(last) = self.rows.back() else {
            return json!({"pictures": 0, "late": 0, "worst": []});
        };
        let mut took: Vec<_> = self.rows.iter().map(|row| row.took).collect();
        took.sort_unstable();
        let most = |share: usize| took[(took.len() - 1) * share / 1000];
        let usual = self.usual_stages();
        let mut worst: Vec<_> = self.slow.iter().collect();
        worst.sort_by_key(|slow| std::cmp::Reverse(slow.row.took));
        // Of many that waited for the same thing the worst stands for all.
        let mut listed: Vec<(String, u32, Value)> = Vec::new();
        for slow in worst {
            let causes = slow.causes(&usual, &self.passes);
            let first = causes.first();
            let kind = first.filter(|cause| cause.over.saturating_mul(4) >= slow.over());
            let kind = kind.map_or("", |cause| &cause.kind).to_owned();
            match listed.iter_mut().find(|(known, ..)| !all && *known == kind) {
                Some((_, times, _)) => *times += 1,
                None => listed.push((kind, 1, slow.told(last.at, causes))),
            }
        }
        let left_out = if all {
            0
        } else {
            listed.len().saturating_sub(LISTED)
        };
        listed.truncate(listed.len() - left_out);
        let worst = listed.into_iter().map(|(_, times, mut told)| {
            if times > 1 {
                told["pictures_late_for_this"] = times.into();
            }
            told
        });
        let mut told = json!({
            "pictures": self.rows.len(),
            "seconds": (last.at - self.rows[0].at) / 1000,
            "usual_ms": ms(most(500)),
            "99_of_100_within_ms": ms(most(990)),
            "late": self.slow.len(),
            "worst": worst.collect::<Vec<_>>(),
        });
        if left_out > 0 {
            told["other_causes"] = left_out.into();
        }
        if let Some(tick) = about {
            let near = self
                .rows
                .iter()
                .filter(|row| u64::from(row.tick).abs_diff(tick) <= 5);
            told["about"] = near.take(64).map(Row::told).collect();
        }
        if all {
            let passes = self.passes.iter();
            let passes = passes.map(|(name, took)| json!({"pass": name, "ms": took / 1.0e6}));
            told["passes_when_last_timed"] = passes.collect();
            let own = u32::try_from(self.own.as_nanos() / u128::from(self.pictures.max(1)));
            told["keeping_this_takes_us"] = (f64::from(own.unwrap_or(u32::MAX)) / 1000.0).into();
        }
        told
    }
}

impl Row {
    fn told(&self) -> Value {
        json!({
            "tick": self.tick,
            "ms": ms(self.took),
            "game_ms": ms(self.busy),
            "ticks_ms": ms(self.ticks),
            "draw_ms": ms(self.draw),
            "upload_ms": ms(self.stages.upload),
            "encode_ms": ms(self.stages.encode),
            "wait_ms": ms(self.stages.wait),
        })
    }
}

/// A few names in a row, and how many more there are.
fn list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut known: Vec<&str> = Vec::new();
    for name in names {
        if !known.contains(&name) {
            known.push(name);
        }
    }
    let more = known.len().saturating_sub(3);
    let shown: Vec<_> = known
        .iter()
        .take(3)
        .map(|name| format!("`{name}`"))
        .collect();
    let shown = shown.join(", ");
    if more > 0 {
        format!("{shown} and {more} more")
    } else {
        shown
    }
}

/// Something that a picture could have waited for.
struct Cause {
    /// How much of that is more than a usual picture has of it.
    over: u32,
    /// The same for every picture that waited for the same thing.
    kind: String,
    why: String,
}

struct Causes(Vec<Cause>);

impl Causes {
    /// This took so long, and usually takes so long.
    fn add(&mut self, kind: &str, [took, usual]: [u32; 2], why: impl FnOnce(f64) -> String) {
        let over = took.saturating_sub(usual);
        if over > 0 {
            self.0.push(Cause {
                over,
                kind: kind.to_owned(),
                why: why(ms(took)),
            });
        }
    }
}

impl Slow {
    fn took(&self, work: Work) -> u32 {
        let of = self.notes.iter().filter(|note| note.work == work);
        micros(of.map(|note| note.took).sum())
    }

    /// What was done of this kind, that which took longest first.
    fn names(&self, work: Work) -> String {
        let mut of: Vec<_> = self.notes.iter().filter(|note| note.work == work).collect();
        of.sort_by_key(|note| std::cmp::Reverse(note.took));
        // A name that took next to nothing beside the longest would only distract.
        let longest = of.first().map_or(Duration::ZERO, |note| note.took);
        of.retain(|note| note.took * 8 >= longest);
        list(of.iter().map(|note| &*note.name))
    }

    /// What could have held it up, that which took most more than usual first.
    fn causes(&self, usual: &Row, passes: &[(String, f64)]) -> Vec<Cause> {
        let row = &self.row;
        let mut causes = Causes(Vec::new());
        let mut ruled = 0;
        for (name, ran) in &self.rules {
            let took = u32::try_from(ran.nanos / 1000).unwrap_or(u32::MAX);
            ruled += took;
            let runs = match ran.runs {
                0 | 1 => String::new(),
                runs => format!(" in {runs} runs"),
            };
            let born = match ran.spawned {
                0..CROWD => String::new(),
                spawned => format!(" and spawned {spawned} entities"),
            };
            causes.add(name, [took, 0], |ms| {
                format!("the rule `{name}` took {ms} ms{runs}{born}")
            });
        }
        let mut framed = 0;
        for note in self.notes.iter().filter(|note| note.work == Work::Frame) {
            let took = micros(note.took);
            framed += took;
            let name = &note.name;
            causes.add(name, [took, 0], |ms| {
                format!("the frame function `{name}` took {ms} ms")
            });
        }
        let [loaded, asked, built] =
            [Work::Load, Work::Tool, Work::Shader].map(|work| self.took(work));
        for (work, took, doing) in [
            (Work::Load, loaded, "making ready"),
            (Work::Tool, asked, "a tool had the game"),
        ] {
            let names = self.names(work);
            let which = if work == Work::Tool { ", which" } else { "" };
            causes.add(&names, [took, 0], |ms| {
                format!("{doing} {names}{which} took {ms} ms")
            });
        }

        let crowd = self.crowd.as_deref().unwrap_or_default();
        let mut told = ruled + framed + loaded + asked + built + row.stages.wait;
        let mut rest = |of: u32, less: u32, usual: u32, doing: &str| {
            let took = of.saturating_sub(less);
            told += took;
            causes.add(&format!("{crowd}{doing}"), [took, usual], |ms| {
                format!("{crowd}{doing} took {ms} ms")
            });
        };
        // What a rule asks for of the level is made ready after it.
        let drawn = loaded.saturating_sub(self.loads);
        let doing = "putting the tick's changes into the world";
        rest(row.ticks, ruled + self.loads, 0, doing);
        let doing = "gathering what the picture shows";
        rest(row.draw, framed + drawn, usual.draw, doing);
        let doing = "sending the picture's rows to the graphics chip";
        let sends = usual.stages.upload.saturating_sub(usual.draw);
        rest(row.stages.upload, row.draw + built, sends, doing);
        rest(row.stages.encode, built, usual.stages.encode, RECORDS);
        let other = row.busy.saturating_sub(told);
        let doing = "the engine's other work on the picture";
        causes.add(doing, [other, 0], |ms| {
            format!("{crowd}{doing} took {ms} ms")
        });

        let slowest = passes.iter().take(3);
        let slowest = slowest.map(|(name, took)| format!("`{name}` {:.1} ms", took / 1.0e6));
        let slowest: Vec<_> = slowest.collect();
        let slowest = match slowest.join(", ") {
            none if none.is_empty() => none,
            some => format!(". Its longest passes, when last timed: {some}"),
        };
        let wait = [row.stages.wait, usual.stages.wait];
        causes.add("waiting", wait, |ms| {
            format!("the graphics chip or the display was behind, and the game waited {ms} ms for it{slowest}")
        });
        // What the picture stood beyond the game's own work and the display's pace.
        let idle = row.took.saturating_sub(row.busy.max(told).max(self.usual));
        let of = |note: &&Noted| note.work == Work::Shader;
        let shaders = self.notes.iter().filter(of).count();
        if shaders > 0 {
            // A browser builds them in another program, and the next picture waits for that.
            let were = if shaders == 1 {
                "shader was"
            } else {
                "shaders were"
            };
            let names = self.names(Work::Shader);
            let recorded = row
                .stages
                .encode
                .saturating_sub(built + usual.stages.encode);
            causes.0.retain(|cause| !cause.kind.ends_with(RECORDS));
            causes.add(&names, [(built + recorded).max(idle), 0], |ms| {
                format!("{shaders} {were} built and used for the first time, in {ms} ms: {names}")
            });
        } else {
            let own = ms(row.busy);
            causes.add("idle", [idle, 0], |ms| {
                let why = self.built.as_ref().map_or_else(
                    || format!("something else had the processor or the display{slowest}"),
                    |shaders| format!("shaders that were new just before, {shaders}, may still have been building, or something else had the processor"),
                );
                format!("the game had done its part in {own} ms and was not called again for {ms} ms: {why}")
            });
        }
        causes.0.sort_by_key(|cause| std::cmp::Reverse(cause.over));
        causes.0
    }

    const fn over(&self) -> u32 {
        self.row.took.saturating_sub(self.usual)
    }

    fn told(&self, last: u32, causes: Vec<Cause>) -> Value {
        let over = self.over();
        let told = causes.into_iter();
        let mut causes = told.filter(|cause| cause.over.saturating_mul(4) >= over);
        let why = causes.next();
        let why = why.map_or_else(|| ALL_OVER.to_owned(), |cause| cause.why);
        let also: Vec<_> = causes.map(|cause| cause.why).collect();
        let mut told = json!({
            "tick": self.tick,
            "seconds_ago": f64::from((last - self.row.at) / 100) / 10.0,
            "ms": ms(self.row.took),
            "why": why,
        });
        if !also.is_empty() {
            told["also"] = also.into();
        }
        told
    }
}

#[cfg(test)]
mod tests;
