//! Sound is presentation: a sound that happens, a sound a thing makes, and music.
//!
//! Frame functions say what should be heard. Each picture the screen turns that into the calls of
//! the `AUDIO` mix: one play for each call of [`crate::Audio::play`], one emitter for each sounding
//! entity, and the music this screen says. Nothing heard changes the world.

use crate::{Entity, Num, Spot3d, Vec2, Vec3, num};
use std::{
    collections::{BTreeMap, HashMap},
    panic::Location,
};

pub(crate) mod argument;
#[cfg(feature = "sound")]
mod batch;
mod envelope;
pub use envelope::SoundEnvelope;
mod layer;
pub use layer::SoundLayer;
mod track;
mod voice;
#[cfg(feature = "sound")]
use batch::Said;
pub use track::{MusicAsset, MusicLayer};
pub use voice::PlayedSound;
use voice::{EntityVoice, Line, LoopSource};
mod acoustics;
#[cfg(feature = "sound")]
mod heard;
#[cfg(feature = "sound")]
pub(crate) mod output;
mod place;
mod rain;
mod unheard;

pub use acoustics::Acoustics;
pub(crate) use acoustics::Place;
#[cfg(feature = "sound")]
pub use heard::{Heard, HeardSound};
pub(crate) use place::Ear;
pub use place::SoundSpot;
pub use unheard::{Unheard, UnheardSound};

pub use crate::definition::picture::SoundAsset;

pub use place::HEARD_WITHIN;

/// The most sounds on their way at once.
const TRAVELLING: usize = 128;

/// The most plays kept for a reader that may never come.
const KEPT: usize = 1024;

/// A sound a thing makes: heard while the entity exists and is enabled.
///
/// ```
/// let hum = thrum::Sound::looping(thrum::SoundAsset::new("sounds/hum")).radius(14.0).volume(0.5);
/// ```
#[derive(crate::Component)]
#[thrum_schema("thrum::Sound", "sound")]
pub struct Sound {
    pub(crate) asset: SoundAsset,
    pub(crate) volume: Num,
    pub(crate) pitch: Num,
    pub(crate) radius: Option<Num>,
    pub(crate) placed: bool,
}

impl Sound {
    /// Loop a sound for as long as its entity exists.
    ///
    /// ```
    /// let _hum = thrum::Sound::looping(thrum::SoundAsset::new("sounds/hum"));
    /// ```
    pub const fn looping(asset: SoundAsset) -> Self {
        Self {
            asset,
            volume: Num::ONE,
            pitch: Num::ONE,
            radius: None,
            placed: true,
        }
    }

    /// The distance at which the sound falls silent, in world units. `f32::INFINITY` keeps its
    /// level at any distance.
    ///
    /// ```
    /// let _near = thrum::Sound::looping(thrum::SoundAsset::new("sounds/hum")).radius(14);
    /// ```
    #[must_use]
    pub fn radius(mut self, radius: impl Into<Num>) -> Self {
        // The world keeps finite numbers only.
        self.radius = Some(num(radius.into().float().min(f32::MAX)));
        self
    }

    /// The sound's volume from 0 to 1.
    ///
    /// ```
    /// let _soft = thrum::Sound::looping(thrum::SoundAsset::new("sounds/hum")).volume(0.3);
    /// ```
    #[must_use]
    pub fn volume(mut self, volume: impl Into<Num>) -> Self {
        self.volume = volume.into();
        self
    }

    /// The sound's speed from 0.5 to 2, which also sets its pitch.
    ///
    /// ```
    /// let _low = thrum::Sound::looping(thrum::SoundAsset::new("sounds/hum")).pitch(0.8);
    /// ```
    #[must_use]
    pub fn pitch(mut self, pitch: impl Into<Num>) -> Self {
        self.pitch = pitch.into();
        self
    }

    /// Hear the sound as it is, wherever its entity stands.
    ///
    /// ```
    /// let _ui = thrum::Sound::looping(thrum::SoundAsset::new("sounds/hum")).everywhere();
    /// ```
    #[must_use]
    pub const fn everywhere(mut self) -> Self {
        self.placed = false;
        self
    }

    /// The sound this entity makes.
    ///
    /// ```
    /// let hum = thrum::SoundAsset::new("sounds/hum");
    /// assert_eq!(thrum::Sound::looping(hum).asset(), hum);
    /// ```
    pub const fn asset(&self) -> SoundAsset {
        self.asset
    }
}

/// The music this screen says should be playing, a screen value: take it as `Screen<Music>`.
///
/// ```
/// const NIGHT: thrum::MusicAsset = thrum::MusicAsset::new("music/night", &["calm", "hunt"]);
/// fn score(mut music: thrum::Screen<thrum::Music>) {
///     music.track = NIGHT;
///     music.layer(thrum::MusicLayer::new("music/night", 1), 0.5);
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Music {
    /// The track that should be playing. A change cross-fades, and the same track again does nothing.
    ///
    /// ```
    /// fn read(value: thrum::Screen<thrum::Music>) -> thrum::MusicAsset { value.track }
    /// ```
    pub track: MusicAsset,
    /// Seconds a change of track or of a layer's volume takes.
    ///
    /// ```
    /// fn read(value: thrum::Screen<thrum::Music>) -> f32 { value.fade }
    /// ```
    pub fade: f32,
    layers: Vec<(u128, [f32; 4])>,
}

