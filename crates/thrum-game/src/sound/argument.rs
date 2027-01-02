//! One callback may queue plays or override what its screen hears.
use super::{
    HEARD_WITHIN, Line, PendingPlay, PlayedSound, Sound, SoundAsset, SoundCue, SoundSpot, Speaker,
    Takes, UsesSound,
    layer::{self, SoundLayer, share},
    place::Spot,
};
use crate::{
    Entity,
    frame::{EventCursor, FrameArgument, FrameContext},
};
use std::{cell::RefCell, panic::Location};
/// Play sounds from a frame function. A rule cannot take it: nothing heard changes the world.
///
/// ```
/// fn click(mut audio: thrum::Audio) { audio.play(thrum::SoundAsset::new("sounds/click")); }
/// ```
pub struct Audio<'a> {
    speaker: &'a RefCell<Speaker>,
}

impl Audio<'_> {
    /// Hear this picture from `at` with `right` pointing to the listener's right.
    /// The last valid call on this screen applies to its whole picture, including earlier
    /// plays. Without one the camera hears. Use zero Z coordinates in a flat scene.
    /// Returns false for nonfinite values or a direction shorter than one millionth.
    ///
    /// ```
    /// fn cockpit(mut audio: thrum::Audio) {
    ///     audio.listen_from([0., 0., 0.], [1., 0., 0.]);
    /// }
    /// ```
    pub fn listen_from(&mut self, at: [f32; 3], right: [f32; 3]) -> bool {
        let Some(listener) = super::place::Listener::new(at, right) else {
            return false;
        };
        self.speaker.borrow_mut().listener = Some(listener);
        true
    }

    /// Start one voice of a sound now, unless its `.limit(n)` voices are already sounding.
    ///
    /// ```
    /// fn hit(mut audio: thrum::Audio, at: thrum::Vec2) {
    ///     audio.play(thrum::SoundAsset::new("sounds/hit")).at(at).pitch_between(0.9, 1.1).limit(4);
    /// }
    /// ```
    #[track_caller]
    pub fn play(&mut self, sound: SoundAsset) -> PlaySound<'_> {
        let mut speaker = self.speaker.borrow_mut();
        let index = speaker.pending.len();
        let line = Line {
            function: speaker.speaking,
            at: Location::caller(),
            #[cfg(feature = "sound")]
            by: None,
        };
        speaker.pending.push(PendingPlay {
            cooldown: None,
            takes: Takes::Bank(&[]),
            interval: None,
            spread: 0.0,
            range: None,
            source: None,
            sound: PlayedSound {
                sound,
                cue: None,
                at: None,
                at3d: None,
                radius: HEARD_WITHIN,
                volume: 1.0,
                pitch: 1.0,
                limit: None,
                muffle: 0.0,
            },
            spot: None,
            muffled: false,
            travels: false,
            line,
        });
        PlaySound {
            speaker: self.speaker,
            index,
        }
    }

    /// Start one of several recordings of the same thing, never the same one twice running from
    /// this line of code.
    ///
    /// # Panics
    /// The list is empty.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const STEPS: [SoundAsset; 2] = [SoundAsset::new("sounds/step_1"), SoundAsset::new("sounds/step_2")];
    /// fn step(mut audio: Audio) { audio.play_any(&STEPS).volume(0.4); }
    /// ```
    #[track_caller]
    pub fn play_any(&mut self, takes: &[SoundAsset]) -> PlaySound<'_> {
        assert!(!takes.is_empty(), "play_any was given no sounds");
        let request = self.play(takes[0]);
        request.speaker.borrow_mut().pending[request.index].takes =
            Takes::Local(smallvec::SmallVec::from_slice(takes));
        request
    }

    /// Play a named event once with its usual settings. Override any of them here.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const UNLOCK: SoundCue = SoundCue::new("unlock", SoundAsset::new("sounds/latch"));
    /// fn open(mut audio: Audio) { audio.cue(UNLOCK).at(vec2(1, 0)); }
    /// ```
    #[track_caller]
    pub fn cue(&mut self, cue: SoundCue) -> PlaySound<'_> {
        let request = self.play(cue.first);
        cue.set(&mut request.speaker.borrow_mut().pending[request.index]);
        request
    }

    /// Say this each picture for occasional sounds. Wait a repeatable random interval
    /// before the first sound and between sounds. The first request for a name and
    /// source wins. Omit a picture to end the series. Pausing holds its clock.
    /// A slow picture can start at most one play per series.
    ///
    /// # Panics
    /// The shortest wait is zero or longer than the longest.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const DROP: SoundCue = SoundCue::new("drops", SoundAsset::new("sounds/drip"));
    /// fn cave(mut audio: Audio) {
    ///     audio.scatter(DROP, seconds(0.5), seconds(3.0)).around([0., 4., 1.], 5.);
    /// }
    /// ```
    #[track_caller]
    pub fn scatter(
        &mut self,
        cue: SoundCue,
        shortest: crate::Seconds,
        longest: crate::Seconds,
    ) -> PlaySound<'_> {
        assert!(
            shortest > crate::Seconds::ZERO && shortest <= longest,
            "scatter needs ordered positive intervals"
        );
        let request = self.cue(cue);
        request.speaker.borrow_mut().pending[request.index].interval = Some([shortest, longest]);
        request
    }
}

