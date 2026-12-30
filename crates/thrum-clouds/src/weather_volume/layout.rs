//! Storage word and fixed offsets shared by the volume readers and writers.
pub(crate) type Word = [u32; 4];

pub(super) const MAX_LEVELS: usize = 8;
pub(super) const VIEW_HEADER_WORDS: usize = 1 + 3 * MAX_LEVELS;
pub(super) const FAR_HEADER_WORDS: usize = 4;
pub(super) const VIEW_FIXED_WORDS: usize = VIEW_HEADER_WORDS + 1 + FAR_HEADER_WORDS;
