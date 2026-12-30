//! Portable rule arithmetic and canonical authority encoding.

mod lanes;
mod number;
mod reader;
pub(crate) mod runs;
mod turn;
pub use lanes::{Four, Mask};
pub use number::{Number, Vector, sum_of_products};
pub use reader::{StateDecodeError, StateReader};
pub use turn::{
    direction_turn, normalize_turn, rotate_horizontal, rotate_vector, rotation_vectors,
};

#[cfg(test)]
mod tests;

/// A bounded destination for canonical state encoding.
#[derive(Debug)]
pub struct StateBytes {
    pub(crate) bytes: Vec<u8>,
    pub(crate) limit: usize,
    pub(crate) overflowed: bool,
}

impl StateBytes {
    /// Run a canonical encoding into this bounded destination.
    pub fn record(&mut self, encode: impl FnOnce(&mut Digest<'_>)) {
        encode(&mut Digest::record(self));
    }

    /// Start with an empty destination that may retain at most `limit` bytes.
    pub fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            overflowed: false,
        }
    }

    /// Number of bytes retained so far.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether the destination holds zero bytes.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Append bytes. Once the limit is exceeded, subsequent writes are ignored
    /// and the partial encoding cannot be taken as a complete result.
    pub fn append(&mut self, bytes: &[u8]) {
        if self.overflowed || bytes.len() > self.limit - self.bytes.len() {
            self.overflowed = true;
            return;
        }
        let end = self.bytes.len() + bytes.len();
        if end > self.bytes.capacity() {
            let capacity = self
                .bytes
                .capacity()
                .saturating_mul(2)
                .max(end)
                .min(self.limit);
            self.bytes.reserve_exact(capacity - self.bytes.len());
        }
        self.bytes.extend_from_slice(bytes);
    }

    /// Take the complete encoding if all writes fit.
    pub fn into_bytes(self) -> Option<Vec<u8>> {
        (!self.overflowed).then_some(self.bytes)
    }
}

const PRIME: u64 = 0x100_0000_01b3;

/// The prime to each power that a fixed-width integer's leading zero bytes can need.
const POWERS: [u64; 17] = {
    let mut powers = [1_u64; 17];
    let mut index = 1;
    while index < powers.len() {
        powers[index] = powers[index - 1].wrapping_mul(PRIME);
        index += 1;
    }
    powers
};

/// What this many bytes multiply the state by.
fn factor(bytes: usize) -> u64 {
    let mut factor = 1_u64;
    let mut base = PRIME;
    let mut left = bytes;
    while left != 0 {
        if left & 1 != 0 {
            factor = factor.wrapping_mul(base);
        }
        base = base.wrapping_mul(base);
        left >>= 1;
    }
    factor
}

fn hashed(mut state: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        state = (state ^ u64::from(byte)).wrapping_mul(PRIME);
    }
    state
}

/// Integer-only FNV-1a encoding accumulator, with explicitly ordered bytes.
#[derive(Debug)]
pub struct Digest<'a> {
    state: u64,
    finite: bool,
    into: Into<'a>,
}

/// What becomes of the bytes given to a [`Digest`].
#[derive(Debug)]
enum Into<'a> {
    Hashed,
    Recorded(&'a mut StateBytes),
    /// Nothing: only whether each number is finite is asked.
    Checked,
}

impl Default for Digest<'_> {
    fn default() -> Self {
        Self::from_state(0xcbf2_9ce4_8422_2325)
    }
}
impl<'a> Digest<'a> {
    fn from_state(state: u64) -> Self {
        Self {
            state,
            finite: true,
            into: Into::Hashed,
        }
    }

    pub(crate) fn record(bytes: &'a mut StateBytes) -> Self {
        Self {
            into: Into::Recorded(bytes),
            ..Self::from_state(0)
        }
    }

    fn check() -> Self {
        Self {
            into: Into::Checked,
            ..Self::from_state(0)
        }
    }

