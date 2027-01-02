//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! Runtime side of Thrum's content-addressed asset loop.
//!
//! A cooker (the authoring-only `thrum-cook` package) writes immutable products into a
//! content-addressed store named by their BLAKE3 hash, then publishes a manifest by atomically
//! replacing one small `HEAD` record. This crate is everything a running game needs and nothing
//! more: it reads `HEAD`, maps the manifest and products (memory-mapped on native, aligned owned
//! bytes elsewhere), and validates their structure in constant time before handing out typed,
//! zero-copy views. Deep checks and hash verification are separate, explicit calls.
//!
//! Targets that cannot map the store (the browser) load the same products from the authoring dev
//! server through [`DevClient`], which verifies every fetched byte against its content address.
//!
//! Formats are little-endian. Every section of a Thrum container starts on a 64-byte boundary, so
//! mapped bytes cast directly to the GPU-ready element types. Textures and baked volumes are KTX2
//! files, whose levels are uploaded straight from the mapping.

#[cfg(target_endian = "big")]
compile_error!("Thrum cooked products are little-endian");

#[cfg(feature = "audio-products")]
/// Typed views and codec layout for cooked sound and music.
pub mod audio {
    /// Storage slots in each of the SDK's sound and music tables. Pass the larger catalog
    /// count. The native output, recording mixer and browser all reserve these before play.
    /// Allow an extra quarter for new names on reload and the engine's weather recordings.
    /// This does not change the number of voices the mixer renders at once.
    #[must_use]
    pub fn table_slots(entries: usize) -> usize {
        entries.saturating_add(entries / 4).max(256)
    }

    pub use thrum_audio_format::{
        AudioProductError, MAX_MUSIC_LAYERS, MusicLayout, MusicProduct, SAMPLE_RATE, SoundProduct,
        layered_music_header, layered_music_header_size, music_header, qoa, sound_header,
    };

    #[cfg(test)]
    mod tests {
        use super::table_slots;

        #[test]
        fn tables_start_at_the_default_and_grow_with_the_catalog() {
            assert_eq!(table_slots(1), 256);
            assert_eq!(table_slots(256), 320);
            assert_eq!(table_slots(269), 336);
            assert_eq!(table_slots(usize::MAX), usize::MAX);
        }
    }
}
pub mod animation;
pub mod breakable;
mod bytes;
mod container;
mod error;
mod font;
mod hash;
mod head;
pub mod ktx2;
pub mod layout;
pub mod lightmap_layout;
mod manifest;
mod material;
mod mesh;
mod products;
mod profile;
mod remote;
mod sheet;
mod store;

pub use bytes::ProductBytes;
#[cfg(target_arch = "wasm32")]
pub use error::BrowserTransportError;
pub use error::{AssetError, Unavailable};
pub use font::{FontProduct, FontStrike};
pub use hash::ContentHash;
pub use head::Head;
pub use ktx2::{Ktx2, Ktx2Format, Ktx2Level};
pub use manifest::{Manifest, ManifestEntry, nav_tile_name};
pub use material::{AlphaMode, MaterialSections, ModelMaterial, ModelMaterials, Sampling, Wrap};
pub use mesh::MeshProduct;
pub use products::Products;
pub use profile::{ProductKind, Profile, ProfileChoice, preferred_profiles};
#[cfg(target_arch = "wasm32")]
pub use remote::BrowserFetch;
pub use remote::{DevClient, Fetch, FetchReply, RemoteGeneration, portable_products};
pub use sheet::{SheetKind, SheetProduct};
pub use store::{AssetStore, HeadWatcher};
