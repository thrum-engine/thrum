//! Stable names of contacting partners and their sub-shapes.
use thrum_core::StableId;

/// The interacting partner of body `a` in a partner-level contact or sensor event.
///
/// Canonical order places [`Self::Body`] (ordered by `StableId`) before [`Self::LevelPiece`]
/// (ordered by `u64` piece identity).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ContactPartner {
    /// Another body (`a < b`).
    Body(StableId),
    /// One `FixedLevel` piece, identified by its `u64` piece identity.
    LevelPiece(u64),
}

/// The second sub-shape in a [`ContactKey`].
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ContactTarget {
    /// Part `part_a` of body `a` against part `part_b` of body `b` (`a < b`).
    BodyPart {
        /// Greater body identity.
        b: StableId,
        /// Part identity on body `a`.
        part_a: u32,
        /// Part identity on body `b`.
        part_b: u32,
    },
    /// Part `part` of body `a` against primitive `primitive` of `FixedLevel` piece `piece`.
    LevelPrimitive {
        /// `FixedLevel` piece identity.
        piece: u64,
        /// Part identity on body `a`.
        part: u32,
        /// Primitive identity within the piece (`u32::MAX` for a solid box).
        primitive: u32,
    },
}

/// Canonical sub-shape key for a contact manifold in [`crate::Contacts`].
///
/// Ordered by `(a, partner, sub-shape)` so all entries for one partner are contiguous and
/// canonical regardless of body or part insertion order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ContactKey {
    /// Primary body identity (lesser `StableId` for body-body pairs).
    pub a: StableId,
    /// Sub-shape target on the partner.
    pub target: ContactTarget,
}

impl ContactKey {
    /// Key for a body-part vs body-part pair (`a < b`).
    #[must_use]
    pub const fn body_part(a: StableId, part_a: u32, b: StableId, part_b: u32) -> Self {
        Self {
            a,
            target: ContactTarget::BodyPart { b, part_a, part_b },
        }
    }

    /// Key for a body-part vs `FixedLevel` primitive pair.
    #[must_use]
    pub const fn level_primitive(a: StableId, part: u32, piece: u64, primitive: u32) -> Self {
        Self {
            a,
            target: ContactTarget::LevelPrimitive {
                piece,
                part,
                primitive,
            },
        }
    }

    /// The partner-level `(a, partner)` identity that owns this sub-shape entry.
    #[must_use]
    pub const fn partner(self) -> (StableId, ContactPartner) {
        let partner = match self.target {
            ContactTarget::BodyPart { b, .. } => ContactPartner::Body(b),
            ContactTarget::LevelPrimitive { piece, .. } => ContactPartner::LevelPiece(piece),
        };
        (self.a, partner)
    }
}
