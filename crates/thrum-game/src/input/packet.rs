//! The bit layout shared by local sampling, recordings and network transport.
//! A packet carries only encoded action values and whether they were sampled.

use crate::{Data, Error, Result};
use thrum_core::profile::{StateBytes, StateReader};

pub(super) const AXIS_BITS: usize = 3 * 16;
pub(crate) const ACTION_BYTES: usize = 256;

/// How a player's values were admitted to a tick.
#[doc(hidden)]
#[derive(Clone, Copy, Default)]
///
/// ```
/// use thrum::__derive::InputAdmission;
/// let _admission = InputAdmission::Sample;
/// ```
pub enum Admission {
    #[default]
    ///
    /// ```
    /// let _admission = thrum::__derive::InputAdmission::Sample;
    /// ```
    Sample,
    ///
    /// ```
    /// let _admission = thrum::__derive::InputAdmission::Repeat;
    /// ```
    Repeat,
    ///
    /// ```
    /// let _admission = thrum::__derive::InputAdmission::Neutral;
    /// ```
    Neutral,
    ///
    /// ```
    /// let _admission = thrum::__derive::InputAdmission::Bot;
    /// ```
    Bot,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(super) axes: u64,
    pub(super) action: [u8; ACTION_BYTES],
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            axes: 0,
            action: [0; ACTION_BYTES],
        }
    }
}

/// The cursor used by the generated action-map codecs.
#[doc(hidden)]
///
/// ```
/// use thrum::__derive::InputCursor;
/// fn put(cursor: &mut InputCursor<'_>) { cursor.put_sent(&42_u32); }
/// ```
pub struct Cursor<'a> {
    frame: &'a mut Frame,
    axis: usize,
    action: usize,
}

impl<'a> Cursor<'a> {
    pub(super) fn at(frame: &'a mut Frame, axis: usize, action: usize) -> Self {
        Self {
            frame,
            axis,
            action,
        }
    }

    pub(crate) fn put_bits(&mut self, count: usize, value: u64) {
        self.frame.axes |= value << self.axis;
        self.axis += count;
    }

    pub(crate) fn take_bits(&mut self, count: usize) -> u64 {
        let value = (self.frame.axes >> self.axis) & ((1 << count) - 1);
        self.axis += count;
        value
    }

    pub(crate) fn put_action<const N: usize>(&mut self, value: [u8; N]) {
        self.frame.action[self.action..][..N].copy_from_slice(&value);
        self.action += N;
    }

    pub(crate) fn take_action<const N: usize>(&mut self) -> [u8; N] {
        let value = self.frame.action[self.action..][..N]
            .try_into()
            .expect("checked action layout");
        self.action += N;
        value
    }

    /// Write an authored sent field into its bounded position in the shared action.
    ///
    /// # Panics
    /// A custom data codec exceeded the size it declared.
    ///
    /// ```
    /// use thrum::__derive::InputCursor;
    /// fn put(cursor: &mut InputCursor<'_>) { cursor.put_sent(&42_u32); }
    /// ```
    pub fn put_sent<T: Data>(&mut self, value: &T) {
        let size = T::MAX_ENCODED_BYTES;
        let mut output = StateBytes::new(size);
        output.record(|digest| value.write(&mut crate::data::DataWriter::new(digest)));
        let bytes = output.into_bytes().expect("declared bounded data encoding");
        self.frame.action[self.action..][..bytes.len()].copy_from_slice(&bytes);
        self.action += size;
    }

    /// Read an authored sent field from its bounded position.
    ///
    /// # Panics
    /// The compiler-generated layout exceeds the fixed input frame.
    ///
    /// ```
    /// use thrum::__derive::InputCursor;
    /// fn take(cursor: &mut InputCursor<'_>) -> u32 { cursor.take_sent() }
    /// ```
    pub fn take_sent<T: Data + Default>(&mut self) -> T {
        let size = T::MAX_ENCODED_BYTES;
        let bytes = &self.frame.action[self.action..][..size];
        self.action += size;
        let mut reader = StateReader::new(bytes, ACTION_BYTES).expect("checked action layout");
        T::read(&mut crate::data::DataReader::new(&mut reader)).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Default)]
#[expect(
    clippy::large_enum_variant,
    reason = "a frame stays inline in retained input so no tick needs a boxed payload"
)]
pub(crate) enum OfferedFrame {
    Sample(Frame),
    Repeat,
    #[default]
    Neutral,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum RecordedFrame {
    Sample { axes: u64, action: Vec<u8> },
    Repeat,
    Neutral,
}

impl RecordedFrame {
    pub(crate) fn into_frame(self) -> Result<OfferedFrame> {
        Ok(match self {
            Self::Repeat => OfferedFrame::Repeat,
            Self::Neutral => OfferedFrame::Neutral,
            Self::Sample { axes, action } => {
                if action.len() > ACTION_BYTES {
                    return Err(Error::invalid(
                        "recorded input frame",
                        "action exceeds the frame budget",
                    ));
                }
                let mut frame = Frame {
                    axes,
                    ..Frame::default()
                };
                frame.action[..action.len()].copy_from_slice(&action);
                OfferedFrame::Sample(frame)
            }
        })
    }
}

impl OfferedFrame {
    pub(crate) fn record(self) -> RecordedFrame {
        match self {
            Self::Neutral => RecordedFrame::Neutral,
            Self::Repeat => RecordedFrame::Repeat,
            Self::Sample(frame) => {
                let end = frame
                    .action
                    .iter()
                    .rposition(|&byte| byte != 0)
                    .map_or(0, |i| i + 1);
                RecordedFrame::Sample {
                    axes: frame.axes,
                    action: frame.action[..end].to_vec(),
                }
            }
        }
    }

    pub(crate) const fn fresh(&self) -> bool {
        matches!(self, Self::Sample(frame) if frame.axes & 1 != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Cursor, Frame, OfferedFrame, RecordedFrame};
    use crate::{Aim, Angle, Axis, Button, Heading, Pull, Zoom, input::ActionField};

    /// Baseline from a recording made before packet and device sampling were separated.
    #[test]
    fn mixed_controls_keep_their_recorded_bit_positions() {
        let mut frame = Frame::default();
        let mut cursor = Cursor::at(&mut frame, 0, 0);
        cursor.put_bits(1, 1);
        Button {
            held: true,
            pressed: true,
            released: false,
            presses: 3,
        }
        .pack(&mut cursor);
        Axis::of(-0.4).pack(&mut cursor);
        Pull::of(0.8).pack(&mut cursor);
        Heading::of(Angle::degrees(-17)).pack(&mut cursor);
        Aim::of(Angle::degrees(40), Angle::degrees(27)).pack(&mut cursor);
        Zoom::of(3.5).pack(&mut cursor);
        let RecordedFrame::Sample { axes, action } = OfferedFrame::Sample(frame).record() else {
            panic!("expected a sampled frame")
        };
        assert_eq!(axes, 214_748_383);
        assert_eq!(
            action,
            [
                63, 233, 115, 63, 57, 142, 227, 61, 154, 153, 153, 61, 0, 0, 96, 64
            ]
        );
    }
}