    /// Append bytes in the caller's canonical order.
    pub fn bytes(&mut self, bytes: &[u8]) {
        match &mut self.into {
            Into::Hashed => self.state = hashed(self.state, bytes),
            Into::Recorded(output) => output.append(bytes),
            Into::Checked => {}
        }
    }

    /// Append a little-endian integer's bytes, whose high bytes are most often zero.
    fn integer(&mut self, bytes: &[u8]) {
        if !matches!(self.into, Into::Hashed) {
            self.bytes(bytes);
            return;
        }
        let held = bytes.len() - bytes.iter().rev().take_while(|&&byte| byte == 0).count();
        self.state = hashed(self.state, &bytes[..held]).wrapping_mul(POWERS[bytes.len() - held]);
    }

    /// Append this many zero bytes.
    pub(crate) fn zeros(&mut self, mut count: usize) {
        match &mut self.into {
            Into::Hashed => self.state = self.state.wrapping_mul(factor(count)),
            Into::Recorded(output) => {
                const SOME: [u8; 256] = [0; 256];
                while count != 0 && !output.overflowed {
                    let part = count.min(SOME.len());
                    output.append(&SOME[..part]);
                    count -= part;
                }
            }
            Into::Checked => {}
        }
    }

    /// Current digest.
    pub fn finish(&self) -> u64 {
        self.state
    }
}

/// A fixed-width state encoding. Implementations must encode every field and
/// propagate the validity of nested values. Raw floats and usize have no implementation.
pub trait StateEncode {
    /// Append canonical bytes, with lengths encoded as u64.
    fn encode(&self, digest: &mut Digest<'_>);
    /// Whether all nested profile values are finite. The default validates the
    /// complete encoding. An override must propagate every nested value's validity.
    fn is_finite(&self) -> bool {
        let mut digest = Digest::check();
        self.encode(&mut digest);
        digest.finite
    }
}

/// The reversible state encoding required for a registered portable component
/// or game resource.
///
/// ```compile_fail,E0277
/// use thrum_core::{
///     profile::{Digest, StateEncode},
///     sim::{ComponentRegistry, ComponentSchemaId},
/// };
/// #[derive(Clone, Copy)]
/// struct EncodeOnly(u32);
/// impl StateEncode for EncodeOnly {
///     fn encode(&self, sink: &mut Digest<'_>) {
///         self.0.encode(sink);
///     }
/// }
/// ComponentRegistry::default().register_profile::<EncodeOnly>(ComponentSchemaId(1));
/// ```
///
/// ```compile_fail,E0277
/// use thrum_core::profile::{Digest, StateDecode, StateEncode};
/// struct Resource(u32);
/// impl StateEncode for Resource {
///     fn encode(&self, sink: &mut Digest<'_>) {
///         self.0.encode(sink);
///     }
/// }
/// let _: &dyn StateDecode = &Resource(1);
/// ```
pub trait StateDecode: StateEncode {
    /// Read the exact canonical encoding of one value.
    ///
    /// # Errors
    /// The value is truncated, invalid, or exceeds the reader's allocation budget.
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError>
    where
        Self: Sized;
}

macro_rules! integers {
    ($($ty:ty),*) => { $(
        impl StateEncode for $ty {
            #[inline]
            fn encode(&self, digest: &mut Digest<'_>) {
                if !matches!(digest.into, Into::Checked) {
                    digest.integer(&self.to_le_bytes());
                }
            }
            fn is_finite(&self) -> bool { true }
        }
        impl StateDecode for $ty {
            fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
                Ok(Self::from_le_bytes(reader.read()?))
            }
        }
    )* };
}
integers!(u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);
impl StateEncode for bool {
    fn is_finite(&self) -> bool {
        true
    }
    fn encode(&self, digest: &mut Digest<'_>) {
        u8::from(*self).encode(digest);
    }
}
impl StateDecode for bool {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        match u8::decode(reader)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(StateDecodeError::Invalid),
        }
    }
}
impl<T: StateEncode, const N: usize> StateEncode for [T; N] {
    fn encode(&self, digest: &mut Digest<'_>) {
        u64::try_from(N)
            .expect("array length fits u64")
            .encode(digest);
        for value in self {
            value.encode(digest);
        }
    }
    fn is_finite(&self) -> bool {
        self.iter().all(StateEncode::is_finite)
    }
}
impl<T: StateDecode, const N: usize> StateDecode for [T; N] {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        if u64::decode(reader)? != u64::try_from(N).expect("array length fits u64") {
            return Err(StateDecodeError::Invalid);
        }
        let mut values = [const { None }; N];
        for value in &mut values {
            *value = Some(T::decode(reader)?);
        }
        Ok(values.map(|value| value.expect("array was filled")))
    }
}
impl StateEncode for Number {
    #[inline]
    fn encode(&self, digest: &mut Digest<'_>) {
        digest.finite &= self.0.is_finite();
        if matches!(digest.into, Into::Checked) {
            return;
        }
        let bits = if self.0.is_nan() {
            0x7fc0_0000
        } else {
            self.0.to_bits()
        };
        bits.encode(digest);
    }
    #[inline]
    fn is_finite(&self) -> bool {
        self.0.is_finite()
    }
}
impl StateDecode for Number {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        let value = Self(f32::from_bits(u32::decode(reader)?));
        if value.is_finite() {
            Ok(value)
        } else {
            Err(StateDecodeError::Invalid)
        }
    }
}
impl StateEncode for Vector {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.x.encode(digest);
        self.y.encode(digest);
    }
    fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}
