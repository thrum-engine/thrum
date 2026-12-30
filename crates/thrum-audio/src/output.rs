//! Sound output lifecycle and the native Apple output.

mod status;
pub use status::{OutputError, OutputState};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use apple::{AppleOutput, OutputFormat, OutputInfo, OutputMode, Pull, Tap};