impl Default for Music {
    fn default() -> Self {
        Self {
            track: MusicAsset::SILENCE,
            fade: 1.0,
            layers: Vec::new(),
        }
    }
}

impl Music {
    /// Say one layer's volume, from 0 to 1. It stays until said again, and every layer of a
    /// track starts at 1. Saying the volume it is moving to changes nothing.
    ///
    /// ```
    /// fn calm(mut music: thrum::Screen<thrum::Music>) {
    ///     music.layer(thrum::MusicLayer::new("music/night", 1), 0.0);
    /// }
    /// ```
    pub fn layer(&mut self, layer: MusicLayer, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let index = usize::from(layer.index).min(3);
        if let Some((_, gains)) = self
            .layers
            .iter_mut()
            .find(|(track, _)| *track == layer.track)
        {
            gains[index] = volume;
        } else {
            let mut gains = [1.0; 4];
            gains[index] = volume;
            self.layers.push((layer.track, gains));
        }
    }

    /// The volume last said for a layer, or 1 when none was said.
    ///
    /// ```
    /// let music = thrum::Music::default();
    /// assert_eq!(music.layer_volume(thrum::MusicLayer::new("music/night", 0)), 1.0);
    /// ```
    pub fn layer_volume(&self, layer: MusicLayer) -> f32 {
        self.gains(layer.track)[usize::from(layer.index).min(3)]
    }

    fn gains(&self, track: u128) -> [f32; 4] {
        self.layers
            .iter()
            .find(|(said, _)| *said == track)
            .map_or([1.0; 4], |(_, gains)| *gains)
    }
}

/// This machine's volumes, a local setting the SDK registers for every game with sound.
/// An options menu changes it through `Screen<Mix>`, and it is on the panel.
///
/// ```
/// fn louder(mut mix: thrum::Screen<thrum::Mix>) { mix.music = 1.0; }
/// ```
#[derive(crate::Settings)]
pub struct Mix {
    /// Every sound and the music.
    ///
    /// ```
    /// fn read(value: thrum::Screen<thrum::Mix>) -> f32 { value.master }
    /// ```
    #[slider(0.0..=1.0, default = 1.0, label = "Master volume")]
    pub master: f32,
    /// The music.
    ///
    /// ```
    /// fn read(value: thrum::Screen<thrum::Mix>) -> f32 { value.music }
    /// ```
    #[slider(0.0..=1.0, default = 0.8, label = "Music volume")]
    pub music: f32,
    /// Every sound that is not music.
    ///
    /// ```
    /// fn read(value: thrum::Screen<thrum::Mix>) -> f32 { value.effects }
    /// ```
    #[slider(0.0..=1.0, default = 1.0, label = "Effects volume")]
    pub effects: f32,
}

/// A screen value whose presence says that the game makes sound.
#[derive(Default)]
pub(crate) struct UsesSound;

/// Until all local screens have spoken, no random take or pitch has been drawn.
struct PendingPlay {
    cooldown: Option<(u64, crate::Seconds)>,
    takes: smallvec::SmallVec<[SoundAsset; 3]>,
    range: Option<[f32; 2]>,
    source: Option<Entity>,
    sound: PlayedSound,
    /// Where it is to sound, until the picture that says it knows the place.
    spot: Option<Spot3d>,
    /// It says its own muffle.
    muffled: bool,
    travels: bool,
    line: Line,
}

#[derive(Clone, Copy)]
struct Queued {
    cooling: bool,
    sound: PlayedSound,
    muffled: bool,
    travels: bool,
    line: Line,
}

#[derive(Hash, Eq, PartialEq)]
enum Origin {
    Entity(Entity),
    Cell([u32; 3]),
}

impl PendingPlay {
    fn origin(&self) -> Option<Origin> {
        if let Some(entity) = self.source {
            return Some(Origin::Entity(entity));
        }
        // One centimetre per cell. Collapse both signs of rounded zero.
        let cell = |n: f32| ((n * 100.0).round() + 0.0).to_bits();
        self.sound.place().map(|at| Origin::Cell(at.map(cell)))
    }

    fn commit(self, cooling: bool) -> Queued {
        let Self {
            sound,
            muffled,
            travels,
            line,
            source: _,
            cooldown: _,
            spot: _,
            range: _,
            takes: _,
        } = self;
        Queued {
            cooling,
            sound,
            muffled,
            travels,
            line,
        }
    }
}

#[derive(Hash, Eq, PartialEq)]
struct WorldPlay {
    function: &'static str,
    site: Location<'static>,
    sounds: smallvec::SmallVec<[u128; 3]>,
    origin: Origin,
    source: u64,
}

