use std::{any::Any, sync::Arc};

/// Failure to decode canonical authority bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateDecodeError {
    /// The input ended before the complete value.
    Truncated,
    /// A value was outside its canonical range or failed validation.
    Invalid,
    /// The encoded input or temporary storage exceeds the caller's limit.
    Limit,
}

impl std::fmt::Display for StateDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Truncated => "truncated authority bytes",
            Self::Invalid => "invalid authority value",
            Self::Limit => "authority byte limit exceeded",
        })
    }
}

impl std::error::Error for StateDecodeError {}

/// Cursor over bounded authority bytes. Codecs that allocate temporary or
/// retained heap storage must charge its complete size before allocation.
pub struct StateReader<'a> {
    bytes: &'a [u8],
    budget: usize,
    beside: smallvec::SmallVec<[Arc<dyn Any + Send + Sync>; 2]>,
}

impl<'a> StateReader<'a> {
    /// Create a reader with a bound on both input and requested temporary memory.
    ///
    /// # Errors
    /// The input already exceeds the bound.
    pub fn new(bytes: &'a [u8], budget: usize) -> Result<Self, StateDecodeError> {
        if bytes.len() > budget {
            return Err(StateDecodeError::Limit);
        }
        Ok(Self {
            bytes,
            budget,
            beside: smallvec::SmallVec::new(),
        })
    }

    /// Hand it what the bytes only name, such as the shapes of a game's models by their numbers.
    /// A codec asks for that by its type, since it may keep nothing of its own.
    /// Replacing the catalog of one type keeps every unrelated catalog in scope.
    pub fn give(&mut self, beside: Arc<dyn Any + Send + Sync>) {
        let kind = beside.as_ref().type_id();
        if let Some(slot) = self
            .beside
            .iter_mut()
            .find(|value| value.as_ref().type_id() == kind)
        {
            *slot = beside;
        } else {
            self.beside.push(beside);
        }
    }

    /// What it was given, if that is a `T`.
    #[must_use]
    pub fn given<T: 'static>(&self) -> Option<&T> {
        self.beside.iter().find_map(|value| value.downcast_ref())
    }

    /// Read a fixed-width field and advance the cursor.
    ///
    /// # Errors
    /// The input has fewer than N bytes remaining.
    pub fn read<const N: usize>(&mut self) -> Result<[u8; N], StateDecodeError> {
        let (value, rest) = self
            .bytes
            .split_first_chunk()
            .ok_or(StateDecodeError::Truncated)?;
        self.bytes = rest;
        Ok(*value)
    }

    /// Borrow and consume a variable-width field without allocating.
    ///
    /// # Errors
    /// The input has fewer than `count` bytes remaining.
    pub fn read_slice(&mut self, count: usize) -> Result<&'a [u8], StateDecodeError> {
        let (value, rest) = self
            .bytes
            .split_at_checked(count)
            .ok_or(StateDecodeError::Truncated)?;
        self.bytes = rest;
        Ok(value)
    }

    /// Charge a prospective allocation including its elements but excluding allocator overhead.
    ///
    /// # Errors
    /// The allocation would exceed the total heap budget for the decode.
    pub fn charge_allocation(&mut self, bytes: usize) -> Result<(), StateDecodeError> {
        self.budget = self
            .budget
            .checked_sub(bytes)
            .ok_or(StateDecodeError::Limit)?;
        Ok(())
    }

    /// The original slice yet to be decoded. Compare its length before and
    /// after reading a record to retain just that record's validated bytes.
    #[must_use]
    pub const fn unread(&self) -> &'a [u8] {
        self.bytes
    }

    /// The remaining limit for a checked record that will be read again.
    #[must_use]
    pub const fn remaining_budget(&self) -> usize {
        self.budget
    }

    /// Whether the caller has consumed exactly one complete payload.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.bytes.is_empty()
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len()
    }
}
