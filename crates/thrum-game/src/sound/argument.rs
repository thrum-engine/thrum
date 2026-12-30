//! One callback may queue plays or override what its screen hears.
use super::{
    HEARD_WITHIN, Line, PendingPlay, PlayedSound, Sound, SoundAsset, SoundSpot, Speaker, UsesSound,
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
            takes: smallvec::SmallVec::new(),
            range: None,
            source: None,
            sound: PlayedSound {
                sound,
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
        request.speaker.borrow_mut().pending[request.index]
            .takes
            .extend_from_slice(takes);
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
        self.speaker.borrow_mut().pending[self.index].spot = spot;
        self.edit(|play| (play.at, play.at3d) = (at, at3d))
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

fn share(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