/// One play being said: where, how loud and how many may sound at once.
///
/// ```
/// fn shot(mut audio: thrum::Audio) { audio.play(thrum::SoundAsset::new("sounds/shot")).volume(0.5); }
/// ```
pub struct PlaySound<'a> {
    speaker: &'a RefCell<Speaker>,
    index: usize,
}

#[expect(
    clippy::return_self_not_must_use,
    reason = "the play is said already, and each call only refines it"
)]
impl PlaySound<'_> {
    fn edit(self, change: impl FnOnce(&mut PlayedSound)) -> Self {
        change(&mut self.speaker.borrow_mut().pending[self.index].sound);
        self
    }

    /// Play the sound at a place in the world, so it falls off with distance and pans by side.
    /// In a 3D scene it also loses treble as it gets farther away, and is muffled while the
    /// level stands between it and the camera.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const HIT: SoundAsset = SoundAsset::new("sounds/hit");
    /// fn flat(mut audio: Audio) { audio.play(HIT).at(vec2(3, 0)); }
    /// fn deep(mut audio: Audio) { audio.play(HIT).at(vec3(3, 1, -8)); audio.play(HIT).at([3.0, 1.0, -8.0]); }
    /// fn muzzle(mut audio: Audio, gun: Entity) { audio.play(HIT).at(Spot3d::on(gun, [0.0, 0.0, -0.4])); }
    /// ```
    pub fn at(self, place: impl Into<SoundSpot>) -> Self {
        let (at, at3d, spot) = match place.into().0 {
            Spot::Flat(at) => (Some(at), None, None),
            Spot::Deep(at) => (None, Some(at), None),
            Spot::On(spot) => (None, None, Some(spot)),
        };
        {
            let mut speaker = self.speaker.borrow_mut();
            let request = &mut speaker.pending[self.index];
            request.spot = spot;
            request.spread = 0.0;
        }
        self.edit(|play| (play.at, play.at3d) = (at, at3d))
    }

    /// Pick a position uniformly in a disc when the sound starts. Its plane is
    /// XY in 2D and XZ in 3D. Set how far it carries separately with [`Self::radius`].
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn sparks(mut audio: Audio, fire: Vec2) {
    ///     audio.play(SoundAsset::new("sounds/pop")).around(fire, 1.5).radius(9.);
    /// }
    /// ```
    pub fn around(self, centre: impl Into<SoundSpot>, distance: f32) -> Self {
        let request = self.at(centre);
        if distance.is_finite() {
            request.speaker.borrow_mut().pending[request.index].spread = distance.max(0.0);
        }
        request
    }

    /// How much of the sound something solid takes, from 0 for none to 1 for a wall, in place of
    /// what the level of a 3D scene says. Use it for a door, a crate or anything else the level
    /// does not know, and `0.0` for a sound that nothing should muffle.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn behind_the_door(mut audio: Audio, at: Vec3) {
    ///     audio.play(SoundAsset::new("sounds/argue")).at(at).muffled(0.7);
    /// }
    /// ```
    pub fn muffled(self, muffle: f32) -> Self {
        self.speaker.borrow_mut().pending[self.index].muffled = true;
        self.edit(|play| play.muffle = share(muffle))
    }

    /// Let the sound take its time to arrive, as thunder does: 343 metres take a second. At most
    /// 128 are on their way at once, and they end with their scene. One played at more than twice
    /// its radius is out of range at once.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn thunder(mut audio: Audio, strike: Vec3) {
    ///     audio.play(SoundAsset::new("sounds/thunder")).at(strike).radius(4000.0).travels();
    /// }
    /// ```
    pub fn travels(self) -> Self {
        self.speaker.borrow_mut().pending[self.index].travels = true;
        self
    }

    /// How far the sound carries from its place, in world units. `f32::INFINITY` keeps its level
    /// at any distance.
    ///
    /// ```
    /// fn far(mut audio: thrum::Audio) {
    ///     audio.play(thrum::SoundAsset::new("sounds/boom")).at(thrum::Vec2::ZERO).radius(60.0);
    /// }
    /// ```
    pub fn radius(self, radius: f32) -> Self {
        self.edit(|play| play.radius = radius.max(0.0))
    }

    /// The volume from 0 to 1.
    ///
    /// ```
    /// fn soft(mut audio: thrum::Audio) { audio.play(thrum::SoundAsset::new("sounds/hit")).volume(0.3); }
    /// ```
    pub fn volume(self, volume: f32) -> Self {
        self.edit(|play| play.volume = volume)
    }

    /// The speed from 0.5 to 2, which also sets the pitch.
    ///
    /// ```
    /// fn low(mut audio: thrum::Audio) { audio.play(thrum::SoundAsset::new("sounds/hit")).pitch(0.8); }
    /// ```
    pub fn pitch(self, pitch: f32) -> Self {
        self.speaker.borrow_mut().pending[self.index].range = None;
        self.edit(|play| play.pitch = pitch)
    }

    /// A pitch chosen on this screen between two values, so repeated hits differ.
    ///
    /// ```
    /// fn varied(mut audio: thrum::Audio) { audio.play(thrum::SoundAsset::new("sounds/hit")).pitch_between(0.9, 1.1); }
    /// ```
    pub fn pitch_between(self, low: f32, high: f32) -> Self {
        self.speaker.borrow_mut().pending[self.index].range = Some([low, high]);
        self
    }

    /// Leave at least this much screen time between requests from this call to `play` or
    /// `play_any`. Repeated requests count as [`crate::Unheard::CoolingDown`] without drawing
    /// a take or a pitch. The clock starts on request, even if the sound is out of range.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn click(audio: &mut Audio, key: SoundAsset) {
    ///     audio.play(key).cooldown(seconds(0.06));
    /// }
    /// ```
    pub fn cooldown(self, gap: crate::Seconds) -> Self {
        let source = self.speaker.borrow().pending[self.index]
            .sound
            .cue
            .map_or(0, |(_, id)| id);
        self.cooldown_for(source, gap)
    }

    /// Like [`Self::cooldown`], with an independent timer for each source at this call site.
    /// The first request wins, and a zero interval leaves the play unrestricted.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn strike(audio: &mut Audio, car: u64, taps: &[SoundAsset], at: Vec3) {
    ///     audio.play_any(taps).at(at).cooldown_for(car, seconds(0.08)).limit(3);
    /// }
    /// ```
    pub fn cooldown_for(self, source: u64, gap: crate::Seconds) -> Self {
        self.speaker.borrow_mut().pending[self.index].cooldown = Some((source, gap));
        self
    }

    /// At most `voices` of this sound sound at once: a play asked for while they do is dropped,
    /// and one asked for once a voice has ended plays. A limit of 0 drops every play.
    ///
    /// ```
    /// fn hit(mut audio: thrum::Audio) { audio.play(thrum::SoundAsset::new("sounds/hit")).limit(4); }
    /// ```
    pub fn limit(self, voices: u16) {
        self.speaker.borrow_mut().pending[self.index].sound.limit = Some(voices);
    }
}

