//! Which endpoint may speak for a match, and the measurements from its link.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::game) enum Access {
    Solo,
    MatchListenHost,
    MatchHeadlessHost,
    MatchGuest { windowed_host: bool },
}

#[derive(Clone, Debug)]
pub(in crate::game) struct PeerNetworkSnapshot {
    pub(in crate::game) seat: Option<usize>,
    pub(in crate::game) link_id: u64,
    pub(in crate::game) rtt_ms: f64,
    pub(in crate::game) loss_rate: f64,
    pub(in crate::game) delay_ms: u64,
    pub(in crate::game) jitter_ms: u64,
    pub(in crate::game) loss_ppm: u32,
}

#[derive(Clone, Debug)]
pub(in crate::game) struct MatchNetworkState {
    pub(in crate::game) delay_ms: u64,
    pub(in crate::game) jitter_ms: u64,
    pub(in crate::game) loss_ppm: u32,
    pub(in crate::game) pending_recondition:
        Option<(Option<usize>, thrum_transport::memory::Conditioner)>,
    pub(in crate::game) rtt_ms: f64,
    pub(in crate::game) loss_rate: f64,
    pub(in crate::game) ticks_ahead: u64,
    pub(in crate::game) corrections: u64,
    /// What the screen told of a tick that then came out otherwise.
    pub(in crate::game) taken_back: u64,
    /// Whether the whole world is played ahead of the host, and the reason in words.
    pub(in crate::game) whole: bool,
    pub(in crate::game) why: String,
    pub(in crate::game) peers: Vec<PeerNetworkSnapshot>,
}

impl Default for MatchNetworkState {
    fn default() -> Self {
        Self {
            delay_ms: 0,
            jitter_ms: 0,
            loss_ppm: 0,
            pending_recondition: None,
            rtt_ms: 0.0,
            loss_rate: 0.0,
            ticks_ahead: 0,
            corrections: 0,
            taken_back: 0,
            whole: false,
            why: String::new(),
            peers: Vec::new(),
        }
    }
}
