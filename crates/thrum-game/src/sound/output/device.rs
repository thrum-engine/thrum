//! Bind the live device and its source of products to one screen.
#[cfg(any(feature = "dev", target_os = "macos", target_os = "ios"))]
use super::mixer::Mixer;
#[cfg(feature = "dev")]
use super::twin;
#[cfg(target_arch = "wasm32")]
use super::web;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use super::{Hearer, apple, mixer, store};
use super::{
    Output,
    backend::{Backend, Given, Products},
};
use crate::sound::Speaker;
/// The mix that a device plays, with one beside it that is kept while the tools are at the game.
#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
fn and_kept(device: Box<dyn Backend>, keeps: bool, entries: usize) -> Box<dyn Backend> {
    #[cfg(feature = "dev")]
    if keeps && let Ok(kept) = Mixer::unheard(entries) {
        return Box::new(twin::Twin::new(device, kept));
    }
    #[cfg(not(feature = "dev"))]
    let _ = (keeps, entries);
    device
}

/// Give a live shell's screen its mix: the device its [`Hearer`] needs, and the catalog's products
/// from the store. `rains` says that the game has weather, whose rain is heard with no recording.
#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
pub(crate) fn open(
    speaker: &mut Speaker,
    sounds: &[String],
    tracks: &[(String, Vec<String>)],
    store: Option<&std::path::Path>,
    [deep, rains, keeps]: [bool; 3],
) {
    if sounds.is_empty() && tracks.is_empty() && !rains {
        return;
    }
    let entries = sounds.len().max(tracks.len());
    // A game with none of its own sounds has no store, and the rain needs none.
    let products = |live: bool| -> Box<dyn Products> {
        match store {
            Some(store) if live => Box::new(store::Loader::start(store.to_path_buf())),
            Some(store) => Box::new(store::Loader::ahead(store.to_path_buf())),
            None => Box::new(Given(Vec::new())),
        }
    };
    let tap = match &speaker.hearer {
        Hearer::Speakers => None,
        Hearer::Tap(tap) => Some(tap.clone()),
        Hearer::Nobody => {
            if let Ok(mixer) = Mixer::unheard(entries) {
                let output = Output::new(Box::new(mixer), products(false), sounds, tracks, deep);
                speaker.output = Some(output);
            }
            return;
        }
    };
    let Ok((handle, mix)) = thrum_audio::Handle::new(mixer::config(entries)) else {
        return;
    };
    let mixer = Mixer::with(handle, mixer::Sink::Apple(apple::Device::new(mix, tap)));
    speaker.output = Some(Output::new(
        and_kept(Box::new(mixer), keeps, entries),
        products(true),
        sounds,
        tracks,
        deep,
    ));
}

/// Give a Chrome screen the page's mix and the catalog's products from the served store.
#[cfg(all(thrum_play, target_arch = "wasm32"))]
pub(crate) fn open(
    speaker: &mut Speaker,
    sounds: &[String],
    tracks: &[(String, Vec<String>)],
    cooked: Option<&thrum_render::products::CookedSource>,
    [deep, rains, keeps]: [bool; 3],
) {
    if sounds.is_empty() && tracks.is_empty() && !rains {
        return;
    }
    let entries = sounds.len().max(tracks.len());
    // A game with none of its own sounds has no store, and the rain needs none.
    let products: Box<dyn Products> = match cooked {
        Some(thrum_render::products::CookedSource::Remote(feed)) => {
            Box::new(web::Feed::new(feed.clone()))
        }
        _ => Box::new(Given(Vec::new())),
    };
    let Some(mixer) = web::WebMixer::from_page() else {
        return;
    };
    speaker.output = Some(Output::new(
        and_kept(Box::new(mixer), keeps, entries),
        products,
        sounds,
        tracks,
        deep,
    ));
}
