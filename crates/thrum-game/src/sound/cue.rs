//! A reusable event, and the lifetime of an intermittent emitter.
use super::{
    layer::share,
    voice::{Line, PlayedSound},
};
use crate::{Entity, Spot3d, definition::picture::SoundAsset};
use crate::{Seconds, num};
use std::collections::BTreeMap;

/// A short sound with a name in the game. Say it once with [`crate::Audio::cue`], or
/// ask for it at irregular intervals with [`crate::Audio::scatter`]. Use one name
/// per purpose. Different cues can share the same recordings.
///
/// ```
/// use thrum::prelude::*;
/// const OPEN: SoundCue = SoundCue::new("unlock", SoundAsset::new("sounds/latch"));
/// fn opened(mut audio: Audio) { audio.cue(OPEN); }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use]
pub struct SoundCue {
    name: &'static str,
    source: u64,
    pub(super) first: SoundAsset,
    takes: &'static [SoundAsset],
    volume: f32,
    pitch: Option<[f32; 2]>,
    gap: Seconds,
}

impl SoundCue {
    /// Name a single recording. The name appears in listening reports and `--only cue:name`.
    ///
    /// # Panics
    /// The name is empty.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const FIND: SoundCue = SoundCue::new("found", SoundAsset::new("sounds/chime"));
    /// ```
    pub const fn new(name: &'static str, sound: SoundAsset) -> Self {
        assert!(!name.is_empty(), "a sound cue needs a name");
        Self {
            name,
            source: 0,
            first: sound,
            takes: &[],
            volume: 1.0,
            pitch: None,
            gap: Seconds::ZERO,
        }
    }

    /// Choose a take each time. Avoid the last recording chosen under this name
    /// whenever an alternative exists, even when the list of takes changes.
    ///
    /// # Panics
    /// The name or list is empty.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const WALK: SoundCue = SoundCue::any("steps", &[
    ///     SoundAsset::new("sounds/gravel_a"), SoundAsset::new("sounds/gravel_b")
    /// ]);
    /// ```
    pub const fn any(name: &'static str, takes: &'static [SoundAsset]) -> Self {
        assert!(!takes.is_empty(), "a sound cue needs at least one take");
        Self {
            takes,
            ..Self::new(name, takes[0])
        }
    }

    /// Set a source for separate timers and solos. Zero unless set.
    ///
    /// ```
    /// fn east(bell: thrum::SoundCue) -> thrum::SoundCue { bell.source(2) }
    /// ```
    pub const fn source(mut self, source: u64) -> Self {
        self.source = source;
        self
    }

    /// Set a default level from zero to one. A play may override it.
    ///
    /// ```
    /// fn distant(cue: thrum::SoundCue) -> thrum::SoundCue { cue.volume(0.2) }
    /// ```
    pub const fn volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    /// Vary pitch with each play. Use values from 0.5 to 2.
    ///
    /// ```
    /// fn vary(cue: thrum::SoundCue) -> thrum::SoundCue { cue.pitch_between(0.91, 1.09) }
    /// ```
    pub const fn pitch_between(mut self, low: f32, high: f32) -> Self {
        self.pitch = Some([low, high]);
        self
    }

    /// Leave this much time between requests for the same name and source, even
    /// when different functions ask. Zero allows every request.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const TAP: SoundCue = SoundCue::new("tap", SoundAsset::new("sounds/click"))
    ///     .cooldown(Seconds::lit(0.08));
    /// ```
    pub const fn cooldown(mut self, gap: Seconds) -> Self {
        self.gap = gap;
        self
    }

    pub(super) fn set(self, play: &mut PendingPlay) {
        play.sound.cue = Some((self.name, self.source));
        play.sound.volume = share(self.volume);
        play.takes = Takes::Bank(self.takes);
        play.range = self.pitch;
        play.cooldown = Some((self.source, self.gap));
    }
}

