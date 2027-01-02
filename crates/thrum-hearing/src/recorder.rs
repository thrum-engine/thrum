//! Keeps what a mix sounded like for a while, and how loud each of its sources was in it.

use std::collections::{BTreeMap, VecDeque};

use crate::{
    RATE,
    report::{Report, Stretch},
    spectrum::{HOP, look},
    track::{Fact, Kind, Missed, Track, is_nothing, names},
};

/// A source that something asked for and that made no sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Soundless {
    /// What is known of it.
    pub fact: Fact,
    /// The second it was asked for, counted like the seconds of a [`Report`].
    pub at: f32,
    /// Seconds from then until now.
    pub since: f32,
}

/// A source that is sounding: its last two hops of samples.
struct Sounding {
    key: u64,
    hops: Box<[[[f32; 2]; HOP]; 2]>,
    /// Whether anything but silence is in the two.
    heard: [bool; 2],
    /// It is what somebody hears by itself.
    alone: bool,
}

/// One sound by itself, as loud as it is in the mix, from the moment somebody asked for it.
struct Alone {
    name: String,
    frames: Vec<[f32; 2]>,
    /// What has come of the frame that is being mixed.
    now: [f32; 2],
}

/// Whether a source is the sound that is asked for by this name, or a layer of the track.
fn is_of(fact: Option<&Fact>, asked: &str) -> bool {
    fact.is_some_and(|fact| fact.matches(asked))
}

/// Keeps the last stretch of a mix, or all of it.
pub struct Recorder {
    /// Hops that are kept. None keeps them all.
    keep: Option<usize>,
    frames: VecDeque<[f32; 2]>,
    /// How high the mix went in each hop before it was limited.
    highest: VecDeque<f32>,
    highest_now: f32,
    /// The hop that `frames` begins with, the hop that is being heard and how far it has come.
    first: u64,
    hop: u64,
    at: usize,
    sounding: Vec<Sounding>,
    /// Where the next source is looked for: they come in the same order every frame.
    next: usize,
    tracks: BTreeMap<u64, Track>,
    missed: VecDeque<(u64, Missed)>,
    alone: Option<Alone>,
}

impl Recorder {
    /// Keeps the last `seconds` of a mix.
    #[must_use]
    pub fn new(seconds: u32) -> Self {
        Self {
            keep: Some((seconds as usize * RATE as usize).div_ceil(HOP) + 1),
            frames: VecDeque::new(),
            highest: VecDeque::new(),
            highest_now: 0.0,
            first: 0,
            hop: 0,
            at: 0,
            sounding: Vec::new(),
            next: 0,
            tracks: BTreeMap::new(),
            missed: VecDeque::new(),
            alone: None,
        }
    }

    /// Hear this sound by itself from now on, or all of the mix again. A track's name is all of its
    /// layers.
    pub fn only(&mut self, name: Option<&str>) {
        self.alone = name.map(|name| Alone {
            name: name.to_owned(),
            frames: Vec::new(),
            now: [0.0; 2],
        });
        for own in &mut self.sounding {
            let fact = self.tracks.get(&own.key).and_then(Track::fact);
            own.alone = name.is_some_and(|name| is_of(fact, name));
        }
    }

    /// Whether a report tells of a sound of this name now.
    #[must_use]
    pub fn tells_of(&self, name: &str) -> bool {
        let alone = self.alone.as_ref();
        alone.is_none_or(|alone| names(name, &alone.name))
    }

    /// Whether a report includes this source, with any cue or layer selection applied.
    #[must_use]
    pub fn includes(&self, fact: &Fact) -> bool {
        self.alone.is_none() || self.is_alone(Some(fact))
    }

    fn is_alone(&self, fact: Option<&Fact>) -> bool {
        let alone = self.alone.as_ref();
        alone.is_some_and(|alone| is_of(fact, &alone.name))
    }

    /// Forget nothing from now on. A minute takes some 25 MB.
    pub const fn keep_all(&mut self) {
        self.keep = None;
    }

