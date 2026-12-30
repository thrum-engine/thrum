use crate::profile::{Digest, StateBytes, StateDecode, StateDecodeError, StateEncode, StateReader};
use crate::sim::{
    column_world::image::ImageDirectory,
    image::{Encoding, HEADER_BYTES, LENGTH_AT, MAGIC, RUNS, RuleSetIdentity, WorldImageError},
};

use super::{GameRuntime, TickGame};

impl<G: TickGame> GameRuntime<G> {
    /// Write this committed endpoint into a reusable buffer. The image contains
    /// the digest inputs, including each column before its digest is folded.
    ///
    /// # Errors
    /// A component has no portable codec. The output is unchanged on refusal.
    ///
    /// # Panics
    /// A tick previously unwound while committing.
    pub fn write_world_image(
        &self,
        identity: RuleSetIdentity,
        resources: &impl StateDecode,
        output: &mut Vec<u8>,
    ) -> Result<(), WorldImageError> {
        self.assert_usable();
        self.world.image_schema().map_err(WorldImageError::Schema)?;
        output.clear();
        let mut buffer = StateBytes::new(usize::MAX);
        buffer.bytes = std::mem::take(output);
        self.encode_world_image(identity, &mut buffer, |sink| resources.encode(sink))?;
        *output = buffer.bytes;
        Ok(())
    }

    /// Write this committed endpoint into bounded state storage.
    ///
    /// # Errors
    /// A component has no portable codec or the image exceeds the destination limit.
    ///
    /// # Panics
    /// A tick previously unwound while committing.
    pub fn write_bounded_world_image(
        &self,
        identity: RuleSetIdentity,
        resources: &impl StateDecode,
        output: &mut StateBytes,
    ) -> Result<(), WorldImageError> {
        self.write_world_image_with(identity, output, |sink| resources.encode(sink))
    }

    /// Write a bounded image using a contextual codec for game-owned state.
    ///
    /// # Errors
    /// The registered columns lack a codec or the output is too large.
    ///
    /// # Panics
    /// A tick previously unwound while committing.
    pub fn write_world_image_with(
        &self,
        identity: RuleSetIdentity,
        output: &mut StateBytes,
        encode: impl FnOnce(&mut Digest<'_>),
    ) -> Result<(), WorldImageError> {
        self.assert_usable();
        self.world.image_schema().map_err(WorldImageError::Schema)?;
        output.bytes.clear();
        output.overflowed = false;
        self.encode_world_image(identity, output, encode)
    }

    fn encode_world_image(
        &self,
        identity: RuleSetIdentity,
        output: &mut StateBytes,
        encode: impl FnOnce(&mut Digest<'_>),
    ) -> Result<(), WorldImageError> {
        let encoding = self.world.image_encoding();
        output.append(match encoding {
            Encoding::Canonical => &MAGIC,
            Encoding::Runs => &RUNS,
        });
        output.append(&identity.0);
        output.append(&0_u64.to_le_bytes());
        let mut sink = Digest::record(output);
        self.tick.encode(&mut sink);
        self.world.encode_image(&mut sink, encoding);
        encode(&mut sink);
        if output.overflowed {
            return Err(WorldImageError::Size);
        }
        let payload = u64::try_from(output.len() - HEADER_BYTES).expect("image size fits u64");
        output.bytes[LENGTH_AT..HEADER_BYTES].copy_from_slice(&payload.to_le_bytes());
        Ok(())
    }

    /// The heap that an image of this world takes for its capacity alone, however few entities it holds.
    ///
    /// Whoever restores an image that it made itself adds this to its limit, so that a world of many places is not
    /// refused for being roomy.
    #[must_use]
    pub fn image_storage(&self) -> usize {
        self.world.image_storage()
    }

    /// Install a complete image in an unseeded runtime before publishing its
    /// first endpoint. Use a new world epoch when constructing that runtime.
    /// Publish the installed endpoint with `publish_initial` before stepping.
    ///
    /// The limit independently caps the input size and the aggregate heap
    /// allocation of decoding, including temporary columns. Game codecs must
    /// charge any allocations they make against that same budget.
    ///
    /// # Errors
    /// Byte, schema, rule-set or limit validation failed, or the runtime has
    /// already holds a world. Neither world nor resources are changed on refusal.
    pub fn restore_world_image<R: StateDecode>(
        &mut self,
        identity: RuleSetIdentity,
        resources: &mut R,
        bytes: &[u8],
        byte_limit: usize,
    ) -> Result<(), WorldImageError> {
        let decoded = self.restore_world_image_with(identity, bytes, byte_limit, |_, reader| {
            let state = R::decode(reader)?;
            if !state.is_finite() {
                return Err(StateDecodeError::Invalid);
            }
            Ok(state)
        })?;
        *resources = decoded;
        Ok(())
    }

    /// Install an image with a contextual decoder, sharing the core decode
    /// budget with the game. The decoder sees the image tick and validates the
    /// game state before any columns are installed.
    ///
    /// # Errors
    /// A decoder, identity, limit or destination check failed. The runtime
    /// is unchanged on refusal.
    pub fn restore_world_image_with<R>(
        &mut self,
        identity: RuleSetIdentity,
        bytes: &[u8],
        byte_limit: usize,
        decode: impl FnOnce(u64, &mut StateReader<'_>) -> Result<R, StateDecodeError>,
    ) -> Result<R, WorldImageError> {
        let reader = StateReader::new(bytes, byte_limit)?;
        self.restore_world_image_checked(identity, reader, |tick, input, _| decode(tick, input))
    }

    /// Decode from an already bounded reader with its own catalogs. The callback
    /// checks every reference against the incoming directory before installation.
    ///
    /// # Errors
    /// A refusal leaves the destination unseeded, including its tick and free list.
    pub fn restore_world_image_checked<R>(
        &mut self,
        identity: RuleSetIdentity,
        mut reader: StateReader<'_>,
        decode: impl FnOnce(
            u64,
            &mut StateReader<'_>,
            ImageDirectory<'_>,
        ) -> Result<R, StateDecodeError>,
    ) -> Result<R, WorldImageError> {
        if self.initial_published || self.tick != 0 || self.world.len() != 0 {
            return Err(WorldImageError::Destination);
        }
        let encoding = match reader.read::<8>()? {
            MAGIC => Encoding::Canonical,
            RUNS => Encoding::Runs,
            _ => return Err(StateDecodeError::Invalid.into()),
        };
        if reader.read::<32>()? != identity.0 {
            return Err(WorldImageError::RuleSet);
        }
        let payload = u64::decode(&mut reader)?;
        if payload == 0 || usize::try_from(payload).ok() != Some(reader.remaining()) {
            return Err(StateDecodeError::Invalid.into());
        }
        let tick = u64::decode(&mut reader)?;
        let world = self.world.decode_image(&mut reader, tick, encoding)?;
        let decoded_resources = decode(tick, &mut reader, world.directory())?;
        if !reader.is_finished() {
            return Err(StateDecodeError::Invalid.into());
        }
        self.world.install_image(world);
        self.tick = tick;
        Ok(decoded_resources)
    }
}