// A long bank repeating every picture must not need a fresh allocation each time.
pub(super) enum Takes {
    Bank(&'static [SoundAsset]),
    Local(smallvec::SmallVec<[SoundAsset; 3]>),
}

impl Takes {
    pub(super) fn sounds(&self) -> &[SoundAsset] {
        match self {
            Self::Bank(sounds) => sounds,
            Self::Local(sounds) => sounds,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Site {
    Named(&'static str),
    Line(std::panic::Location<'static>),
}

/// Until all local screens have spoken, no random take or pitch has been drawn.
pub(super) struct PendingPlay {
    pub(super) cooldown: Option<(u64, Seconds)>,
    pub(super) takes: Takes,
    pub(super) interval: Option<[Seconds; 2]>,
    pub(super) spread: f32,
    pub(super) range: Option<[f32; 2]>,
    pub(super) source: Option<Entity>,
    pub(super) sound: PlayedSound,
    /// Where it is to sound, until the picture that says it knows the place.
    pub(super) spot: Option<Spot3d>,
    /// It says its own muffle.
    pub(super) muffled: bool,
    pub(super) travels: bool,
    pub(super) line: Line,
}

impl PendingPlay {
    pub(super) fn site(&self) -> Site {
        match self.sound.cue {
            Some((name, _)) => Site::Named(name),
            None => Site::Line(*self.line.at),
        }
    }

    pub(super) fn spread(&mut self, seed: &mut u64) {
        if self.spread > 0.0 {
            let distance = self.spread * fraction(seed).sqrt();
            let (z, x) = (std::f32::consts::TAU * fraction(seed)).sin_cos();
            if let Some(at) = &mut self.sound.at {
                *at += crate::vec2(distance * x, distance * z);
            }
            if let Some(at) = &mut self.sound.at3d {
                *at += crate::vec3(distance * x, 0., distance * z);
            }
        }
    }
}

struct Rhythm {
    due: Seconds,
    seed: u64,
    present: bool,
}

impl Rhythm {
    fn wait(&mut self, [min, max]: [Seconds; 2]) -> Seconds {
        min + (max - min) * num(fraction(&mut self.seed))
    }
}

/// A row lasts exactly as long as a continuous request for this name and source.
#[derive(Default)]
pub(super) struct Scatters {
    clock: Seconds,
    series: BTreeMap<(&'static str, u64), Rhythm>,
}

impl Scatters {
    pub(super) fn active(&self) -> bool {
        !self.series.is_empty()
    }

    pub(super) fn begin(&mut self, elapsed: Seconds, rewind: bool) {
        if rewind {
            self.series.clear();
            self.clock = Seconds::ZERO;
        }
        self.clock += elapsed;
        for rhythm in self.series.values_mut() {
            rhythm.present = false;
        }
    }

    pub(super) fn due(&mut self, play: &PendingPlay, held: bool) -> bool {
        let Some(gap) = play.interval else {
            return true;
        };
        let key = play.sound.cue.expect("only cues scatter");
        let rhythm = self.series.entry(key).or_insert_with(|| {
            let id = crate::ids::schema_id(key.0, &[u128::from(key.1)]);
            let mut first = Rhythm {
                due: Seconds::ZERO,
                seed: u64::try_from(id >> 64).expect("high half"),
                present: false,
            };
            first.due = self.clock + first.wait(gap);
            first
        });
        if std::mem::replace(&mut rhythm.present, true)
            || held
            || rhythm.due > self.clock + Seconds::lit(0.000_001)
        {
            return false;
        }
        // Keep sub-frame time so slow displays do not slow the rhythm. Skip a
        // backlog after a stall instead of releasing it in a burst.
        let wait = rhythm.wait(gap);
        rhythm.due += wait;
        if rhythm.due <= self.clock {
            rhythm.due = self.clock + wait;
        }
        true
    }

    pub(super) fn finish(&mut self) {
        self.series.retain(|_, rhythm| rhythm.present);
    }
}

/// SplitMix64 for presentation only. Ambient clocks have their own stream so
/// changing the number of footsteps cannot retime the birds.
pub(super) fn fraction(seed: &mut u64) -> f32 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    #[expect(
        clippy::cast_precision_loss,
        reason = "24 random bits are an exact f32 fraction"
    )]
    let value = (z >> 40) as f32 / (1_u64 << 24) as f32;
    value
}