impl FrameArgument for Audio<'_> {
    type Scratch = ();
    type Item<'a> = Audio<'a>;

    fn screen() -> Option<crate::frame::MakeValue> {
        Some(uses_sound())
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Audio<'a>> {
        Ok(Audio {
            speaker: context.speaker,
        })
    }
}

fn uses_sound() -> crate::frame::MakeValue {
    fn make() -> RefCell<Box<dyn std::any::Any + Send>> {
        RefCell::new(Box::new(UsesSound))
    }
    (std::any::TypeId::of::<UsesSound>(), make)
}

impl crate::Shown<'_, Sound> {
    /// Turn one entity's sound up, down or off on this screen, for this picture.
    ///
    /// ```
    /// fn quiet(mut shown: thrum::Shown<thrum::Sound>, entity: thrum::Entity) {
    ///     shown.of(entity).volume(0.2);
    /// }
    /// ```
    pub fn of(&mut self, entity: Entity) -> ShownSound<'_> {
        ShownSound {
            entity,
            speaker: self.sounds,
        }
    }
}

impl FrameArgument for crate::Shown<'_, Sound> {
    type Scratch = ();
    type Item<'a> = crate::Shown<'a, Sound>;

    fn screen() -> Option<crate::frame::MakeValue> {
        Some(uses_sound())
    }

    fn item<'a>(
        (): &'a mut (),
        context: &'a FrameContext<'_>,
        _: &EventCursor,
    ) -> crate::Result<Self::Item<'a>> {
        Ok(crate::Shown::new(context))
    }
}

/// One entity's sound as this screen hears it in this picture.
///
/// ```
/// fn off(mut shown: thrum::Shown<thrum::Sound>, entity: thrum::Entity) { shown.of(entity).off(); }
/// ```
pub struct ShownSound<'a> {
    entity: Entity,
    speaker: &'a RefCell<Speaker>,
}