    /// Say what the source `key` is, or that it has moved. A loop goes on until [`Self::end`], and
    /// anything else was asked for in this moment.
    pub fn tell(&mut self, key: u64, fact: Fact) {
        let hop = self.hop;
        if self.alone.is_some() {
            let alone = self.is_alone(Some(&fact));
            for own in self.sounding.iter_mut().filter(|own| own.key == key) {
                own.alone = alone;
            }
        }
        self.track(key).tell(hop, fact);
    }

    /// Nothing asks for the source `key` any more.
    pub fn end(&mut self, key: u64) {
        let hop = self.hop;
        if let Some(track) = self.tracks.get_mut(&key) {
            track.end(hop);
        }
    }

    /// The source `key` never came to be: the mix refused it.
    pub fn refuse(&mut self, key: u64) {
        self.tracks.remove(&key);
    }

    /// Say that a sound was played now and not heard.
    pub fn miss(&mut self, missed: Missed) {
        self.missed.push_back((self.hop, missed));
    }

    fn track(&mut self, key: u64) -> &mut Track {
        let first = self.hop;
        self.tracks.entry(key).or_insert_with(|| Track::new(first))
    }

    /// One source's part of the frame that [`Self::whole`] ends.
    pub fn source(&mut self, key: u64, frame: [f32; 2]) {
        if self
            .sounding
            .get(self.next)
            .is_none_or(|own| own.key != key)
        {
            if let Some(found) = self.sounding.iter().position(|own| own.key == key) {
                self.next = found;
            } else {
                if is_nothing(frame) {
                    return;
                }
                self.next = self.sounding.len();
                let fact = self.tracks.get(&key).and_then(Track::fact);
                let alone = self.is_alone(fact);
                self.sounding.push(Sounding {
                    key,
                    hops: Box::new([[[0.0; 2]; HOP]; 2]),
                    heard: [false; 2],
                    alone,
                });
            }
        }
        let own = &mut self.sounding[self.next];
        // A voice that ends can sound twice in a frame: as itself and as what fades out.
        let slot = &mut own.hops[1][self.at];
        *slot = [slot[0] + frame[0], slot[1] + frame[1]];
        own.heard[1] |= !is_nothing(frame);
        if own.alone
            && let Some(alone) = &mut self.alone
        {
            alone.now = [alone.now[0] + frame[0], alone.now[1] + frame[1]];
        }
        self.next += 1;
    }

    /// The whole mix in this frame, before its limiter.
    pub fn whole(&mut self, frame: [f32; 2]) {
        self.next = 0;
        if let Some(alone) = &mut self.alone {
            alone.frames.push(std::mem::take(&mut alone.now));
        }
        let high = frame[0].abs().max(frame[1].abs());
        self.highest_now = self.highest_now.max(high);
        self.at += 1;
        if self.at == HOP {
            self.at = 0;
            self.look();
        }
    }

    /// The frames of the mix as they are heard. Give them after their sources.
    pub fn output(&mut self, frames: &[[f32; 2]]) {
        self.frames.extend(frames);
        let Some(keep) = self.keep else { return };
        while self.frames.len() >= (keep + 1) * HOP {
            self.frames.drain(..HOP);
            self.first += 1;
        }
    }

    /// End a hop: look at every source that sounded in it.
    fn look(&mut self) {
        let hop = self.hop;
        let mut sounding = std::mem::take(&mut self.sounding);
        sounding.retain_mut(|own| {
            if own.heard == [false; 2] {
                return false;
            }
            let [first, second] = &mut *own.hops;
            let heard = look(first, second);
            self.track(own.key).record(hop, heard);
            std::mem::swap(first, second);
            second.fill([0.0; 2]);
            own.heard = [own.heard[1], false];
            true
        });
        self.sounding = sounding;
        self.highest
            .push_back(std::mem::take(&mut self.highest_now));
        self.hop += 1;
        self.forget();
    }

