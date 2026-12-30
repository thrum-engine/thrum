use thrum_render::runtime::FrameError;

/// A rejected GPU product configuration.
#[derive(Debug)]
pub enum Error {
    /// The presentation mailbox is unavailable.
    InputUnavailable,
    /// Invalid CPU weather data.
    Model(thrum_cloud_model::Error),
    /// An authored dimension or precision range is unsupported.
    Unsupported(&'static str),
    /// The prepared device has insufficient capacity for a cloud product.
    DeviceLimit(&'static str),
    /// A shade was made from other weather than the game's field. It names what differs.
    Disagrees(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InputUnavailable => f.write_str("cloud presentation mailbox is unavailable"),
            Self::Model(error) => write!(f, "cloud model: {error}"),
            Self::Unsupported(reason) | Self::DeviceLimit(reason) => {
                write!(f, "cloud GPU product: {reason}")
            }
            Self::Disagrees(what) => write!(
                f,
                "the shade and the game's cloud field have a different {what}: make both from one"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Model(error) => Some(error),
            Self::Unsupported(_)
            | Self::DeviceLimit(_)
            | Self::Disagrees(_)
            | Self::InputUnavailable => None,
        }
    }
}

pub(crate) fn frame_prepare_error(error: &Error) -> FrameError {
    match error {
        Error::DeviceLimit(_) => FrameError::ContributionDeviceLimit(error.to_string()),
        Error::Model(_) | Error::Unsupported(_) | Error::Disagrees(_) => {
            FrameError::Scene(error.to_string())
        }
        Error::InputUnavailable => FrameError::InvalidState("cloud mailbox unavailable"),
    }
}
