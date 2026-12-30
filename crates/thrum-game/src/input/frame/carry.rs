//! Give recorded input to rules whose actions may have changed, by the name of each action.
//!
//! A frame holds its values packed in the order the maps declare them, so a map that gained or lost
//! an action packs every later one elsewhere. A recording says where its own sat.

use serde::{Deserialize, Serialize};
use thrum_core::profile::{StateBytes, StateDecodeError, StateReader};

use super::{ACTION_BYTES, AXIS_BITS, Cursor, Frame, Maps, OfferedFrame, RecordedFrame};
#[cfg(feature = "dev")]
use crate::Player;
use crate::{
    Button, Data, Players,
    player::{Roster, SEAT_COUNT},
};

/// Where each action's value sits in a frame.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(try_from = "Vec<MapLayout>")]
pub(crate) struct Layout(Vec<MapLayout>);

impl TryFrom<Vec<MapLayout>> for Layout {
    type Error = crate::Error;

    fn try_from(maps: Vec<MapLayout>) -> Result<Self, Self::Error> {
        let layout = Self(maps);
        if !layout.fits() {
            return Err(crate::Error::invalid(
                "recording",
                "the recorded actions do not fit an input frame",
            ));
        }
        super::check_action_names(layout.0.iter().map(|map| {
            (
                std::borrow::Cow::Borrowed(map.name.as_str()),
                map.fields.iter().map(|field| field.name.as_str()),
            )
        }))?;
        Ok(layout)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MapLayout {
    name: String,
    fields: Vec<FieldLayout>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FieldLayout {
    name: String,
    /// The identity of the value's type.
    value: u128,
    /// Only a live declaration supplies an alternative identity. A recording
    /// cannot grant itself permission to reinterpret an action.
    #[serde(skip)]
    former: Option<u128>,
    #[serde(skip)]
    other_width: Option<usize>,
    #[serde(skip)]
    reads: Option<fn(&[u8]) -> bool>,
    bits: usize,
    bytes: usize,
}

impl FieldLayout {
    fn accepts(&self, recorded: &Self) -> bool {
        self.name == recorded.name
            && self.bits == recorded.bits
            && (self.bytes == recorded.bytes || self.other_width == Some(recorded.bytes))
            && (self.value == recorded.value || self.former == Some(recorded.value))
    }
}

/// One action's room in a frame.
#[derive(Clone, Copy, Debug, Default)]
struct Room {
    axis: usize,
    bits: usize,
    action: usize,
    bytes: usize,
    reads: Option<fn(&[u8]) -> bool>,
}

/// One recorded action, and where the running rules keep the same one.
#[derive(Debug)]
struct Move {
    /// The map and the action, as an author writes them.
    name: String,
    button: bool,
    from: Room,
    to: Option<Room>,
}

/// How frames recorded under other rules become frames of these.
#[derive(Debug)]
pub(crate) struct Carry(Vec<Move>);

fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

impl Layout {
    pub(crate) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn fits_current(&self, current: &Self) -> bool {
        self.same_fields(current)
            && self
                .rooms()
                .zip(current.rooms())
                .all(|((_, old, _), (_, new, _))| old.bytes == new.bytes)
    }

    // World images hold typed values, without padding between fields. A
    // wider slot needs a packet translation but no change to that image.
    fn same_fields(&self, current: &Self) -> bool {
        self.0.len() == current.0.len()
            && self.0.iter().zip(&current.0).all(|(old, now)| {
                old.name == now.name
                    && old.fields.len() == now.fields.len()
                    && old
                        .fields
                        .iter()
                        .zip(&now.fields)
                        .all(|(old, now)| now.accepts(old))
            })
    }

    fn add(
        &mut self,
        name: &str,
        slots: &[(&str, u128, usize, usize)],
        former: &[u128],
    ) -> &mut MapLayout {
        self.0.push(MapLayout {
            name: name.to_owned(),
            fields: slots
                .iter()
                .enumerate()
                .map(|(index, &(name, value, bits, bytes))| FieldLayout {
                    former: former.get(index).copied(),
                    other_width: None,
                    reads: None,
                    name: name.to_owned(),
                    value,
                    bits,
                    bytes,
                })
                .collect(),
        });
        self.0.last_mut().expect("the map just added")
    }

    /// Every action and its room. The first bit says that the frame is a sample.
    fn rooms(&self) -> impl Iterator<Item = (&MapLayout, &FieldLayout, Room)> {
        let (mut axis, mut action) = (1, 0);
        self.0
            .iter()
            .flat_map(|map| map.fields.iter().map(move |field| (map, field)))
            .map(move |(map, field)| {
                let room = Room {
                    axis,
                    bits: field.bits,
                    action,
                    bytes: field.bytes,
                    reads: field.reads,
                };
                axis += field.bits;
                action += field.bytes;
                (map, field, room)
            })
    }

    fn fits(&self) -> bool {
        let (mut bits, mut bytes) = (1_usize, 0_usize);
        self.0.iter().flat_map(|map| &map.fields).all(|field| {
            bits = bits.saturating_add(field.bits);
            bytes = bytes.saturating_add(field.bytes);
            bits <= AXIS_BITS && bytes <= ACTION_BYTES
        })
    }

    // A module move can keep its old controls only if both layouts identify
    // the map unambiguously. Never give a retired player's button to a sibling.
    fn unique_short_name(&self, name: &str) -> bool {
        self.0
            .iter()
            .filter(|map| short(&map.name) == short(name))
            .take(2)
            .count()
            == 1
    }
}

fn axis_bits(frame: &Frame, room: Room) -> u64 {
    let mask = 1_u64
        .checked_shl(u32::try_from(room.bits).unwrap_or(64))
        .map_or(u64::MAX, |end| end - 1);
    frame
        .axes
        .checked_shr(u32::try_from(room.axis).unwrap_or(64))
        .unwrap_or(0)
        & mask
}

fn bytes(frame: &Frame, room: Room) -> &[u8] {
    &frame.action[room.action..room.action + room.bytes]
}

impl Carry {
    /// `recorded` is what a file says of itself, so nothing here trusts it.
    pub(crate) fn between(recorded: &Layout, current: &Layout) -> Option<Self> {
        if !recorded.fits() {
            return None;
        }
        let here: Vec<_> = current.rooms().collect();
        Some(Self(
            recorded
                .rooms()
                .map(|(map, field, from)| {
                    let same = |whole: bool| {
                        here.iter().find(|(other, action, _)| {
                            (other.name == map.name
                                || !whole && short(&other.name) == short(&map.name))
                                && action.accepts(field)
                        })
                    };
                    let destination = same(true).or_else(|| {
                        if recorded.unique_short_name(&map.name)
                            && current.unique_short_name(&map.name)
                        {
                            same(false)
                        } else {
                            None
                        }
                    });
                    Move {
                        name: format!("{}.{}", short(&map.name), field.name),
                        button: field.value == Button::SCHEMA_ID
                            || field.value == Button::FORMER_SCHEMA_ID,
                        from,
                        to: destination.map(|(_, _, room)| *room),
                    }
                })
                .collect(),
        ))
    }

    /// The frame of these rules that says what `sample` did.
    ///
    /// A button counts its presses, so what a tick pressed is the difference from the sample
    /// `before` it, and that is added to what this world `last` admitted.
    fn frame(&self, sample: &Frame, before: &Frame, last: &Frame) -> crate::Result<Frame> {
        let mut frame = Frame {
            axes: sample.axes & 1,
            ..Frame::default()
        };
        for (step, to) in self.0.iter().filter_map(|step| Some((step, step.to?))) {
            let mut value = axis_bits(sample, step.from);
            if step.button {
                let pressed = (value >> 1).wrapping_sub(axis_bits(before, step.from) >> 1);
                let presses = (axis_bits(last, to) >> 1).wrapping_add(pressed) & 3;
                value = value & 1 | presses << 1;
            }
            frame.axes |= value << to.axis;
            // Copy each field from its own recorded position. Only a
            // narrower destination needs to inspect the encoded value.
            let source = bytes(sample, step.from);
            let take = source.len().min(to.bytes);
            let (value, padding) = source.split_at(take);
            if !padding.is_empty()
                && (padding.iter().any(|&b| b != 0) || !to.reads.is_some_and(|fits| fits(value)))
            {
                return Err(crate::Error::invalid(
                    "recorded input",
                    format!("{} exceeds its room in the current input frame", step.name),
                ));
            }
            frame.action[to.action..][..take].copy_from_slice(value);
        }
        Ok(frame)
    }

    /// The actions worked in `sample` that these rules do not have.
    fn gone(&self, sample: &Frame, before: &Frame) -> impl Iterator<Item = &str> {
        let (sample, before) = (*sample, *before);
        self.0
            .iter()
            .filter(|step| step.to.is_none())
            .filter(move |step| {
                let value = axis_bits(&sample, step.from);
                let worked = if step.button {
                    value & 1 != 0 || value >> 1 != axis_bits(&before, step.from) >> 1
                } else {
                    value != 0
                };
                worked || bytes(&sample, step.from).iter().any(|&byte| byte != 0)
            })
            .map(|step| step.name.as_str())
    }
}

/// Every seat's last sample, as a recording goes on. It is laid out as the recording is.
#[derive(Clone, Copy, Default)]
pub(crate) struct Before([Frame; SEAT_COUNT]);

impl Before {
    /// What the world a recording starts from had last admitted. A recording that starts with its
    /// scene had admitted nothing.
    pub(crate) fn root(part: Option<&Part>) -> Self {
        let mut before = Self::default();
        if let Some(part) = part {
            before.pass(&part.last);
        }
        before
    }

    pub(crate) fn pass(&mut self, frames: &[RecordedFrame]) {
        for (before, frame) in self.0.iter_mut().zip(frames) {
            if let Some(sample) = frame.sample() {
                *before = sample;
            }
        }
    }

    /// Rewrite one tick's recorded frames for the rules that `maps` belong to. Returns the actions
    /// they work that these rules do not have.
    pub(crate) fn carry(
        &mut self,
        carry: &Carry,
        frames: &mut [RecordedFrame],
        maps: &Maps,
    ) -> crate::Result<Vec<String>> {
        let mut gone = Vec::new();
        for (seat, frame) in frames.iter_mut().enumerate().take(SEAT_COUNT) {
            let Some(sample) = frame.sample() else {
                continue;
            };
            let before = &mut self.0[seat];
            for name in carry.gone(&sample, before) {
                if !gone.iter().any(|known| known == name) {
                    gone.push(name.to_owned());
                }
            }
            *frame =
                OfferedFrame::Sample(carry.frame(&sample, before, &maps.last(seat)?)?).record();
            *before = sample;
        }
        Ok(gone)
    }
}

/// The input of a world image, for rules that declare other actions than the ones that wrote it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Part {
    layout: Layout,
    /// How long it is in the image.
    bytes: usize,
    /// What each seat had last admitted.
    last: Vec<RecordedFrame>,
}

impl Part {
    pub(crate) fn of(maps: &Maps, roster: &Roster) -> crate::Result<Self> {
        let wide = roster.is_wide();
        let mut image = StateBytes::new(usize::MAX);
        image.record(|sink| maps.write_image(sink, wide));
        Ok(Self {
            layout: maps.frame_layout(),
            bytes: image.len(),
            last: (0..super::seats(wide))
                .map(|seat| Ok(OfferedFrame::Sample(maps.last(seat)?).record()))
                .collect::<crate::Result<_>>()?,
        })
    }

    pub(crate) fn fits(&self, maps: &Maps) -> bool {
        self.layout.same_fields(&maps.frame_layout())
    }

    /// Read past this part, and keep the actions that `maps` declare too as they were held.
    pub(crate) fn pass_over(
        &self,
        maps: &Maps,
        roster: &Roster,
        reader: &mut StateReader<'_>,
    ) -> Result<Maps, StateDecodeError> {
        reader.read_slice(self.bytes)?;
        let mut maps = maps.clone();
        maps.synchronize(roster);
        if let Some(carry) = Carry::between(&self.layout, &maps.frame_layout()) {
            for player in Players(roster).iter() {
                if let Some(last) = self.last.get(player.seat()).and_then(RecordedFrame::sample) {
                    // Nothing was pressed since the sample itself.
                    let frame = carry
                        .frame(
                            &last,
                            &last,
                            &maps
                                .last(player.seat())
                                .map_err(|_| StateDecodeError::Invalid)?,
                        )
                        .map_err(|_| StateDecodeError::Invalid)?;
                    maps.admit(player, &OfferedFrame::Sample(frame), false);
                }
            }
        }
        Ok(maps)
    }
}

impl RecordedFrame {
    fn sample(&self) -> Option<Frame> {
        match self.clone().into_frame() {
            Ok(OfferedFrame::Sample(frame)) if frame.axes & 1 != 0 => Some(frame),
            _ => None,
        }
    }
}

impl Maps {
    /// Where each action sits in a frame of these maps.
    pub(crate) fn frame_layout(&self) -> Layout {
        let mut layout = Layout::default();
        for (map, _) in &self.entries {
            let added = layout.add(
                &crate::names::presented(map.name),
                map.slots,
                map.former_values,
            );
            for (field, original) in added.fields.iter_mut().zip(map.original) {
                if original.bytes < field.bytes {
                    // Adding another map can move an existing sent field back
                    // to its smaller room. Both widths come from this game.
                    if self.width == super::Width::Original {
                        field.other_width = Some(field.bytes);
                        field.bytes = original.bytes;
                        field.reads = original.fits;
                    } else {
                        field.other_width = Some(original.bytes);
                    }
                }
            }
        }
        layout
    }

    /// The last sample this seat admitted, as a frame.
    fn last(&self, seat: usize) -> crate::Result<Frame> {
        let mut frame = Frame::default();
        let mut cursor = Cursor::at(&mut frame, 0, self.width);
        cursor.put_bits(1, 1);
        for (_, map) in &self.entries {
            map.pack_last(seat, &mut cursor);
        }
        cursor.finish()?;
        Ok(frame)
    }

    /// Put a recorded frame where this player's devices would have sampled.
    #[cfg(feature = "dev")]
    pub(crate) fn stand_in(&mut self, player: Player, frame: &OfferedFrame) {
        let seat = player.seat();
        if self.players[seat] != Some(player) {
            self.reset_seat(seat, Some(player));
        }
        // A tick whose sample was lost keeps the hands where they were.
        let mut frame = match *frame {
            OfferedFrame::Sample(frame) => frame,
            OfferedFrame::Repeat => return,
            OfferedFrame::Neutral => Frame::default(),
        };
        let mut cursor = Cursor::at(&mut frame, 1, self.width);
        for (_, map) in &mut self.entries {
            map.unpack(seat, &mut cursor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis;

    fn layout(fields: &[(&str, u128, usize)]) -> Layout {
        let slots: Vec<_> = fields
            .iter()
            .map(|&(name, value, bits)| (name, value, bits, 0))
            .collect();
        let mut layout = Layout::default();
        layout.add("game::rules::Steer", &slots, &[]);
        layout
    }

    #[test]
    fn a_wider_material_leaves_the_following_sent_field_in_its_own_room() -> crate::Result {
        use crate::{Actions, Color, Material, Player, ShaderAsset, input::frame::Map};

        #[derive(Actions)]
        struct Paint {
            #[sent]
            colour: Option<Material>,
            #[sent]
            after: u32,
        }

        let mut maps = Maps::layout(std::iter::once(Map::of::<Paint>()))?;
        let player = Player::FIRST;
        let sample = maps.sample::<Paint>(player).unwrap();
        sample.colour = Some(Material::wood(Color::RED));
        sample.after = 37;
        let now = maps.frame_layout();
        let mut old = now.clone();
        let fields = &mut old.0[0].fields;
        assert_eq!(fields[0].bytes, 111);
        fields[0].bytes = 75;
        for field in fields {
            field.value = field.former.unwrap();
        }
        let old: Layout = serde_json::from_slice(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!old.fits_current(&now));
        assert!(old.same_fields(&now));
        let current = maps.capture(player)?;
        let mut recorded = current;
        recorded.action[75..].fill(0);
        recorded.action[75..79].copy_from_slice(&37_u32.to_le_bytes());
        let next = Carry::between(&old, &now).unwrap().frame(
            &recorded,
            &Frame::default(),
            &Frame::default(),
        )?;
        assert!(next == current);
        let mut wrong = old;
        wrong.0[0].fields[0].bytes = 74;
        assert!(!wrong.same_fields(&now));
        let shaded = Material::wood(Color::RED).shaded(ShaderAsset::new("grain"));
        maps.sample::<Paint>(player).unwrap().colour = Some(shaded);
        let full = maps.capture(player)?;
        maps.admit(player, &OfferedFrame::Sample(full), false);
        assert_eq!(
            maps.read::<Paint>(player.seat()).unwrap().colour,
            Some(shaded)
        );
        Ok(())
    }

    #[test]
    fn adding_another_map_only_removes_padding_from_a_sent_field() -> crate::Result {
        use crate::{Actions, Color, Material, Player, ShaderAsset, input::frame::Map};

        #[derive(Actions)]
        struct Paint {
            #[sent]
            colour: Option<Material>,
            #[sent]
            after: u32,
        }

        #[derive(Actions)]
        struct Spare {
            #[sent]
            also: Option<[Material; 2]>,
        }

        let mut wide = Maps::layout(std::iter::once(Map::of::<Paint>()))?;
        let mut small = Maps::layout([Map::of::<Paint>(), Map::of::<Spare>()].into_iter())?;
        let player = Player::FIRST;
        let plain = Material::wood(Color::RED);
        let sample = wide.sample::<Paint>(player).unwrap();
        sample.colour = Some(plain);
        sample.after = 37;
        let recorded: Layout =
            serde_json::from_slice(&serde_json::to_vec(&wide.frame_layout()).unwrap()).unwrap();
        let now = small.frame_layout();
        assert_eq!(
            (recorded.0[0].fields[0].bytes, now.0[0].fields[0].bytes),
            (111, 75)
        );
        let carry = Carry::between(&recorded, &now).unwrap();
        let zero = Frame::default();
        let translated = carry.frame(&wide.capture(player)?, &zero, &zero)?;
        small.admit(player, &OfferedFrame::Sample(translated), false);
        let read = small.read::<Paint>(player.seat()).unwrap();
        assert_eq!((read.colour, read.after), (Some(plain), 37));

        wide.sample::<Paint>(player).unwrap().colour =
            Some(plain.shaded(ShaderAsset::new("grain")));
        let mut full = wide.capture(player)?;
        assert!(carry.frame(&full, &zero, &zero).is_err());
        // A zero suffix alone cannot prove that the typed value ends in its room.
        full.action[75..111].fill(0);
        assert!(carry.frame(&full, &zero, &zero).is_err());
        Ok(())
    }

    #[test]
    fn a_formerly_full_map_checks_the_actual_material_before_sending() -> crate::Result {
        use crate::{Actions, Color, Material, Player, ShaderAsset, input::frame::Map};

        #[derive(Actions)]
        struct Palette {
            #[sent]
            colours: Option<[Material; 3]>,
            #[sent]
            after: u32,
        }

        let mut maps = Maps::layout(std::iter::once(Map::of::<Palette>()))?;
        let player = Player::FIRST;
        assert_eq!(maps.frame_layout().0[0].fields[0].bytes, 223);
        let full = Material::wood(Color::RED).shaded(ShaderAsset::new("grain"));
        let sample = maps.sample::<Palette>(player).unwrap();
        sample.colours = Some([full; 3]);
        sample.after = 37;
        assert!(maps.capture(player).is_err());
        let plain = Some([Material::wood(Color::RED); 3]);
        maps.sample::<Palette>(player).unwrap().colours = plain;
        let frame = maps.capture(player)?;
        maps.admit(player, &OfferedFrame::Sample(frame), false);
        let read = maps.read::<Palette>(player.seat()).unwrap();
        assert_eq!((read.colours, read.after), (plain, 37));
        Ok(())
    }

    #[test]
    fn interleaved_writers_keep_the_schema_and_the_packet_in_their_own_orders() -> crate::Result {
        use crate::{__derive::schema_id, Actions, Angle, Heading, input::packet::Width};

        #[derive(Actions)]
        struct Pilot {
            #[sent]
            mark: u16,
            #[bind(Key::Space)]
            boost: Button,
            #[sent]
            colour: u32,
            #[bind(Keys::A_D)]
            yaw: Axis,
            #[bind(Mouse::look_x())]
            facing: Heading,
        }

        // A replay's identity follows what the author wrote.
        assert_eq!(
            Pilot::WIRE_SCHEMA,
            schema_id("action wire", &[Pilot::SCHEMA_ID, 1, 0, 1, 0, 0])
        );
        // Both readers see device fields first, then the sent values in declaration order.
        assert_eq!(
            Pilot::SLOTS,
            &[
                ("boost", Button::SCHEMA_ID, 3, 0),
                ("yaw", Axis::SCHEMA_ID, 16, 0),
                ("facing", Heading::SCHEMA_ID, 0, 4),
                ("mark", u16::SCHEMA_ID, 0, 2),
                ("colour", u32::SCHEMA_ID, 0, 4),
            ]
        );
        assert_eq!(
            Pilot::FORMER_VALUES,
            &[
                Button::FORMER_SCHEMA_ID,
                Axis::FORMER_SCHEMA_ID,
                Heading::FORMER_SCHEMA_ID,
                u16::FORMER_SCHEMA_ID,
                u32::FORMER_SCHEMA_ID,
            ]
        );
        let original: Vec<_> = Pilot::ORIGINAL_FIELDS
            .iter()
            .map(|field| (field.bytes, field.fits.is_some()))
            .collect();
        assert_eq!(
            original,
            [(0, false), (0, false), (4, false), (2, true), (4, true)]
        );
        let sample = Pilot {
            mark: 0x0201,
            boost: Button::held(true),
            colour: 0x0605_0403,
            yaw: Axis::of(1),
            facing: Heading::of(Angle::degrees(90)),
        };
        for width in [Width::Full, Width::Original] {
            let mut frame = Frame::default();
            let mut write = Cursor::at(&mut frame, 0, width);
            sample.pack(&mut write);
            write.finish()?;
            assert_eq!(frame.axes & 1, 1);
            // A quarter turn uses the same byte stream as the two sent values.
            assert_eq!(&frame.action[..4], &[0, 0, 128, 62]);
            assert_eq!(&frame.action[4..10], &[1, 2, 3, 4, 5, 6]);
            let mut decoded = Pilot::default();
            let mut read = Cursor::at(&mut frame, 0, width);
            decoded.unpack(&mut read);
            read.finish()?;
            assert!(decoded.boost.held);
            assert_eq!(decoded.yaw, sample.yaw);
            assert_eq!(decoded.facing, sample.facing);
            assert_eq!(decoded.mark, sample.mark);
            assert_eq!(decoded.colour, sample.colour);
        }
        Ok(())
    }

    #[test]
    fn former_axis_and_sent_values_keep_their_rooms_but_retyped_fields_do_not() {
        use crate::{Actions, Num};

        #[derive(Data, Default)]
        struct Target(Num);

        #[derive(Actions)]
        struct Steer {
            #[sent]
            target: Target,
            #[bind(Key::Space)]
            jump: Button,
        }

        // Axis(Num) in 59c219a used the pre-canonical declaration of both types.
        let prior = 268_474_589_566_241_008_519_662_662_509_512_419_142;
        assert_eq!(Axis::FORMER_SCHEMA_ID, prior);
        assert_ne!(prior, Axis::SCHEMA_ID);
        let old = layout(&[("turn", prior, 16)]);
        let mut current = Layout::default();
        current.add(
            "game::rules::Steer",
            &[("turn", Axis::SCHEMA_ID, 16, 0)],
            &[prior],
        );
        assert!(old.fits_current(&current));
        current.0[0].fields[0].bits = 15;
        assert!(!old.fits_current(&current));

        // Bound fields precede sent data on the wire, regardless of declaration order.
        assert_eq!(
            Steer::FORMER_VALUES,
            &[Button::FORMER_SCHEMA_ID, Target::FORMER_SCHEMA_ID]
        );
        let mut current = Layout::default();
        current.add("game::rules::Steer", Steer::SLOTS, Steer::FORMER_VALUES);
        let mut old = current.clone();
        for field in &mut old.0[0].fields {
            field.value = field.former.take().unwrap();
        }
        let written = serde_json::to_string(&old).unwrap();
        assert!(!written.contains("former"));
        let old: Layout = serde_json::from_str(&written).unwrap();
        assert!(old.fits_current(&current));
        let sample = Frame {
            axes: 1 | (3 << 1),
            ..Frame::default()
        };
        let mut sent = sample;
        sent.action[..4].copy_from_slice(&[1, 2, 3, 4]);
        let carry = Carry::between(&old, &current).unwrap();
        assert_eq!(carry.gone(&sent, &Frame::default()).count(), 0);
        let last = Frame {
            axes: 1 | (4 << 1),
            ..Frame::default()
        };
        let sent = carry.frame(&sent, &Frame::default(), &last).unwrap();
        assert_eq!(sent.axes, 1 | (7 << 1));
        assert_eq!(&sent.action[..4], &[1, 2, 3, 4]);
        current.0[0].fields[1].bytes += 1;
        let carry = Carry::between(&old, &current).unwrap();
        assert_eq!(
            carry.gone(&sent, &Frame::default()).collect::<Vec<_>>(),
            ["Steer.target"]
        );
    }

    #[test]
    fn a_recorded_action_finds_its_own_name_among_actions_that_moved() {
        let (axis, button) = (Axis::SCHEMA_ID, Button::SCHEMA_ID);
        let old = layout(&[
            ("brake", button, 3),
            ("jump", button, 3),
            ("turn", axis, 16),
        ]);
        let new = layout(&[("turn", axis, 16), ("dash", button, 3), ("jump", button, 3)]);
        let carry = Carry::between(&old, &new).expect("a layout that fits");
        // Held with one press counted since the sample before.
        let sample = Frame {
            axes: 1 | 0b011 << 1 | 0b101 << 4 | 0x1234 << 7,
            ..Frame::default()
        };
        let before = Frame {
            axes: 1 | 0b010 << 1 | 0b010 << 4,
            ..Frame::default()
        };
        // This world had already admitted three presses of `jump`.
        let last = Frame {
            axes: 1 | 0b110 << 20,
            ..Frame::default()
        };
        let frame = carry.frame(&sample, &before, &last).unwrap();
        assert_eq!(frame.axes, 1 | 0x1234 << 1 | 0b001 << 20);
        let gone = |sample, before| {
            carry
                .gone(sample, before)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(gone(&sample, &before), ["Steer.brake"]);
        assert_eq!(
            gone(&Frame::default(), &Frame::default()),
            Vec::<String>::new()
        );
        // The same name with another kind of value is another action.
        let retyped = layout(&[("jump", axis, 16)]);
        let carry = Carry::between(&old, &retyped).expect("a layout that fits");
        assert_eq!(carry.gone(&sample, &before).count(), 3);
        assert!(Carry::between(&layout(&[("huge", axis, 99)]), &new).is_none());
    }

    #[test]
    fn one_recorded_map_cannot_alias_two_live_types() -> crate::Result {
        use crate::{Actions, input::frame::Map};

        let first = {
            #[derive(Actions)]
            struct Pair {
                #[bind(Key::F)]
                fire: Button,
            }
            Map::of::<Pair>()
        };
        let second = {
            #[derive(Actions)]
            struct Pair {
                #[bind(Key::I)]
                fire: Button,
            }
            Map::of::<Pair>()
        };
        assert_ne!(first.kind(), second.kind());
        assert_eq!(first.name, second.name);
        let shared = Maps::layout([first, first].into_iter())?;
        assert_eq!(shared.read_by_rules().count(), 1);
        let Err(error) = Maps::layout([first, second].into_iter()) else {
            panic!("a carried press for the second map would reach the first");
        };
        assert!(error.to_string().contains("Pair"), "{error}");
        Ok(())
    }

    #[test]
    fn a_recorded_control_has_one_position_in_its_frame() {
        let fields = [("jump", Button::SCHEMA_ID, 3, 0)];
        let mut pair = Layout::default();
        pair.add("game::left::Steer", &fields, &[]);
        pair.add("game::right::Steer", &fields, &[]);
        let read = |recorded: &Layout| {
            serde_json::from_slice::<Layout>(&serde_json::to_vec(recorded).unwrap())
        };
        read(&pair).unwrap();
        pair.0[1].name = pair.0[0].name.clone();
        let repeated = read(&pair).unwrap_err();
        assert!(repeated.to_string().contains("left::Steer"), "{repeated}");
        let actions = [("jump", Button::SCHEMA_ID, 3); 2];
        let repeated = read(&layout(&actions)).unwrap_err();
        assert!(repeated.to_string().contains("jump"), "{repeated}");
    }

    #[test]
    fn ambiguous_short_map_names_never_transfer_another_maps_press() {
        let fields = [("jump", Button::SCHEMA_ID, 3, 0)];
        let mut both = Layout::default();
        both.add("game::left::Steer", &fields, &[]);
        both.add("game::right::Steer", &fields, &[]);
        let mut right = Layout::default();
        right.add("game::right::Steer", &fields, &[]);
        let mut moved = Layout::default();
        moved.add("game::now::Steer", &fields, &[]);
        let zero = Frame::default();
        let press = Frame {
            axes: 1 | (3 << 1),
            ..Frame::default()
        };
        let other = Frame {
            axes: 1 | (3 << 4),
            ..Frame::default()
        };
        let lost = Carry::between(&both, &right).unwrap();
        assert_eq!(lost.frame(&press, &zero, &zero).unwrap().axes, 1);
        assert_eq!(lost.gone(&press, &zero).collect::<Vec<_>>(), ["Steer.jump"]);
        assert_eq!(lost.frame(&other, &zero, &zero).unwrap().axes, press.axes);
        let ambiguous = Carry::between(&moved, &both).unwrap();
        assert_eq!(ambiguous.frame(&press, &zero, &zero).unwrap().axes, 1);
        let renamed = Carry::between(&right, &moved).unwrap();
        assert_eq!(
            renamed.frame(&press, &zero, &zero).unwrap().axes,
            press.axes
        );
    }

    #[test]
    fn invalid_layout_sizes_cannot_wrap_into_the_frame() {
        let current = layout(&[("jump", Button::SCHEMA_ID, 3)]);
        let full = layout(&[("jump", Button::SCHEMA_ID, AXIS_BITS - 1)]);
        assert!(full.fits());
        for width in [AXIS_BITS, usize::MAX] {
            let old = layout(&[("jump", Button::SCHEMA_ID, width)]);
            assert!(Carry::between(&old, &current).is_none());
            assert!(Layout::try_from(old.0).is_err());
        }
        let mut old = Layout::default();
        old.add(
            "game::rules::Steer",
            &[("x", 1, 0, 4), ("y", 1, 0, usize::MAX)],
            &[],
        );
        assert!(Carry::between(&old, &current).is_none());
        assert!(Layout::try_from(old.0).is_err());
    }

    #[test]
    fn oversized_declarations_are_refused_before_replay() {
        let old = layout(&[("jump", Button::SCHEMA_ID, AXIS_BITS)]);
        let bytes = serde_json::to_vec(&old).unwrap();
        assert!(serde_json::from_slice::<Layout>(&bytes).is_err());
    }
}