/// A single stream of choices and a single occurrence counter for a whole
/// picture. The primary speaker keeps it across handoffs to another device.
#[derive(Default)]
pub(crate) struct AudioDirector {
    counts: HashMap<WorldPlay, [usize; 4]>,
    now: crate::Seconds,
    ready: BTreeMap<(Location<'static>, u64), crate::Seconds>,
    takes: HashMap<Location<'static>, usize>,
    seed: u64,
}

impl AudioDirector {
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn has_pending_travelling<'a>(
        mut speakers: impl Iterator<Item = std::cell::Ref<'a, Speaker>>,
    ) -> bool {
        speakers.any(|speaker| !speaker.travelling.is_empty())
    }

    fn begin(&mut self, now: crate::Seconds) {
        self.counts.clear();
        if now < self.now {
            self.ready.clear();
        }
        self.now = now;
        // Frame deltas arrive as f32. For example, 40 ms plus 60 ms can land two
        // nanoseconds early. Allow one microsecond, well below a single 48 kHz sample.
        let boundary = now + crate::Seconds::lit(0.000_001);
        self.ready.retain(|_, until| *until > boundary);
    }

    fn cooling(&mut self, play: &PendingPlay) -> bool {
        let Some((source, gap)) = play.cooldown else {
            return false;
        };
        if gap == crate::Seconds::ZERO {
            return false;
        }
        // One gate for all the takes. Ignore repeats before drawing any random numbers.
        let key = (*play.line.at, source);
        let std::collections::btree_map::Entry::Vacant(slot) = self.ready.entry(key) else {
            return true;
        };
        slot.insert(self.now + gap);
        false
    }

    fn accepts(&mut self, play: &PendingPlay, seat: usize) -> bool {
        let Some(origin) = play.origin() else {
            return true;
        };
        let sounds = if play.takes.is_empty() {
            smallvec::smallvec![play.sound.sound.id]
        } else {
            play.takes.iter().map(|s| s.id).collect()
        };
        let key = WorldPlay {
            function: play.line.function,
            site: *play.line.at,
            sounds,
            origin,
            // Separate contacts at one point can belong to different players.
            source: play.cooldown.map_or(0, |(source, _)| source),
        };
        let row = self.counts.entry(key).or_default();
        row[seat] += 1;
        row[..seat].iter().all(|&past| past < row[seat])
    }

    fn gather(
        &mut self,
        seat: usize,
        many: bool,
        pending: &mut Vec<PendingPlay>,
        out: &mut Vec<Queued>,
    ) {
        for mut play in pending.drain(..) {
            if many && !self.accepts(&play, seat) {
                continue;
            }
            if self.cooling(&play) {
                out.push(play.commit(true));
                continue;
            }
            if !play.takes.is_empty() {
                let take = self.next_take(play.line.at, play.takes.len());
                play.sound.sound = play.takes[take];
            }
            if let Some([low, high]) = play.range {
                play.sound.pitch = low + (high - low) * self.next_fraction();
            }
            out.push(play.commit(false));
        }
    }

    fn next_fraction(&mut self) -> f32 {
        // A screen's own variation: SplitMix64, never the world's random.
        self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        #[expect(
            clippy::cast_precision_loss,
            reason = "24 random bits are an exact f32 fraction"
        )]
        let fraction = (z >> 40) as f32 / (1_u64 << 24) as f32;
        fraction
    }
    /// One of `count` takes for a line of code, and not the one it gave last.
    fn next_take(&mut self, line: &'static Location<'static>, count: usize) -> usize {
        let last = self.takes.get(line).copied().filter(|&last| last < count);
        let choices = count - usize::from(last.is_some() && count > 1);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            clippy::cast_sign_loss,
            reason = "a fraction of a short list"
        )]
        let mut take = ((self.next_fraction() * choices as f32) as usize).min(choices - 1);
        if count > 1 && last.is_some_and(|last| take >= last) {
            take += 1;
        }
        self.takes.insert(*line, take);
        take
    }
}

/// An entity's sound as a test screen hears it now.
///
/// ```
/// fn loud(sound: &thrum::SoundingEntity) -> bool { sound.volume > 0.5 }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SoundingEntity {
    /// The entity making the sound.
    ///
    /// ```
    /// fn read(value: &thrum::SoundingEntity) -> thrum::Entity { value.entity }
    /// ```
    pub entity: Entity,
    /// The sound it makes.
    ///
    /// ```
    /// fn read(value: &thrum::SoundingEntity) -> thrum::SoundAsset { value.sound }
    /// ```
    pub sound: SoundAsset,
    /// Where it is heard from in a 2D scene, or `None` when it is heard everywhere.
    ///
    /// ```
    /// fn read(value: &thrum::SoundingEntity) -> Option<thrum::Vec2> { value.at }
    /// ```
    pub at: Option<Vec2>,
    /// Where it is heard from in a 3D scene, or `None` when it is heard everywhere.
    ///
    /// ```
    /// fn read(value: &thrum::SoundingEntity) -> Option<thrum::Vec3> { value.at3d }
    /// ```
    pub at3d: Option<Vec3>,
    /// How much of it something solid takes, from 0 for none to 1 for a wall.
    ///
    /// ```
    /// fn behind_a_wall(value: &thrum::SoundingEntity) -> bool { value.muffle > 0.5 }
    /// ```
    pub muffle: f32,
    /// The volume heard on this screen, after `Shown<Sound>`.
    ///
    /// ```
    /// fn read(value: &thrum::SoundingEntity) -> f32 { value.volume }
    /// ```
    pub volume: f32,
    /// The pitch heard on this screen, after `Shown<Sound>`.
    ///
    /// ```
    /// fn read(value: &thrum::SoundingEntity) -> f32 { value.pitch }
    /// ```
    pub pitch: f32,
    /// Whether the world's pause holds it.
    ///
    /// ```
    /// fn read(value: &thrum::SoundingEntity) -> bool { value.held }
    /// ```
    pub held: bool,
}

