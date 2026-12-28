use crate::{AssetError, ContentHash, ManifestEntry, ProductBytes, Profile, RemoteGeneration};
#[cfg(not(target_arch = "wasm32"))]
use crate::{AssetStore, Manifest};

/// Product bytes from a mapped store or a fetched generation.
#[derive(Clone, Copy)]
pub enum Products<'a> {
    #[cfg(not(target_arch = "wasm32"))]
    /// The immutable manifest selected by a store's publication record.
    Store(&'a AssetStore, &'a Manifest),
    /// A generation fetched and verified by the remote client.
    Remote(&'a RemoteGeneration),
}

impl<'a> Products<'a> {
    /// Portable binding, including a product the client has yet to fetch.
    pub fn portable_hash(self, name: &str) -> Option<ContentHash> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Store(_, manifest) => manifest.resolve(name, &[Profile::Portable]),
            Self::Remote(generation) => generation.manifest().resolve(name, &[Profile::Portable]),
        }
        .map(|entry| entry.product)
    }
    /// First available product in preference order.
    pub fn resolve(self, name: &str, preferences: &[Profile]) -> Option<ManifestEntry<'a>> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Store(_, manifest) => manifest.resolve(name, preferences),
            Self::Remote(generation) => generation.resolve(name, preferences),
        }
    }

    /// Borrow or map product bytes by content address.
    ///
    /// # Errors
    /// The product is missing or could not be mapped.
    pub fn map(self, hash: &ContentHash) -> Result<ProductBytes, AssetError> {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Self::Store(store, _) => store.map(hash),
            Self::Remote(generation) => generation
                .product(hash)
                .ok_or(AssetError::Malformed("product not fetched")),
        }
    }
}