impl ShownSound<'_> {
    /// Replace this loop's recording for this picture. Keep saying the same clip to continue it.
    ///
    /// ```
    /// fn road(sound: &mut thrum::ShownSound) { sound.clip(thrum::SoundAsset::new("gravel")); }
    /// ```
    pub fn clip(&mut self, recording: SoundAsset) -> &mut Self {
        self.speaker.borrow_mut().override_for(self.entity).clip = Some(recording);
        self
    }

    /// Move this loop for this picture, keeping its radius. A missing model spot silences it.
    ///
    /// ```
    /// fn exhaust(sound: &mut thrum::ShownSound) { sound.at([0.0, 0.1, -2.0]); }
    /// ```
    pub fn at(&mut self, place: impl Into<SoundSpot>) -> &mut Self {
        self.speaker.borrow_mut().override_for(self.entity).at = Some(place.into().0);
        self
    }

    /// The volume this screen hears, from 0 to 1, in place of the sound's own.
    ///
    /// ```
    /// fn soft(sound: &mut thrum::ShownSound) { sound.volume(0.3); }
    /// ```
    pub fn volume(&mut self, volume: f32) -> &mut Self {
        self.speaker.borrow_mut().override_for(self.entity).volume = Some(volume);
        self
    }

    /// The pitch this screen hears, from 0.5 to 2, in place of the sound's own.
    ///
    /// ```
    /// fn fast(sound: &mut thrum::ShownSound) { sound.pitch(1.5); }
    /// ```
    pub fn pitch(&mut self, pitch: f32) -> &mut Self {
        self.speaker.borrow_mut().override_for(self.entity).pitch = Some(pitch);
        self
    }

    /// How much of the sound something solid takes on this screen, from 0 for none to 1 for a
    /// wall, in place of what the level of a 3D scene says.
    ///
    /// ```
    /// fn door(sound: &mut thrum::ShownSound, open: bool) { sound.muffled(if open { 0.0 } else { 0.7 }); }
    /// ```
    pub fn muffled(&mut self, muffle: f32) -> &mut Self {
        self.speaker.borrow_mut().override_for(self.entity).muffle = Some(share(muffle));
        self
    }

    /// Silence the sound on this screen for this picture.
    ///
    /// ```
    /// fn mute(sound: &mut thrum::ShownSound) { sound.off(); }
    /// ```
    pub fn off(&mut self) -> &mut Self {
        self.volume(0.0)
    }
}

impl Audio<'_> {
    /// Keep a loop playing while this name and source are said each picture. Omit it to
    /// release it. Within a screen the last call wins, across screens the first screen wins.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn wind(mut audio: Audio) { audio.layer("wind", SoundAsset::new("wind")); }
    /// ```
    pub fn layer(&mut self, layer: impl Into<SoundLayer>, sound: SoundAsset) {
        self.blend(layer, 0.0, &[(0.0, sound)]);
    }

    /// Crossfade adjacent recordings with equal power, holding the first and last outside
    /// the range. The control may be in any units. Only positive-gain neighbours play.
    ///
    /// # Panics
    /// The bank is empty or its anchors are not finite and strictly increasing.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn surf(audio: &mut Audio, strength: f32) {
    ///     audio.blend("sea", strength, &[(0.0, SoundAsset::new("calm")), (1.0, SoundAsset::new("rough"))]);
    /// }
    /// ```
    pub fn blend(&mut self, layer: impl Into<SoundLayer>, value: f32, bank: &[(f32, SoundAsset)]) {
        self.bank(layer.into(), value, bank, false);
    }

    /// Like [`Self::blend`], also tune each recording by the ratio of the control to its
    /// recorded value. Use RPM, hertz or speed in matching units. Pitch is limited to 0.5–2.
    ///
    /// # Panics
    /// The bank is empty or its anchors are not positive, finite and strictly increasing.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn drive(audio: &mut Audio, rpm: f32) {
    ///     audio.pitched_blend("motor", rpm, &[(900.0, SoundAsset::new("idle")), (1800.0, SoundAsset::new("pull"))]);
    /// }
    /// ```
    pub fn pitched_blend(
        &mut self,
        layer: impl Into<SoundLayer>,
        value: f32,
        bank: &[(f32, SoundAsset)],
    ) {
        self.bank(layer.into(), value, bank, true);
    }

    fn bank(&mut self, layer: SoundLayer, value: f32, bank: &[(f32, SoundAsset)], tune: bool) {
        let mut speaker = self.speaker.borrow_mut();
        let request = layer::Request::new(speaker.layers.len(), layer, value, bank, tune);
        speaker.layers.push(request);
    }
}
