//! Device requests shared by the first canvas and every replacement.

use std::{error::Error, fmt};

use crate::GameError;
use thrum_render::{
    capabilities::{HardwareLaunchError, SurfaceConfigError},
    runtime::FrameError,
};

/// Failure while starting or driving a hosted browser game.
#[derive(Debug)]
pub enum WebHostError {
    /// The browser canvas could not be turned into a graphics surface.
    Surface(wgpu::CreateSurfaceError),
    /// The browser device recipe could not open a compatible device.
    Device(HardwareLaunchError),
    /// The surface offers no compatible SDR canvas configuration.
    CanvasConfiguration,
    /// The device refused to configure the canvas surface.
    Configure(SurfaceConfigError),
    /// The game could not prepare its runtime.
    Prepare(GameError),
    /// The game refused presentation edits.
    Edit(GameError),
    /// The world refused a pause or resume.
    Lifecycle(GameError),
    /// A browser frame could not advance or present.
    Frame(FrameError),
    /// The browser timestamp cannot be represented on the page clock.
    Timestamp(&'static str),
    /// Graphics replacement was requested while the device is healthy.
    DeviceAvailable,
    /// A replacement is already being prepared.
    RecoveryPending,
    /// All graphics generation identifiers have been used.
    GenerationExhausted,
}

impl fmt::Display for WebHostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Surface(error) => error.fmt(formatter),
            Self::Configure(error) => error.fmt(formatter),
            Self::Prepare(error) | Self::Edit(error) | Self::Lifecycle(error) => {
                error.fmt(formatter)
            }
            Self::Frame(error) => error.fmt(formatter),
            Self::Device(error) => error.fmt(formatter),
            Self::CanvasConfiguration => {
                formatter.write_str("no compatible SDR canvas configuration")
            }
            Self::Timestamp(message) => formatter.write_str(message),
            Self::DeviceAvailable => formatter.write_str("graphics device is still available"),
            Self::RecoveryPending => formatter.write_str("graphics recovery is already preparing"),
            Self::GenerationExhausted => formatter.write_str("graphics generation exhausted"),
        }
    }
}

impl Error for WebHostError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Surface(error) => Some(error),
            Self::Configure(error) => Some(error),
            Self::Device(error) => Some(error),
            Self::Prepare(error) | Self::Edit(error) | Self::Lifecycle(error) => Some(error),
            Self::Frame(error) => Some(error),
            _ => None,
        }
    }
}

/// What a hosted game asks of every device the shell opens: the first, each replacement and
/// each retry. The default is today's portable request with nothing removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeviceOptions {
    /// Also ask for the adapter's ASTC and BC texture compression, so cooked textures can use
    /// a compressed profile. The recipe retries once without it if it alone stops the open.
    pub compressed_textures: bool,
    /// Features removed from the recipe, for qualification.
    pub remove_features: wgpu::Features,
    /// Whether the first picture waits for every pipeline that was asked for. A driver that counts pictures
    /// wants that. A visitor waits only for those that the picture draws with, and the others are compiled
    /// while he plays.
    pub every_pipeline_first: bool,
}

impl DeviceOptions {
    /// Opt into compressed textures, or not.
    #[must_use]
    pub const fn compressed_textures(compressed_textures: bool) -> Self {
        Self {
            compressed_textures,
            remove_features: wgpu::Features::empty(),
            every_pipeline_first: true,
        }
    }

    /// Show the first picture as soon as what it draws with is compiled.
    #[must_use]
    pub const fn soon() -> Self {
        Self {
            compressed_textures: false,
            remove_features: wgpu::Features::empty(),
            every_pipeline_first: false,
        }
    }
}

impl Default for DeviceOptions {
    fn default() -> Self {
        Self::compressed_textures(false)
    }
}
