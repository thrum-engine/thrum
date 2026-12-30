//! The commands a native, web, or recording mixer consumes. None owns a screen.
use super::kept::Kept;
use crate::sound::{acoustics::Echo, place::Ear, unheard::Unheard};
use thrum_hearing::Fact;
/// The most loops that sound together in a scene without depth, and in a 3D one, where a level
/// holds more of them and each is heard from less far.
pub(super) const LOOPS: [usize; 2] = [16, 48];

/// The play with this event started, or was not heard and why.
pub(crate) type Answer = (u64, Option<Unheard>);

/// A voice's volume, pitch and place, and how much of it something solid takes.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Voice {
    pub(crate) volume: f32,
    pub(crate) pitch: f32,
    pub(crate) place: Option<([f32; 3], f32)>,
    pub(crate) muffle: f32,
}

/// What a mix reports, for tests and proofs.
///
/// ```
/// fn quiet(heard: &thrum::__Heard) -> bool { heard.voices == 0 }
/// ```
#[derive(Clone, Debug, Default)]
#[doc(hidden)]
#[non_exhaustive]
pub struct Heard {
    /// Interleaved left and right samples pulled by [`TestScreen::__listen`](crate::TestScreen::__listen).
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> Vec<[f32; 2]> { value.samples.clone() }
    /// ```
    pub samples: Vec<[f32; 2]>,
    /// Plays whose first frame was mixed, since the mix was made.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> u64 { value.started }
    /// ```
    pub started: u64,
    /// Plays dropped because their sound's `.limit(n)` voices were sounding.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> u64 { value.limited }
    /// ```
    pub limited: u64,
    /// Voices sounding now, including releases.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> usize { value.voices }
    /// ```
    pub voices: usize,
    /// Most voices sounding together in one frame, since the mix was made.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> usize { value.peak_voices }
    /// ```
    pub peak_voices: usize,
    /// Emitters that hold a voice.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> usize { value.voiced_emitters }
    /// ```
    pub voiced_emitters: usize,
    /// The current track's layer names, as the mix read them from the cooked track.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> Vec<String> { value.layers.clone() }
    /// ```
    pub layers: Vec<String>,
    /// The next frame of the current track, with its loop applied.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> Option<u32> { value.music_position }
    /// ```
    pub music_position: Option<u32>,
    /// Frames mixed while pulling.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> u64 { value.frames }
    /// ```
    pub frames: u64,
    /// Frames at or above the clip knee.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> u64 { value.clipped_frames }
    /// ```
    pub clipped_frames: u64,
    /// The master, music and effects volumes the mix was last given.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> [f32; 3] { value.volumes }
    /// ```
    pub volumes: [f32; 3],
    /// Loops near enough to be heard, whether or not each has a voice.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> usize { value.loops_in_range }
    /// ```
    pub loops_in_range: usize,
    /// Whether a device is playing the mix, or a test is ready to pull it.
    ///
    /// ```
    /// fn read(value: &thrum::__Heard) -> bool { value.playing }
    /// ```
    pub playing: bool,
}

/// A cooked sound or track handed to the mix, by its catalog name.
pub(crate) struct Product {
    pub(crate) name: String,
    pub(crate) music: bool,
    pub(crate) bytes: Box<[u8]>,
}

/// Native screens move between threads; Chrome's adapter holds JavaScript values that cannot.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) trait Shared: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send> Shared for T {}
#[cfg(target_arch = "wasm32")]
pub(crate) trait Shared {}
#[cfg(target_arch = "wasm32")]
impl<T> Shared for T {}

/// Where cooked products come from: given by a test, read from a store or fetched in Chrome.
pub(crate) trait Products: Shared {
    /// Products that are new or changed since the last call. Never waits.
    fn poll(&mut self) -> Vec<Product>;
    /// Read these names from now on; `true` marks a track. What was given already is not given
    /// again unless it changed.
    fn watch(&mut self, _names: Vec<(String, bool)>) {}
}

/// Products a test gives, all at once.
pub(crate) struct Given(pub(crate) Vec<Product>);

impl Given {
    /// Cooked products by catalog name. One whose name ends in `.music` is a track.
    pub(crate) fn named(products: Vec<(String, Vec<u8>)>) -> Self {
        let product = |(name, bytes): (String, Vec<u8>)| {
            let track = name.strip_suffix(".music").map(str::to_owned);
            Product {
                music: track.is_some(),
                name: track.unwrap_or(name),
                bytes: bytes.into(),
            }
        };
        Self(products.into_iter().map(product).collect())
    }
}

impl Products for Given {
    fn poll(&mut self) -> Vec<Product> {
        std::mem::take(&mut self.0)
    }
}

/// AUDIO's calls, as each target makes them.
pub(crate) trait Backend: Shared {
    fn add_sound(&mut self, product: &[u8]) -> Result<usize, String>;
    fn replace_sound(&mut self, sound: usize, product: &[u8]) -> Result<(), String>;
    fn add_music(&mut self, product: &[u8]) -> Result<usize, String>;
    fn replace_music(&mut self, track: usize, product: &[u8]) -> Result<(), String>;
    fn play(&mut self, sound: usize, voice: Voice, limit: Option<u16>, event: u64);
    fn start_emitter(&mut self, sound: usize, voice: Voice) -> Option<usize>;
    fn set_emitter(&mut self, emitter: usize, voice: Voice);
    fn hold_emitter(&mut self, emitter: usize, held: bool);
    fn end_emitter(&mut self, emitter: usize);
    fn loop_limit(&mut self, limit: usize);
    fn listeners(&mut self, listeners: &[(Ear, Option<Echo>)]);
    fn music(&mut self, track: Option<usize>, gains: &[f32], fade: f32) -> Result<(), String>;
    fn volumes(&mut self, volumes: [f32; 3]);
    fn update(&mut self);
    /// The screen's clock has come to this second. Only a mix that no device plays needs to know.
    fn run_to(&mut self, _seconds: f64) {}
    /// Whether the mix goes to nobody on purpose.
    #[cfg(feature = "dev")]
    fn is_unheard(&self) -> bool {
        false
    }
    /// What became of plays since the last call.
    fn answers(&mut self) -> Vec<Answer>;
    fn heard(&mut self) -> Heard;
    /// Loops that would be heard at the last update if each had a voice, and those with one.
    fn loops(&mut self) -> (usize, usize);
    /// Whether a proof reads the mix's record from outside the process.
    fn wants_record(&self) -> bool {
        false
    }
    /// The mix that is kept for whoever asks what was heard, if this one is.
    fn kept(&mut self) -> Option<&mut Kept> {
        None
    }
    /// Say what the last play is, in a mix that is kept.
    fn tell_play(&mut self, _event: u64, _fact: Fact) {}
    /// Say what an emitter is, in a mix that is kept.
    fn tell_emitter(&mut self, _emitter: usize, _fact: Fact) {}
    /// Say what a layer of a track is, in a mix that is kept.
    fn tell_layer(&mut self, _track: usize, _layer: usize, _fact: Fact) {}
    /// The mix's record as JSON, for a proof outside the process.
    fn set_record(&mut self, _record: String) {}
    /// Pull frames from a mix with no device.
    fn pull(&mut self, _frames: usize) -> Option<Vec<[f32; 2]>> {
        None
    }
}
