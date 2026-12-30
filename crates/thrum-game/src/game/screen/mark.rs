//! One detached picture held across a development rewind. The figures
//! are viewer state, not session history. No ring lease survives the mark.
pub(crate) struct Mark {
    pub(in crate::game) picture: crate::runtime::PublishedWorld,
    pub(in crate::game) tick: u64,
    pub(in crate::game) digest: u64,
    pub(in crate::game) observations: usize,
    pub(in crate::game) tool_hold: Option<bool>,
    /// The screen's clock, so that the same ticks draw the same pictures.
    pub(in crate::game) seconds: f64,
    pub(in crate::game) pending: Vec<super::super::observation::Observation>,
    /// The bodies of the figures, so that the turn from here looks the same each time.
    #[cfg(not(thrum_flat))]
    pub(in crate::game) bodies: super::super::figures::Bodies,
}