impl StateDecode for Vector {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        Ok(Self {
            x: Number::decode(reader)?,
            y: Number::decode(reader)?,
        })
    }
}

/// Keyed draw from the first output word of Philox4x64-10.
/// The counter is tick, entity low, entity high and stream. The key is seed
/// and zero. No cursor is retained.
///
/// ```
/// use thrum_core::profile::{random, random_fraction, random_u64};
///
/// let draw: u64 = random_u64(0, 0, 0, 0);
/// assert_eq!(draw, 0x1655_4d9e_ca36_314c);
/// assert_eq!(random_fraction(draw), random(0, 0, 0, 0));
/// ```
#[expect(
    clippy::cast_possible_truncation,
    reason = "the entity occupies two 64-bit words"
)]
pub fn random_u64(seed: u64, tick: u64, entity: u128, stream: u32) -> u64 {
    philox4x64_10(
        [
            tick,
            entity as u64,
            (entity >> 64) as u64,
            u64::from(stream),
        ],
        [seed, 0],
    )[0]
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "each product contributes its high and low 64-bit words"
)]
fn philox4x64_10(mut counter: [u64; 4], mut key: [u64; 2]) -> [u64; 4] {
    for _ in 0..10 {
        let product_0 = u128::from(counter[0]) * 0xd2e7_470e_e14c_6c93;
        let product_1 = u128::from(counter[2]) * 0xca5a_8263_9512_1157;
        counter = [
            (product_1 >> 64) as u64 ^ counter[1] ^ key[0],
            product_1 as u64,
            (product_0 >> 64) as u64 ^ counter[3] ^ key[1],
            product_0 as u64,
        ];
        key[0] = key[0].wrapping_add(0x9e37_79b9_7f4a_7c15);
        key[1] = key[1].wrapping_add(0xbb67_ae85_84ca_a73b);
    }
    counter
}

/// Philox2x32-10 with the counter split low word first and a single key word.
/// Returns the first output word in the high 32 bits and the second in the low 32 bits.
#[expect(
    clippy::cast_possible_truncation,
    reason = "Philox uses high and low words"
)]
pub fn philox2x32_10(counter: u64, mut key: u32) -> u64 {
    let mut x = counter as u32;
    let mut y = (counter >> 32) as u32;
    for _ in 0..10 {
        let product = u64::from(x) * 0xd256_d193;
        x = (product >> 32) as u32 ^ y ^ key;
        y = product as u32;
        key = key.wrapping_add(0x9e37_79b9);
    }
    (u64::from(x) << 32) | u64::from(y)
}

