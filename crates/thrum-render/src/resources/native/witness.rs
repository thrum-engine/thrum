//! Selection and observations for the native composition diagnostic.
//! Reports remain meaningful after the provider and its textures retire.

use super::NativeProviderReport;

/// Explicit diagnostic selection. Ordinary scenes leave this disabled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NativeWitness {
    /// No witness resources or commands.
    #[default]
    Off,
    /// Whole raw Metal encoder with a prepared WGSL twin.
    Metal,
    /// Prepared public-wgpu copy/select oracle.
    Wgsl,
    /// Forced optional-provider rejection; uses the already prepared WGSL twin.
    Rejected,
    /// Omission control: the native encoder records nothing.
    NoCommands,
    /// Omission control: native blits remain but the storage kernel is omitted.
    NoTile,
    /// Omission control: provider reset is omitted.
    NoReset,
    /// Omission control: read a preinitialized stale scene.
    StaleSource,
    /// Omission control: never advance the submitted history side.
    StaleHistory,
}

/// Provider outcomes, independent of world ticks and display presentation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeWitnessReport {
    /// Actual selected diagnostic.
    pub selection: NativeWitness,
    /// Encoded candidates.
    pub encoded: u64,
    /// Successfully submitted candidates.
    pub submitted: u64,
    /// Encoded candidates discarded before submission.
    pub discarded: u64,
    /// Encoded reset operations, including the first sample.
    pub resets: u64,
    /// Completed submitted candidates.
    pub completed: u64,
    /// Unique full-size output/history and optional stale-control bytes.
    pub resident_bytes: u64,
}

impl NativeWitnessReport {
    pub(crate) fn from_provider(
        report: NativeProviderReport,
        requested: NativeWitness,
        resident_bytes: u64,
    ) -> Self {
        let selection = if report.twin.is_some() {
            NativeWitness::Wgsl
        } else {
            requested
        };
        Self {
            selection,
            encoded: report.encoded,
            submitted: report.submitted,
            discarded: report.discarded,
            resets: if requested == NativeWitness::NoReset {
                0
            } else {
                report.resets
            },
            completed: report.completed,
            resident_bytes,
        }
    }
}
