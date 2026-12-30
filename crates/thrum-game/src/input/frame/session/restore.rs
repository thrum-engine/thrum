//! Compact restore pieces sent only by the listen host on the admitted clock.

use std::any::TypeId;

use smallvec::SmallVec;

use super::{ACTION_BYTES, RESTORE_PIECE, RESTORE_SCENE, SCENE_REQUEST, Sample};
use crate::{
    data::{
        ImageSource,
        value::{DecodeValue, Value, ValueRef},
    },
    input::orders::RestorePiece,
};

const PIECE_HEADER: usize = 2 + 4 + 4 + 1;

impl Sample {
    pub(crate) fn restore_piece(
        piece: &RestorePiece,
        max: usize,
        decoders: impl Iterator<Item = (&'static str, usize)>,
    ) -> Option<Self> {
        let (decoder, (_, limit)) = decoders
            .enumerate()
            .find(|(_, (name, _))| crate::names::presented(name) == piece.name)?;
        let slot = piece.slot.as_bytes();
        let size = PIECE_HEADER + slot.len() + piece.bytes.len();
        if size > max.min(ACTION_BYTES) || piece.total > limit {
            return None;
        }
        let mut bytes = SmallVec::with_capacity(size);
        bytes.extend_from_slice(&u16::try_from(decoder).ok()?.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(piece.total).ok()?.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(piece.offset).ok()?.to_le_bytes());
        bytes.push(u8::try_from(slot.len()).ok()?);
        bytes.extend_from_slice(slot);
        bytes.extend_from_slice(&piece.bytes);
        Some(Self {
            schema: RESTORE_PIECE,
            bytes,
            value: None,
        })
    }

    pub(crate) fn restore_scene(
        scene: &dyn Value,
        scenes: impl Iterator<Item = TypeId>,
    ) -> Option<Self> {
        Self::scene_action(RESTORE_SCENE, scene, scenes)
    }

    pub(crate) fn scene_request(
        scene: &dyn Value,
        scenes: impl Iterator<Item = TypeId>,
    ) -> Option<Self> {
        Self::scene_action(SCENE_REQUEST, scene, scenes)
    }

    fn scene_action(
        schema: u32,
        scene: &dyn Value,
        mut scenes: impl Iterator<Item = TypeId>,
    ) -> Option<Self> {
        let index = scenes.position(|id| id == scene.id())?;
        let mut bytes = thrum_core::profile::StateBytes::new(ACTION_BYTES);
        let index = u16::try_from(index).ok()?.to_le_bytes();
        bytes.record(|digest| {
            digest.bytes(&index);
            scene.encode_value(digest);
        });
        Some(Self {
            schema,
            bytes: SmallVec::from_vec(bytes.into_bytes()?),
            value: None,
        })
    }

    pub(crate) fn restore_room(slot: &str, budget: usize) -> usize {
        budget
            .min(ACTION_BYTES)
            .saturating_sub(PIECE_HEADER + slot.len())
    }

    pub(crate) fn wire_bytes(&self) -> usize {
        self.bytes.len() + 6
    }

    pub(crate) fn is_restore(&self) -> bool {
        matches!(self.schema, RESTORE_PIECE | RESTORE_SCENE)
    }

    pub(crate) fn admitted_restore_piece(
        &self,
        mut decoders: impl Iterator<Item = (&'static str, usize)>,
    ) -> Option<RestorePiece> {
        if self.schema != RESTORE_PIECE {
            return None;
        }
        let (header, tail) = self.bytes.split_at_checked(PIECE_HEADER)?;
        let index = u16::from_le_bytes(header[..2].try_into().ok()?);
        let (name, limit) = decoders.nth(usize::from(index))?;
        let total = u32::from_le_bytes(header[2..6].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(header[6..10].try_into().ok()?) as usize;
        let (slot, content) = tail.split_at_checked(usize::from(header[10]))?;
        let slot = std::str::from_utf8(slot).ok()?;
        if total > limit
            || content.is_empty()
            || offset.checked_add(content.len())? > total
            || slot.is_empty()
            || slot.len() > 64
            || !slot
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return None;
        }
        Some(RestorePiece {
            name: crate::names::presented(name).into_owned(),
            slot: slot.into(),
            total,
            offset,
            bytes: content.to_vec(),
        })
    }

    pub(crate) fn admitted_restore_scene(
        &self,
        readers: impl Iterator<Item = DecodeValue>,
        content: &dyn ImageSource,
    ) -> Option<ValueRef> {
        if self.schema != RESTORE_SCENE {
            return None;
        }
        self.decode_scene(readers, content)
    }

    pub(crate) fn admitted_scene_request(
        &self,
        readers: impl Iterator<Item = DecodeValue>,
        content: &dyn ImageSource,
    ) -> Option<ValueRef> {
        if self.schema != SCENE_REQUEST {
            return None;
        }
        self.decode_scene(readers, content)
    }

    fn decode_scene(
        &self,
        mut readers: impl Iterator<Item = DecodeValue>,
        content: &dyn ImageSource,
    ) -> Option<ValueRef> {
        let (index, bytes) = self.bytes.split_at_checked(2)?;
        let reader = readers.nth(usize::from(u16::from_le_bytes(index.try_into().ok()?)))?;
        reader(bytes, content).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{DecodeValue, RestorePiece, Sample, TypeId};
    use crate::data::value::decode;

    #[test]
    fn a_piece_names_the_declared_decoder_and_obeys_both_limits() {
        let piece = RestorePiece {
            name: "Save".into(),
            slot: "a_1".into(),
            total: 7,
            offset: 5,
            bytes: vec![10, 11],
        };
        let readers = [("Other", 100), ("Save", 7)];
        let encoded = Sample::restore_piece(&piece, 16, readers.into_iter()).unwrap();
        assert_eq!(encoded.schema, 7);
        assert_eq!(
            encoded.bytes.as_slice(),
            &[1, 0, 7, 0, 0, 0, 5, 0, 0, 0, 3, b'a', b'_', b'1', 10, 11]
        );
        assert!(encoded.admitted_restore_piece(readers.into_iter()) == Some(piece.clone()));
        assert!(Sample::restore_piece(&piece, 15, readers.into_iter()).is_none());
        let smaller = [("Other", 100), ("Save", 6)];
        assert!(Sample::restore_piece(&piece, 16, smaller.into_iter()).is_none());
        assert!(
            encoded
                .admitted_restore_piece(smaller.into_iter())
                .is_none()
        );
        assert!(
            encoded
                .admitted_restore_piece(readers.into_iter().take(1))
                .is_none()
        );
    }

    #[test]
    fn a_request_cannot_be_used_as_a_restore_destination() {
        let scenes = [TypeId::of::<u8>(), TypeId::of::<u16>()];
        let readers: [DecodeValue; 2] = [decode::<u8>, decode::<u16>];
        let source = crate::content::Catalog::default();
        let request = Sample::scene_request(&13_u16, scenes.into_iter()).unwrap();
        let restore = Sample::restore_scene(&13_u16, scenes.into_iter()).unwrap();
        assert_eq!((request.schema, restore.schema), (11, 8));
        assert_eq!(request.bytes.as_slice(), &[1, 0, 13, 0]);
        assert_eq!(request.bytes, restore.bytes);
        assert!(
            request
                .admitted_restore_scene(readers.into_iter(), &source)
                .is_none()
        );
        assert!(
            restore
                .admitted_scene_request(readers.into_iter(), &source)
                .is_none()
        );
        assert!(
            restore
                .admitted_restore_scene(readers.into_iter().take(1), &source)
                .is_none()
        );
        for scene in [
            request.admitted_scene_request(readers.into_iter(), &source),
            restore.admitted_restore_scene(readers.into_iter(), &source),
        ] {
            assert_eq!(scene.unwrap().any().downcast_ref::<u16>(), Some(&13));
        }
    }
}
