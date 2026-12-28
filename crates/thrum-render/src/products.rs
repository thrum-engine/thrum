//! A device and its remote readers agree on one product selection.
//! Neither a sheet reader nor a browser shell needs a mesh loader to make this choice.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use thrum_asset::{Ktx2Format, Profile, RemoteGeneration};

/// Where cooked products come from.
#[derive(Clone, Debug)]
pub enum CookedSource {
    /// Store root written by the cooker, followed by a loader thread.
    Store(PathBuf),
    /// Generations already fetched from a dev server, prepared without a thread.
    Remote(RemoteFeed),
}

/// Newest fetched generation for a [`CookedSource::Remote`]; clones share it.
#[derive(Clone, Debug)]
pub struct RemoteFeed(Arc<Mutex<(u64, Arc<RemoteGeneration>)>>);

impl RemoteFeed {
    /// Newest verified generation, for initial scene row preparation.
    pub fn generation(&self) -> Option<Arc<RemoteGeneration>> {
        self.latest().map(|(_, generation)| generation)
    }
    /// A feed starting at `generation`.
    pub fn new(generation: RemoteGeneration) -> Self {
        Self(Arc::new(Mutex::new((0, Arc::new(generation)))))
    }

    /// Replace the newest generation; the contribution stages it at its next upload. A
    /// generation fetched for an older device generation than the newest one held (a late
    /// response from before a device replacement) is refused, as [`Self::try_publish`] says.
    pub fn publish(&self, generation: RemoteGeneration) {
        self.try_publish(generation);
    }

    /// [`Self::publish`], returning `false` when the generation was refused because it was
    /// fetched for an older device generation than the newest one held.
    pub fn try_publish(&self, generation: RemoteGeneration) -> bool {
        let Ok(mut latest) = self.0.lock() else {
            return false;
        };
        let device = |generation: &RemoteGeneration| {
            generation
                .choice()
                .map(thrum_asset::ProfileChoice::generation)
        };
        if device(&generation) < device(&latest.1) {
            return false;
        }
        *latest = (latest.0 + 1, Arc::new(generation));
        true
    }

    /// Sequence number and immutable generation from the same publication.
    pub fn latest(&self) -> Option<(u64, Arc<RemoteGeneration>)> {
        self.0
            .lock()
            .ok()
            .map(|latest| (latest.0, Arc::clone(&latest.1)))
    }
}

impl From<PathBuf> for CookedSource {
    fn from(store: PathBuf) -> Self {
        Self::Store(store)
    }
}

/// Device texture format of a KTX2 product format.
pub fn wgpu_format(format: Ktx2Format) -> wgpu::TextureFormat {
    use wgpu::{AstcBlock, AstcChannel, TextureFormat};
    match format {
        Ktx2Format::R8Unorm => TextureFormat::R8Unorm,
        Ktx2Format::Rgba8Unorm => TextureFormat::Rgba8Unorm,
        Ktx2Format::Rgba8Srgb => TextureFormat::Rgba8UnormSrgb,
        Ktx2Format::Bc4Unorm => TextureFormat::Bc4RUnorm,
        Ktx2Format::Bc7Unorm => TextureFormat::Bc7RgbaUnorm,
        Ktx2Format::Bc7Srgb => TextureFormat::Bc7RgbaUnormSrgb,
        Ktx2Format::Astc4x4Unorm => TextureFormat::Astc {
            block: AstcBlock::B4x4,
            channel: AstcChannel::Unorm,
        },
        Ktx2Format::Astc4x4Srgb => TextureFormat::Astc {
            block: AstcBlock::B4x4,
            channel: AstcChannel::UnormSrgb,
        },
    }
}

/// Texture profiles in preference order: ASTC on Apple GPUs, BC7 elsewhere, portable last.
pub fn texture_profiles(features: wgpu::Features) -> Vec<Profile> {
    product_profiles(thrum_asset::ProductKind::Texture, features)
}

/// The ordered profiles device `generation` samples, from its enabled `features` and an explicit
/// texture `preference`. This is the one calculation: give the same choice to
/// `thrum_asset::DevClient::choose` before fetching, and the cooked loader of that device
/// generation binds exactly the products the client fetched.
pub fn profile_choice(
    generation: u64,
    features: wgpu::Features,
    preference: Option<&[Profile]>,
) -> thrum_asset::ProfileChoice {
    thrum_asset::ProfileChoice::new(
        generation,
        features.contains(wgpu::Features::TEXTURE_COMPRESSION_ASTC),
        features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
        features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC_SLICED_3D),
        preference,
    )
}

/// Volume profiles: BC4 where sliced-3D BC is supported, else R8.
pub fn volume_profiles(features: wgpu::Features) -> Vec<Profile> {
    product_profiles(thrum_asset::ProductKind::Volume, features)
}

fn product_profiles(kind: thrum_asset::ProductKind, features: wgpu::Features) -> Vec<Profile> {
    thrum_asset::preferred_profiles(
        kind,
        features.contains(wgpu::Features::TEXTURE_COMPRESSION_ASTC),
        features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
        features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC_SLICED_3D),
    )
}

/// Check product shape, device limits and enabled compression before making a texture.
/// # Errors
/// The product cannot be sampled in this role on the selected device.
pub fn check_texture(
    device: &wgpu::Device,
    product: &thrum_asset::Ktx2,
    volume: bool,
    sheet: bool,
) -> Result<(), thrum_asset::AssetError> {
    let wrong_kind =
        || thrum_asset::AssetError::Malformed("texture dimension does not match its use");
    if product.is_3d() != volume || (!sheet && product.array_layers() > 1) {
        return Err(wrong_kind());
    }
    let base = product.levels()[0];
    let limits = device.limits();
    let limit = if volume {
        limits.max_texture_dimension_3d
    } else {
        limits.max_texture_dimension_2d
    };
    if base.width.max(base.height).max(base.depth) > limit {
        return Err(thrum_asset::AssetError::UnsupportedTexture(
            "extent exceeds this device's texture limit",
        ));
    }
    if product.array_layers() > limits.max_texture_array_layers {
        return Err(thrum_asset::AssetError::UnsupportedTexture(
            "sheet page count exceeds this device's texture array limit",
        ));
    }
    if !device
        .features()
        .contains(wgpu_format(product.format()).required_features())
    {
        return Err(thrum_asset::AssetError::UnsupportedTexture(
            "format not enabled on this device",
        ));
    }
    Ok(())
}
