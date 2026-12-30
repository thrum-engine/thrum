//! Ordered pieces of a joining player's profile. The save owner reassembles them.

pub(crate) const CHUNK: usize = 240;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Input {
    pub(crate) begin: u16,
    pub(crate) left: u16,
    pub(crate) pieces: Vec<Piece>,
}

impl Input {
    pub(crate) fn is_empty(&self) -> bool {
        self.begin == 0 && self.left == 0 && self.pieces.is_empty()
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Piece {
    pub(crate) seat: u8,
    pub(crate) total: u32,
    pub(crate) offset: u32,
    pub(crate) bytes: Vec<u8>,
}
