//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! V1 GPU execution foundations. The platform owns one device and queue; this
//! crate prepares resources and encodes work using that device. Its bounded
//! frame runtime coordinates submission; features never create another device
//! or submit independent work. Compile graphs at setup or
//! configuration/generation changes, retain their plans, then reuse per frame.
//! Timestamp resolve/readback is a later host submission after a nonblocking
//! completion callback; it never waits in the frame encode/submit path.
//! The synthetic lit output is diagnostic, not a complete clustered/CSM scene
//! or a cooked-content readiness claim.

// Rustdoc follows Send and Sync through the device and its pipeline layouts.
#![cfg_attr(doc, recursion_limit = "256")]
// What only 3D scenes reach is left out of a 2D game's export, and is no fault here.
#![cfg_attr(
    thrum_flat,
    expect(
        dead_code,
        reason = "a canvas has no consumers of 3D preparation policy"
    )
)]

pub mod abi;
pub mod atmosphere;
mod attribution;
pub mod binding;
pub mod capabilities;
pub mod cloud_sea;
pub mod contribution;
pub mod device;
pub mod drawn3d;
pub mod error;
pub mod extract;
mod features;
pub mod frame;
pub mod governor;
pub mod graph;
mod graph_record;
pub mod history;
pub mod hook;
#[cfg(any(live_shaders, test))]
mod joined_text;
mod light_group;
mod lighting;
#[cfg(live_shaders)]
pub use device::live_shaders;
pub mod look;
pub mod memory;
pub mod monitor;
mod pass_key;
pub mod pick;
pub mod present;
pub mod products;
#[cfg(feature = "weather")]
pub mod rain;
mod records;
#[doc(hidden)]
pub mod registry_audit;
pub mod render_config;
mod resources;
pub mod runtime;
mod runtime_entry;
mod runtime_host;
mod shader_constants;
mod shaders;
pub mod solid;
pub mod sprite;
#[doc(hidden)]
pub use records::{RecordLayout, RecordMember, RecordScalar};
#[doc(hidden)]
pub use registry_audit::layouts::layouts as record_layouts;
pub use registry_audit::programs::{composed_source, composed_sources};
#[doc(hidden)]
pub use render_config::SceneShaderConfig;
mod command_recording;
pub mod sun_path;
pub mod synthetic;
#[cfg(test)]
mod test_device;
#[cfg(test)]
mod timestamp_permit;
pub mod timing;
mod visibility;
pub mod wetness;

mod shared_gpu;
pub(crate) use shared_gpu::SharedGpu;
