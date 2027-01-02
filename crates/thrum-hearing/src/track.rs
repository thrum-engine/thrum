//! A source's identity and history. The recorder retains the looks and the report reads a range.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::spectrum::{BANDS, Heard};

/// A place as the listener has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Where {
    /// Its place in the world.
    pub place: [f32; 3],
    /// Metres or units to the right of the listener, above and ahead of it.
    pub right: f32,
    /// How far up, which in a flat scene is up the screen.
    pub up: f32,
    /// How far ahead. A flat scene has none.
    pub ahead: Option<f32>,
    /// How far it carries. None carries everywhere.
    pub radius: Option<f32>,
}

impl Where {
    /// How far off it is.
    #[must_use]
    pub fn away(&self) -> f32 {
        self.right.hypot(self.up).hypot(self.ahead.unwrap_or(0.0))
    }

    /// Whether it is too far off to be heard at all.
    #[must_use]
    pub fn is_out_of_range(&self) -> bool {
        self.radius.is_some_and(|radius| self.away() >= radius)
    }
}

/// What kind of sound a source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// It was played once.
    Play,
    /// A thing makes it for as long as it is there.
    Loop,
    /// A layer of the music.
    Music,
    /// What the place gave back of the placed sounds.
    Echo,
}

/// The playing part of a named blend. The source is decimal text so a JSON client keeps all 64 bits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layer {
    /// The name given in the game.
    pub name: String,
    /// Its stable source number.
    pub source: String,
    /// The recording's zero-based index in this blend.
    pub band: usize,
}

/// A short event named independently of its recordings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cue {
    /// The name given in the game.
    pub name: String,
    /// Its stable source number as decimal text, so JSON keeps every bit.
    pub source: String,
}

/// A named group, with an optional source number. The name itself may contain punctuation.
fn selection<'a>(asked: &'a str, prefix: &str) -> Option<(&'a str, Option<&'a str>)> {
    let tail = asked.strip_prefix(prefix)?;
    if let Some(name) = tail.strip_prefix(':') {
        return (!name.is_empty()).then_some((name, None));
    }
    let (source, name) = tail.strip_prefix('[')?.split_once("]:")?;
    let number = source.parse::<u64>().ok()?;
    (!name.is_empty() && source == number.to_string()).then_some((name, Some(source)))
}

impl Layer {
    /// Does this request select a layer by its name in the game?
    #[must_use]
    pub fn is_selection(asked: &str) -> bool {
        selection(asked, "layer").is_some()
    }
}

impl Cue {
    /// Does this request select a cue by its name in the game?
    #[must_use]
    pub fn is_selection(asked: &str) -> bool {
        selection(asked, "cue").is_some()
    }
}

fn selects(asked: &str, asset: &str, layer: Option<&Layer>, cue: Option<&Cue>) -> bool {
    if let Some((name, source)) = selection(asked, "layer") {
        return layer
            .is_some_and(|own| own.name == name && source.is_none_or(|id| id == own.source));
    }
    if let Some((name, source)) = selection(asked, "cue") {
        return cue.is_some_and(|own| own.name == name && source.is_none_or(|id| id == own.source));
    }
    names(asset, asked)
}

/// What is known of a source beside its sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    /// What kind of sound it is.
    pub kind: Kind,
    /// The sound's name in the game's catalog. A layer's has its track's before it: `music/night: calm`.
    pub name: String,
    /// The line of code that played it.
    pub line: Option<String>,
    /// The thing it is on, for a loop, or the nearest to it, for a play at a place.
    pub on: Option<String>,
    /// A named event, if the sound belongs to one.
    pub cue: Option<Cue>,
    /// A named loop, if the sound belongs to one.
    pub layer: Option<Layer>,
    /// Where it is.
    pub at: Option<Where>,
    /// The world's tick when it was played.
    pub tick: Option<u64>,
    /// Its volume as the game said it.
    pub volume: f32,
    /// How much of it a wall takes.
    pub muffle: f32,
    /// The game's pause holds it.
    pub held: bool,
}

impl Fact {
    pub(crate) fn matches(&self, asked: &str) -> bool {
        selects(asked, &self.name, self.layer.as_ref(), self.cue.as_ref())
    }
}

/// A track's name selects all of its musical layers.
pub(crate) fn names(name: &str, asked: &str) -> bool {
    let rest = name.strip_prefix(asked);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(": "))
}