/// The music a test screen says, with each layer's volume.
///
/// ```
/// fn silent(music: &thrum::PlayingMusic) -> bool { music.track == thrum::MusicAsset::SILENCE }
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PlayingMusic {
    /// The track said, or silence.
    ///
    /// ```
    /// fn read(value: &thrum::PlayingMusic) -> thrum::MusicAsset { value.track }
    /// ```
    pub track: MusicAsset,
    /// The volume said for each layer, in the order of the track's list.
    ///
    /// ```
    /// fn read(value: &thrum::PlayingMusic) -> Vec<f32> { value.layers.clone() }
    /// ```
    pub layers: Vec<f32>,
}

#[derive(Clone, Copy, Default)]
struct ShownSettings {
    clip: Option<SoundAsset>,
    at: Option<place::Spot>,
    volume: Option<f32>,
    pitch: Option<f32>,
    muffle: Option<f32>,
}

/// What a picture's sounds are heard with.
#[derive(Clone, Copy)]
pub(crate) struct Surroundings<'a> {
    pub(crate) places: &'a [Place<'a>],
    #[cfg_attr(
        all(thrum_play, not(feature = "sound")),
        expect(dead_code, reason = "only a sound output sets its volumes")
    )]
    pub(crate) volumes: [f32; 3],
    /// The screen's clock, and how far it came since the last picture.
    pub(crate) seconds: f64,
    pub(crate) dt: f32,
    /// A window or page shows the game, so its sound has somewhere to go.
    pub(crate) hosted: bool,
}

impl<'a> Surroundings<'a> {
    fn nearest(self, at: [f32; 3]) -> Place<'a> {
        *self
            .places
            .iter()
            .min_by(|a, b| a.ear.distance(at).total_cmp(&b.ear.distance(at)))
            .expect("primary listener")
    }
}

/// Overrides touched by a callback need an undo entry. A failed
/// callback simply removes its uncommitted plays from the queue.
#[derive(Default)]
struct SoundDraft {
    listener: Option<place::Listener>,
    layers: usize,
    start: usize,
    shown: Vec<(Entity, Option<ShownSettings>)>,
}

/// One screen's sound: what frame functions said this picture and what was heard before.
#[derive(Default)]
pub(crate) struct Speaker {
    listener: Option<place::Listener>,
    pending: Vec<PendingPlay>,
    director: Option<Box<AudioDirector>>,
    queued: Vec<Queued>,
    draft: SoundDraft,
    shown: HashMap<Entity, ShownSettings>,
    said: Vec<(u64, PlayedSound, Line)>,
    /// The frame function that is running.
    pub(crate) speaking: &'static str,
    /// The plays not yet read, without those that turned out not to be heard.
    played: Vec<(u64, PlayedSound)>,
    unheard: Vec<UnheardSound>,
    /// The plays the mix has not answered.
    #[cfg(feature = "sound")]
    unanswered: BTreeMap<u64, SoundAsset>,
    pub(crate) tally: unheard::Tally,
    /// Lines about sounds that did not play, for the screen to say.
    notices: Vec<String>,
    /// Sounds on their way, with the screen's second they arrive in.
    travelling: Vec<(f64, Queued)>,
    walls: acoustics::Walls,
    rain: rain::RainMix,
    layers: Vec<layer::Request>,
    entities: BTreeMap<LoopSource, EntityVoice>,
    /// The entities' places are in a 3D scene.
    deep: bool,
    /// The picture is of a tick that a tool stepped in a game it holds, whose sounds go on for it.
    pub(crate) stepped: bool,
    music: Option<PlayingMusic>,
    next_event: u64,
    #[cfg(feature = "sound")]
    pub(crate) output: Option<output::Output>,
    /// Who hears this screen, for an output that a later change of the game brings.
    #[cfg(all(
        feature = "sound",
        thrum_play,
        any(target_os = "macos", target_os = "ios")
    ))]
    pub(crate) hearer: output::Hearer,
}

impl Speaker {
    pub(crate) fn ear(&self, camera: Ear) -> Ear {
        match self.listener {
            Some(place::Listener { at, right }) => Ear {
                at,
                right,
                ..camera
            },
            None => camera,
        }
    }

    pub(crate) fn begin_requests(&mut self) {
        self.draft.listener = self.listener;
        self.draft.layers = self.layers.len();
        self.draft.start = self.pending.len();
        self.draft.shown.clear();
    }