    /// Let go of what is older than the stretch that is kept.
    fn forget(&mut self) {
        if self.keep.is_none_or(|keep| self.highest.len() <= keep) {
            return;
        }
        self.highest.pop_front();
        let first = self.hop - self.highest.len() as u64;
        // The tracks are gone through about twice a second.
        if !self.hop.is_multiple_of(50) {
            return;
        }
        while self.missed.front().is_some_and(|&(hop, _)| hop < first) {
            self.missed.pop_front();
        }
        let sounding = &self.sounding;
        self.tracks.retain(|key, track| {
            track.retain_from(first) || sounding.iter().any(|own| own.key == *key)
        });
    }

    /// Seconds that are kept now.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(RATE)
    }

    /// Seconds heard in all, kept or not.
    #[must_use]
    pub fn heard(&self) -> f64 {
        self.first as f64 * HOP as f64 / f64::from(RATE) + self.seconds()
    }

    /// The frame kept that the last `seconds` begin at, or the first that a sound was alone in.
    fn from(&self, seconds: f64) -> usize {
        let most = self.alone.as_ref().map(|alone| alone.frames.len());
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "at most what is kept"
        )]
        let last = (seconds.max(0.0) * f64::from(RATE)).round() as usize;
        let last = last.min(most.unwrap_or(usize::MAX));
        self.frames.len().saturating_sub(last)
    }

    /// The last `seconds` of the mix, or all that is kept. Of a sound that is heard by itself, they
    /// are that sound's.
    #[must_use]
    pub fn last(&self, seconds: f64) -> Vec<[f32; 2]> {
        let from = self.from(seconds);
        match &self.alone {
            Some(alone) => {
                let count = self.frames.len() - from;
                alone.frames[alone.frames.len() - count..].to_vec()
            }
            None => self.frames.range(from..).copied().collect(),
        }
    }

    /// The sources that were asked for in the last `seconds`, or in all that is kept, and made no
    /// sound in them.
    #[must_use]
    pub fn soundless(&self, seconds: f64) -> Vec<Soundless> {
        let begins = self.first + (self.from(seconds) / HOP) as u64;
        #[expect(clippy::cast_possible_truncation, reason = "seconds of a run")]
        let second = |hop: u64| (hop as f64 * HOP as f64 / f64::from(RATE)) as f32;
        self.tracks
            .values()
            .filter(|track| track.requested_since(begins))
            .filter(|track| {
                !track
                    .within(begins, self.hop)
                    .any(|(_, told)| told.is_heard())
            })
            .filter_map(|track| {
                let fact = track
                    .fact()
                    .cloned()
                    .filter(|fact| fact.kind != Kind::Echo)?;
                self.includes(&fact).then_some(Soundless {
                    fact,
                    at: second(track.begun()),
                    since: second(self.hop - track.begun()),
                })
            })
            .collect()
    }

    /// What was heard in the last `seconds`, or in all that is kept.
    #[must_use]
    pub fn report(&self, seconds: f64) -> Report {
        let from = self.from(seconds);
        let (kept, heard) = (self.seconds(), self.heard());
        #[expect(clippy::cast_possible_truncation, reason = "seconds of a run")]
        let stretch = Stretch {
            from: (heard - kept + from as f64 / f64::from(RATE)) as f32,
            left_out: (seconds.min(heard) - kept).max(0.0) as f32,
            frames: self.last(seconds),
            begins: self.first + (from / HOP) as u64,
            ends: self.hop,
            highest: &self.highest,
            highest_from: self.hop - self.highest.len() as u64,
            only: self.alone.as_ref().map(|one| one.name.as_str()),
            tracks: &self.tracks,
            missed: &self.missed,
        };
        let mut report = crate::report::of(&stretch);
        if let Some(alone) = &self.alone {
            // How it came through is told as the whole mix had it.
            report.missed.retain(|own| own.matches(&alone.name));
            report.limited = None;
            report.left_out = 0.0;
            report.alone = Some(alone.name.clone());
        }
        report
    }
}