/// A sound that was played and not heard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Missed {
    /// The named event, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<Cue>,
    /// The named loop, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<Layer>,
    /// The sound's name.
    pub name: String,
    /// Why it was not heard.
    pub why: String,
    /// The line of code that played it.
    pub line: Option<String>,
    /// Where it was. Of several, the nearest.
    pub at: Option<Where>,
    /// The second it was last played at.
    #[serde(default)]
    pub last: f32,
    /// How often.
    pub times: u32,
}

impl Missed {
    pub(crate) fn matches(&self, asked: &str) -> bool {
        selects(asked, &self.name, self.layer.as_ref(), self.cue.as_ref())
    }
}

/// One source's levels, look after look.
pub(crate) struct Track {
    fact: Option<Fact>,
    /// The hop it was first told of in, and the last it was asked for in. None goes on.
    begun: u64,
    until: Option<u64>,
    /// The look that `looks` begins with.
    first: u64,
    looks: VecDeque<Told>,
}

/// The levels of one source in one look, small enough to keep minutes of them.
#[derive(Clone, Copy)]
pub struct Told {
    /// Half decibels over -127.5 in each band of each ear, or zero for nothing.
    bands: [[u8; BANDS]; 2],
    /// Each ear's mean square, weighted for loudness.
    pub(crate) loud: [f32; 2],
}

impl Told {
    const NOTHING: Self = Self {
        bands: [[0; BANDS]; 2],
        loud: [0.0; 2],
    };

    fn new(heard: [Heard; 2]) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a level in half decibels fits a byte"
        )]
        let small = |power: f32| {
            let level = 10.0 * power.max(1e-20).log10();
            ((level + 127.5) * 2.0).round().clamp(0.0, 255.0) as u8
        };
        Self {
            bands: heard.map(|ear| ear.bands.map(small)),
            loud: heard.map(|ear| ear.loud),
        }
    }

    /// Whether anything but silence is in it.
    pub(crate) fn is_heard(&self) -> bool {
        !is_nothing(self.loud)
    }

    /// The mean square in each band of an ear.
    pub(crate) fn bands(&self, ear: usize) -> [f32; BANDS] {
        self.bands[ear].map(|small| {
            if small == 0 {
                0.0
            } else {
                10_f32.powf((f32::from(small) / 2.0 - 127.5) / 10.0)
            }
        })
    }
}

impl Track {
    pub(crate) fn new(first: u64) -> Self {
        Self {
            fact: None,
            begun: first,
            until: Some(first),
            first,
            looks: VecDeque::new(),
        }
    }

    pub(crate) fn fact(&self) -> Option<&Fact> {
        self.fact.as_ref()
    }

    pub(crate) fn begun(&self) -> u64 {
        self.begun
    }

    pub(crate) fn tell(&mut self, hop: u64, fact: Fact) {
        self.until = (fact.kind != Kind::Loop).then_some(hop);
        self.fact = Some(fact);
    }

    pub(crate) fn end(&mut self, hop: u64) {
        self.until = Some(hop);
    }

    pub(crate) fn requested_since(&self, first: u64) -> bool {
        self.until.is_none_or(|until| until >= first)
    }

    pub(crate) fn record(&mut self, hop: u64, heard: [Heard; 2]) {
        if self.looks.is_empty() {
            self.first = hop;
        }
        let gap = usize::try_from(hop - self.first).unwrap_or(usize::MAX);
        if self.looks.len() < gap {
            self.looks.resize(gap, Told::NOTHING);
        }
        self.looks.push_back(Told::new(heard));
    }

    /// Keep a track with any remaining looks or requests, even if it is silent.
    pub(crate) fn retain_from(&mut self, first: u64) -> bool {
        while self.first < first && self.looks.pop_front().is_some() {
            self.first += 1;
        }
        !self.looks.is_empty() || self.requested_since(first)
    }

    /// A track's looks that fall in the stretch, each with its place in it.
    pub(crate) fn within(&self, begins: u64, ends: u64) -> impl Iterator<Item = (usize, &Told)> {
        let skipped = begins.saturating_sub(self.first);
        let first = self.first.max(begins);
        self.looks
            .iter()
            .skip(usize::try_from(skipped).unwrap_or(usize::MAX))
            .enumerate()
            .map(move |(nth, told)| (first + nth as u64, told))
            .take_while(move |&(look, _)| look < ends)
            .map(move |(look, told)| (usize::try_from(look - begins).unwrap_or(usize::MAX), told))
    }
}

/// Whether a frame is exactly silent, as a voice is before and after it sounds.
pub(crate) fn is_nothing(frame: [f32; 2]) -> bool {
    frame.iter().all(|own| own.abs() <= 0.0)
}