    fn override_for(&mut self, entity: Entity) -> &mut ShownSettings {
        self.draft
            .shown
            .push((entity, self.shown.get(&entity).copied()));
        self.shown.entry(entity).or_default()
    }

    pub(crate) fn reject_requests(&mut self) {
        self.listener = self.draft.listener;
        self.layers.truncate(self.draft.layers);
        self.pending.truncate(self.draft.start);
        for (entity, before) in self.draft.shown.drain(..).rev() {
            if let Some(value) = before {
                self.shown.insert(entity, value);
            } else {
                self.shown.remove(&entity);
            }
        }
    }

    /// The entities whose sound a frame function changed in this picture.
    pub(crate) fn dressed(&self) -> impl Iterator<Item = Entity> + '_ {
        self.shown.keys().copied()
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        self.walls.renumber(renumbered);
        #[cfg(feature = "sound")]
        if let Some(output) = &mut self.output {
            output.renumber(renumbered);
        }
    }

    /// Start a picture: what was shown for the last one is forgotten.
    pub(crate) fn begin(&mut self) {
        self.listener = None;
        self.layers.clear();
        self.pending.clear();
        self.queued.clear();
        self.shown.clear();
    }

    /// How many sounds the frame functions of this picture have played so far.
    #[cfg(feature = "sound")]
    pub(crate) const fn plays(&self) -> usize {
        self.pending.len()
    }

    /// Whether what a player would have heard is kept, for somebody to listen to.
    #[cfg(feature = "sound")]
    pub(crate) fn is_kept(&mut self) -> bool {
        self.output.as_mut().is_some_and(output::Output::keeps)
    }

    /// What a player would have heard in the last seconds, if it is kept.
    #[cfg(feature = "sound")]
    pub(crate) fn listen(
        &mut self,
        seconds: f64,
    ) -> Option<(Vec<[f32; 2]>, thrum_hearing::Report)> {
        let coming = self
            .travelling
            .iter()
            .map(|(_, own)| (&own.sound, &own.line));
        self.output.as_mut()?.listen(seconds, coming)
    }

    /// Take over the mix of the game this one replaces, and what it said and counted.
    #[cfg(all(
        feature = "sound",
        thrum_play,
        feature = "dev",
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(crate) fn carry_on(&mut self, from: &mut Self) {
        self.output = from.output.take();
        #[cfg(not(target_arch = "wasm32"))]
        self.hearer.clone_from(&from.hearer);
        self.unanswered = std::mem::take(&mut from.unanswered);
        self.tally = std::mem::take(&mut from.tally);
        self.next_event = from.next_event;
        self.director = from.director.take();
        self.rain = std::mem::take(&mut from.rain);
    }

    /// Hear the rest of the run through another mix, which knows no sound yet.
    #[cfg(feature = "sound")]
    pub(crate) fn hear_through(&mut self, output: output::Output) {
        self.output = Some(output);
        self.rain = rain::RainMix::default();
    }

    /// The scene ended, or the game went back: what was on its way does not arrive.
    pub(crate) fn drop_travelling(&mut self) {
        self.travelling.clear();
    }

    /// The sounds started since the last read.
    pub(crate) fn take_played(&mut self) -> Vec<PlayedSound> {
        self.settle();
        let played = std::mem::take(&mut self.played);
        played.into_iter().map(|(_, play)| play).collect()
    }

    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn played(&self) -> impl Iterator<Item = &PlayedSound> {
        self.played.iter().map(|(_, play)| play)
    }

    /// The sounds that did not play since the last read.
    pub(crate) fn take_unheard(&mut self) -> Vec<UnheardSound> {
        self.settle();
        std::mem::take(&mut self.unheard)
    }

    /// The lines to say about sounds that did not play, each once.
    pub(crate) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// A play that never reached the mix.
    fn missed(&mut self, play: &Queued, why: Unheard) {
        #[cfg(feature = "sound")]
        if let Some(output) = &mut self.output {
            output.miss(&play.sound, &play.line, why);
        }
        self.not_heard(play.sound.sound, why);
    }

    fn not_heard(&mut self, sound: SoundAsset, why: Unheard) {
        self.say(sound, |tally, name| tally.unheard(sound, why, name));
        self.unheard.push(UnheardSound { sound, why });
    }

    /// Says a line about a sound, if the tally has one, with the sound's name.
    fn say(
        &mut self,
        sound: SoundAsset,
        line: impl FnOnce(&mut unheard::Tally, &dyn Fn() -> String) -> Option<String>,
    ) {
        #[cfg(feature = "sound")]
        let known = self
            .output
            .as_ref()
            .and_then(|output| output.name(sound.id));
        #[cfg(not(feature = "sound"))]
        let known: Option<&str> = None;
        // A sound read back from the world has only its identity.
        let name = || known.map_or_else(|| format!("{sound:?}"), str::to_owned);
        self.notices.extend(line(&mut self.tally, &name));
    }

    /// Hear from the mix which plays started, and take back the ones that did not.
    #[cfg_attr(
        not(feature = "sound"),
        expect(clippy::unused_self, reason = "there is no mix to hear from")
    )]
    pub(crate) fn settle(&mut self) {
        #[cfg(feature = "sound")]
        {
            let Some(output) = &mut self.output else {
                return;
            };
            for (event, why) in output.answers() {
                let Some(sound) = self.unanswered.remove(&event) else {
                    continue;
                };
                if let Some(why) = why {
                    self.played.retain(|&(played, _)| played != event);
                    self.not_heard(sound, why);
                } else {
                    self.tally.started += 1;
                }
            }
            if let Some(output) = &mut self.output {
                self.notices.append(&mut output.notices);
            }
        }
    }

    pub(crate) fn sounding(&self) -> Vec<SoundingEntity> {
        self.entities
            .iter()
            .filter_map(|(&key, voice)| {
                let LoopSource::Entity(entity) = key else {
                    return None;
                };
                Some(SoundingEntity {
                    entity,
                    sound: voice.sound,
                    at: voice
                        .place
                        .filter(|_| !self.deep)
                        .map(|([x, y, _], _)| Vec2 {
                            x: Num::from(x),
                            y: Num::from(y),
                        }),
                    at3d: voice
                        .place
                        .filter(|_| self.deep)
                        .map(|([x, y, z], _)| crate::vec3(x, y, z)),
                    muffle: voice.muffle,
                    volume: voice.volume,
                    pitch: voice.pitch,
                    held: voice.held,
                })
            })
            .collect()
    }

    pub(crate) fn music(&self) -> PlayingMusic {
        self.music.clone().unwrap_or(PlayingMusic {
            track: MusicAsset::SILENCE,
            layers: Vec::new(),
        })
    }

    /// Let no wall of the level muffle the loops of these entities in this picture.
    pub(crate) fn in_hand(&mut self, entities: impl Iterator<Item = Entity>) {
        for entity in entities {
            self.shown
                .entry(entity)
                .or_default()
                .muffle
                .get_or_insert(0.0);
        }
    }

    /// Find the places of the sounds that this picture says on a [`Spot3d`]. `find` gives one and
    /// whether the player holds it: no wall is nearer than the hand.
    pub(crate) fn find_spots(&mut self, find: &dyn Fn(Spot3d) -> Option<([f32; 3], bool)>) {
        for shown in self.shown.values_mut() {
            place::resolve(&mut shown.at, &mut shown.muffle, find);
        }
        for request in &mut self.layers {
            request.resolve(find);
        }
        let mut queued = std::mem::take(&mut self.pending);
        queued.retain_mut(|play| {
            let Some(spot) = play.spot.take() else {
                return true;
            };
            let Some(([x, y, z], held)) = find(spot) else {
                self.missed(
                    &Queued {
                        cooling: false,
                        sound: play.sound,
                        muffled: play.muffled,
                        travels: play.travels,
                        line: play.line,
                    },
                    Unheard::Nowhere,
                );
                return false;
            };
            if let crate::frame::spot::Spot::On(entity, _) = spot.0 {
                play.source = Some(entity);
            }
            play.sound.at3d = Some(crate::vec3(x, y, z));
            play.muffled |= held;
            true
        });
        self.pending = queued;
    }

    pub(crate) fn direct<'a>(
        &mut self,
        now: f64,
        others: impl ExactSizeIterator<Item = &'a mut Self>,
    ) {
        let many = others.len() != 0;
        if !many && self.pending.is_empty() {
            return;
        }
        let director = self.director.get_or_insert_default();
        director.begin(crate::seconds(now));
        director.gather(0, many, &mut self.pending, &mut self.queued);
        for (index, other) in others.enumerate() {
            for request in &mut other.layers {
                request.seat = index + 1;
            }
            self.layers.append(&mut other.layers);
            director.gather(index + 1, many, &mut other.pending, &mut self.queued);
        }
    }

    /// End a picture: gather what frame functions said and hand it to the output. `place` says where
    /// the picture has an entity, for a sound to be heard there.
    pub(crate) fn finish(
        &mut self,
        world: &crate::runtime::PublishedContext,
        page: &thrum_core::sim::PublicationPage,
        place: &dyn Fn(thrum_core::Handle, Entity) -> Option<[f32; 3]>,
        music: &Music,
        around: Surroundings<'_>,
    ) {
        self.settle();
        self.deep = around.places[0].level.is_some();
        self.walls.begin();
        self.gather_entities(world, page, place);
        #[cfg(not(thrum_flat))]
        let shown = &self.shown;
        #[cfg(not(thrum_flat))]
        self.walls.loops(
            around.places,
            around.dt,
            &mut self.entities,
            |entity| match entity {
                LoopSource::Entity(id) => shown.get(&id).is_some_and(|over| over.muffle.is_some()),
                LoopSource::Layer(name, source, _) => layer::overridden(&self.layers, name, source),
                #[cfg(feature = "sound")]
                LoopSource::Ambient { .. } => true,
            },
        );
        let weather = world.resource::<crate::Weather>();
        #[cfg(not(thrum_flat))]
        let held = crate::runtime::PublishedContext::paused(world) && !self.stepped;
        #[cfg(not(thrum_flat))]
        self.rain.hear(around.places, weather, held, around.dt);
        let mut said = std::mem::take(&mut self.said);
        said.clear();
        #[cfg(feature = "sound")]
        self.find_nearest(page, place);
        self.gather_plays(around, &mut said);
        let gains = music.gains(music.track.id);
        let count = music.track.layers.len().max(1);
        self.music = Some(PlayingMusic {
            track: music.track,
            layers: if music.track.is_silence() {
                Vec::new()
            } else {
                gains[..count.min(4)].to_vec()
            },
        });
        #[cfg(feature = "sound")]
        if let Some(output) = &mut self.output {
            self.unanswered
                .extend(said.iter().map(|&(event, play, _)| (event, play.sound)));
            // The engine's own sound of rain is computed while the weather turns to it.
            if self.deep
                && weather.is_some_and(crate::Weather::may_rain)
                && let Some(product) = self.rain.more()
            {
                output.give(vec![product]);
            }
            let loops = &mut self.entities;
            for (source, voice) in self.rain.voices() {
                if output.has(voice.sound) {
                    loops.insert(source, voice);
                }
            }
            let listeners: smallvec::SmallVec<[_; 4]> = around
                .places
                .iter()
                .map(|place| {
                    #[cfg(not(thrum_flat))]
                    let echo = place
                        .level
                        .and_then(|(_, acoustics)| acoustics.gives_back());
                    #[cfg(thrum_flat)]
                    let echo = None;
                    (place.ear, echo)
                })
                .collect();
            output.picture(&Said {
                plays: &said,
                entities: loops,
                music: (music.track, gains, music.fade),
                listeners: &listeners,
                volumes: around.volumes,
                seconds: around.seconds,
                tick: page.id().tick,
            });
        }
        self.said = said;
        self.settle();
        if around.hosted {
            // Nobody reads a running game's sounds but a recorder, which reads every picture.
            self.played.drain(..self.played.len().saturating_sub(KEPT));
            self.unheard
                .drain(..self.unheard.len().saturating_sub(KEPT));
        }
        #[cfg(feature = "sound")]
        while self.unanswered.len() > KEPT {
            self.unanswered.pop_first();
        }
    }

    /// The voice of each sounding entity.
    fn gather_entities(
        &mut self,
        world: &crate::runtime::PublishedContext,
        page: &thrum_core::sim::PublicationPage,
        place: &dyn Fn(thrum_core::Handle, Entity) -> Option<[f32; 3]>,
    ) {
        use crate::data::Stored;
        let held = crate::runtime::PublishedContext::paused(world) && !self.stepped;
        let shown = &self.shown;
        let mut entities = BTreeMap::new();
        let mut hear = |handle, id: thrum_core::StableId, sound: Option<&Stored<Sound>>, stands| {
            let Some(sound) = sound.map(|sound| &sound.0) else {
                return;
            };
            let entity = Entity(id.0);
            if world.hierarchy.tree.is_disabled(entity) {
                return;
            }
            let over = shown.get(&entity).copied().unwrap_or_default();
            let at = match over.at {
                Some(spot) => {
                    let Some(position) = spot.position() else {
                        return;
                    };
                    Some(position)
                }
                None if sound.placed && stands => place(handle, entity),
                None => None,
            };
            let place = at.map(|at| {
                let radius = sound.radius.map_or(HEARD_WITHIN, Num::float);
                let endless = radius >= f32::MAX;
                (at, if endless { f32::INFINITY } else { radius })
            });
            entities.insert(
                LoopSource::Entity(entity),
                EntityVoice {
                    sound: over.clip.unwrap_or(sound.asset),
                    volume: over.volume.unwrap_or(sound.volume.float()),
                    pitch: over.pitch.unwrap_or(sound.pitch.float()),
                    place,
                    muffle: over.muffle.unwrap_or(0.0),
                    held,
                },
            );
        };
        if self.deep {
            page.visit2::<Stored<Sound>, Stored<crate::Transform3d>>(|handle, id, sound, at| {
                hear(handle, id, sound, at.is_some());
            });
        } else {
            page.visit2::<Stored<Sound>, Stored<crate::Transform2d>>(|handle, id, sound, at| {
                hear(handle, id, sound, at.is_some());
            });
        }
        layer::gather(&mut self.layers, held, &mut entities);
        self.entities = entities;
    }

    /// Say what stands nearest to each play at a place, for a mix that is kept.
    #[cfg(feature = "sound")]
    fn find_nearest(
        &mut self,
        page: &thrum_core::sim::PublicationPage,
        place: &dyn Fn(thrum_core::Handle, Entity) -> Option<[f32; 3]>,
    ) {
        use crate::data::Stored;
        let keeps = self.output.as_mut().is_some_and(output::Output::keeps);
        if !keeps || self.queued.iter().all(|play| play.sound.place().is_none()) {
            return;
        }
        let mut nearest = vec![f32::INFINITY; self.queued.len()];
        let queued = &mut self.queued;
        let mut look = |handle, id: thrum_core::StableId, stands: bool| {
            let entity = Entity(id.0);
            let Some(at) = stands.then(|| place(handle, entity)).flatten() else {
                return;
            };
            for (play, nearest) in queued.iter_mut().zip(&mut nearest) {
                let Some(played) = play.sound.place() else {
                    continue;
                };
                let away: f32 = (0..3).map(|axis| (played[axis] - at[axis]).powi(2)).sum();
                if away < *nearest {
                    *nearest = away;
                    // Farther than a stride it is not by the thing.
                    play.line.by = (away < 2.25).then_some(entity);
                }
            }
        };
        if self.deep {
            page.visit2::<Stored<crate::Transform3d>, Stored<crate::Transform3d>>(
                |handle, id, at, _| look(handle, id, at.is_some()),
            );
        } else {
            page.visit2::<Stored<crate::Transform2d>, Stored<crate::Transform2d>>(
                |handle, id, at, _| look(handle, id, at.is_some()),
            );
        }
    }

    /// The plays that start in this picture, numbered: those said in it and those that arrive.
    fn gather_plays(&mut self, around: Surroundings<'_>, said: &mut Vec<(u64, PlayedSound, Line)>) {
        let now = around.seconds;
        let mut starting = Vec::new();
        self.travelling.retain(|&(due, play)| {
            let arrived = due <= now;
            if arrived {
                starting.push((due, play));
            }
            !arrived
        });
        starting.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut starting: Vec<_> = starting.into_iter().map(|(_, play)| play).collect();
        for play in std::mem::take(&mut self.queued) {
            if play.cooling {
                self.missed(&play, Unheard::CoolingDown);
                continue;
            }
            if play.sound.at.is_some() && around.places[0].level.is_some() {
                self.say(play.sound.sound, |tally, name| tally.flat(name));
            }
            let place = play.sound.place().filter(|_| play.travels);
            let away = place.map_or(0.0, |place| around.nearest(place).ear.distance(place));
            // Past twice its radius only a listener half as fast as sound could meet it, so it is
            // judged now and keeps no place.
            let waits = away > 0.0 && away < 2.0 * f64::from(play.sound.radius);
            if !waits {
                starting.push(play);
            } else if self.travelling.len() == TRAVELLING {
                self.missed(&play, Unheard::TooMany);
            } else {
                self.travelling
                    .push((now + away / f64::from(place::SPEED), play));
            }
        }
        for queued in starting {
            let play = queued.sound;
            let line = queued.line;
            let place = play.place();
            // The mix judges a play against this same listener, but only when it next pulls. A
            // place that is no number is within reach of nothing.
            let radius = f64::from(play.radius);
            if !place.is_none_or(|place| around.nearest(place).ear.distance(place) < radius) {
                self.missed(&queued, Unheard::OutOfRange);
                continue;
            }
            if play.limit == Some(0) {
                self.missed(&queued, Unheard::TooMany);
                continue;
            }
            #[cfg(feature = "sound")]
            if around.hosted && self.output.is_none() {
                self.missed(&queued, Unheard::NoDevice);
                continue;
            }
            #[cfg(not(thrum_flat))]
            let play = if let Some(place) = place
                && !queued.muffled
            {
                PlayedSound {
                    muffle: self
                        .walls
                        .play(around.nearest(place), place, around.places.len()),
                    ..play
                }
            } else {
                play
            };
            self.next_event += 1;
            said.push((self.next_event, play, line));
            self.played.push((self.next_event, play));
        }
    }
}