/// Convert a draw's top 24 bits to an exactly representable number in `[0, 1)`.
pub fn random_fraction(draw: u64) -> Number {
    Number((draw >> 40) as f32 / 16_777_216.0)
}

/// Draw a profile number in `[0, 1)` using [`random_u64`] and [`random_fraction`].
pub fn random(seed: u64, tick: u64, entity: u128, stream: u32) -> Number {
    random_fraction(random_u64(seed, tick, entity, stream))
}

/// Fixed arithmetic and input-conversion conformance fixture. Values are returned as canonical words
/// solely for these fixed operands. NaNs are normalized because their payload
/// and sign are outside the profile's observables.
pub fn conformance_vectors() -> Vec<u32> {
    let words = [
        0,
        0x8000_0000,
        1,
        0x8000_0001,
        0x007f_ffff,
        0x0080_0000,
        0x3f00_0000,
        0xbf00_0000,
        0x3f80_0000,
        0x3f80_0001,
        0x3fff_ffff,
        0x4000_0000,
        0x4b80_0000,
        0x7f7f_ffff,
        0xff7f_ffff,
        0x7f80_0000,
        0xff80_0000,
        0x7fc0_0001,
    ];
    let mut output = Vec::new();
    let word = |value: Number| {
        if value.0.is_nan() {
            0x7fc0_0000
        } else {
            value.0.to_bits()
        }
    };
    for bits in words {
        let a = Number(f32::from_bits(bits));
        for result in [
            a.sqrt(),
            -a,
            a.abs(),
            a.floor(),
            a.ceil(),
            a.trunc(),
            a.round(),
            a.clamp(-Number::ONE, Number::ONE),
        ] {
            output.push(word(result));
        }
        output.extend(a.to_i32().to_le_bytes().map(u32::from));
        for rhs in words {
            let b = Number(f32::from_bits(rhs));
            for result in [a + b, a - b, a * b, a / b, a.min(b), a.max(b)] {
                output.push(word(result));
            }
            output.extend([
                u32::from(a < b),
                u32::from(a <= b),
                u32::from(a == b),
                u32::from(a >= b),
                u32::from(a > b),
            ]);
        }
    }
    for integer in [i32::MIN, -16_777_217, -1, 0, 1, 16_777_217, i32::MAX] {
        output.push(word(Number::from_i32(integer)));
    }
    for (seed, tick, entity, stream) in [
        (0, 0, 0, 0),
        (1, 2, 3, 4),
        (u64::MAX, u64::MAX, u128::MAX, u32::MAX),
        (1, 0, 0, 0),
        (1 << 32, 0, 0, 0),
        (0, 1, 0, 0),
        (0, 1 << 32, 0, 0),
        (0, 0, 1, 0),
        (0, 0, 1 << 32, 0),
        (0, 0, 1 << 64, 0),
        (0, 0, 1 << 96, 0),
        (0, 0, 0, 1),
    ] {
        let draw = random_u64(seed, tick, entity, stream);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "retain both 32-bit words of the draw"
        )]
        output.extend([
            draw as u32,
            (draw >> 32) as u32,
            word(random_fraction(draw)),
        ]);
    }
    // Every decoded wire value and both binary32 neighbours of every rounding
    // boundary run on every target, not only in the host codec comparison test.
    for value in -32767_i32..=32767 {
        output.push(word(Number::from_axis(value as f32 / 32767.0)));
    }
    for value in -32767_i32..32767 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "probe binary32 neighbours of the exact wire rounding boundary"
        )]
        let boundary = ((f64::from(value) + 0.5) / 32767.0) as f32;
        for axis in [boundary.next_down(), boundary, boundary.next_up()] {
            output.push(word(Number::from_axis(axis)));
        }
    }
    for axis in [-1.0, 1.0, -0.0, 0.0, 0.1, 0.5, -0.5, 0.3, -0.7, -0.9] {
        output.push(word(Number::from_axis(axis)));
    }
    output
}