impl Speaker {
    pub(crate) fn sound_layer(&self, name: &str, source: u64) -> Vec<PlayedSound> {
        self.entities
            .iter()
            .filter_map(|(&key, voice)| {
                let LoopSource::Layer(label, id, _) = key else {
                    return None;
                };
                if (label, id) != (name, source) {
                    return None;
                }
                Some(PlayedSound {
                    sound: voice.sound,
                    volume: voice.volume,
                    pitch: voice.pitch,
                    muffle: voice.muffle,
                    radius: voice.place.map_or(HEARD_WITHIN, |(_, radius)| radius),
                    at: voice
                        .place
                        .filter(|_| !self.deep)
                        .map(|([x, y, _], _)| crate::vec2(x, y)),
                    at3d: voice
                        .place
                        .filter(|_| self.deep)
                        .map(|([x, y, z], _)| crate::vec3(x, y, z)),
                    limit: None,
                })
            })
            .collect()
    }

    #[cfg(all(feature = "sound", feature = "dev", thrum_play))]
    pub(crate) fn layer_snapshot(&self) -> Vec<serde_json::Value> {
        self.entities
            .iter()
            .filter_map(|(&key, voice)| {
                let LoopSource::Layer(name, source, band) = key else {
                    return None;
                };
                let sound = self
                    .output
                    .as_ref()
                    .and_then(|output| output.name(voice.sound.id))
                    .or(voice.sound.label);
                Some(serde_json::json!({
                    "name": name, "source": source.to_string(), "band": band, "sound": sound,
                    "loaded": self.output.as_ref().is_some_and(|output| output.has(voice.sound)),
                    "volume": voice.volume, "pitch": voice.pitch, "muffle": voice.muffle,
                    "at": voice.place.map(|(at,_)| at), "held": voice.held,
                }))
            })
            .collect()
    }
}
