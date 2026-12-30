use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Game, TestGame, restart};
use crate::{
    Command, Delivery, Error, Player, Result,
    input::{
        command::Message,
        frame::{
            Maps, OfferedFrame,
            carry::{Before, Carry, Layout, Part},
        },
    },
    player::{RosterChange, SEAT_COUNT},
    run::input::{AdmittedInput, TickInputs},
    runtime::{AuthorityState, Value, ValueRef},
};

#[cfg(feature = "dev")]
pub(super) mod carried;
#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
pub(super) mod kept;
#[cfg(feature = "dev")]
pub(super) mod live;
pub(super) mod sent;
pub(super) use sent::Audience;
#[cfg(all(
    feature = "dev",
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(super) mod trace;

#[cfg(test)]
mod tests;

const FORMAT: u32 = 1;
mod lines;
const ORIGINAL: &[u8] = b"THRUM RUN 1\n";
const STREAM: &[u8] = b"THRUM RUN 2\n";

#[cfg(any(
    all(thrum_play, target_os = "macos"),
    all(feature = "dev", not(target_arch = "wasm32"))
))]
pub(super) struct Stream {
    file: std::fs::File,
    bytes: u64,
    admitted: Option<u64>,
}

#[cfg(any(
    all(thrum_play, target_os = "macos"),
    all(feature = "dev", not(target_arch = "wasm32"))
))]
impl Stream {
    fn append(&mut self, value: &impl Serialize) -> Result {
        use std::io::Write;
        let mut line = serde_json::to_vec(value)
            .map_err(|why| Error::invalid("recording", why.to_string()))?;
        line.push(b'\n');
        if self.bytes + line.len() as u64 > FILE_LIMIT {
            return Err(Error::invalid(
                "recording",
                "file exceeds the recording limit",
            ));
        }
        self.file
            .write_all(&line)
            .and_then(|()| self.file.flush())
            .map_err(|why| Error::invalid("recording", why.to_string()))?;
        self.bytes += line.len() as u64;
        Ok(())
    }
}
const FILE_LIMIT: u64 = 128 * 1024 * 1024;
const COMMAND_LIMIT: usize = 8;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Start {
    #[serde(default = "crate::ids::Epoch::original")]
    epoch: crate::ids::Epoch,
    seed: u64,
    scene: restart::Restart,
    tool_entry: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    headless_match: bool,
    starting_values: super::save::StartingValues,
}

impl Start {
    pub(super) fn new(
        seed: u64,
        state: &AuthorityState,
        starting_values: super::save::StartingValues,
        headless_match: bool,
    ) -> Option<Self> {
        Some(Self {
            seed,
            epoch: state.resources.epoch(),
            scene: restart::Restart::at_start(state, state.entry_counts.unwrap_or_default())?,
            tool_entry: state.entry_counts.is_some(),
            headless_match,
            starting_values,
        })
    }
}

/// A portable record of a game's admitted input, with its committed tick digests.
///
/// ```
/// fn last(run: &thrum::Recording) -> Option<(u64, u64)> {
///     run.digests().last()
/// }
/// ```
pub struct Recording(RecordedRun);

#[derive(Clone, Serialize, Deserialize)]
struct RecordedRun {
    format: u32,
    rules: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<Start>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<super::reload::ReloadImage>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ended_at_reload: bool,
    /// Where each action sits in the recorded frames, so that rules which declare others can still
    /// take them by name. An older recording does not say.
    #[serde(default, skip_serializing_if = "Layout::is_empty")]
    actions: Layout,
    /// How to enter the scene of the image again, for rules the image does not fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restart: Option<restart::Restart>,
    /// The shared settings that somebody had moved from their starts when the run began. Any other
    /// stands where its rules put it. An older recording does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    moved: Option<Vec<String>>,
    initial_digest: u64,
    /// Where the game's own pause switch was at the root, while a tool held its clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_hold: Option<bool>,
    ticks: Vec<Committed>,
    /// The input that was flushed but has no outcome. It can be replayed,
    /// but is never presented as a verified commit or used in a trace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Box<Pending>>,
    /// Whether a file ended part way through a tick.
    #[serde(skip)]
    cut_off: bool,
    /// Set in a play that somebody sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sent: Option<sent::Sent>,
}

impl RecordedRun {
    /// What a file of this run begins with.
    #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
    fn without_ticks(&self) -> Self {
        Self {
            format: self.format,
            rules: self.rules.clone(),
            start: self.start.clone(),
            image: self.image.clone(),
            ended_at_reload: self.ended_at_reload,
            actions: self.actions.clone(),
            restart: self.restart.clone(),
            moved: self.moved.clone(),
            initial_digest: self.initial_digest,
            tool_hold: self.tool_hold,
            ticks: Vec::new(),
            pending: None,
            cut_off: false,
            sent: None,
        }
    }

    const fn initial_tick(&self) -> u64 {
        match &self.image {
            Some(image) => image.tick,
            None => 0,
        }
    }
}

/// How a run's frames are read by the rules that declare `maps`: `actions` is where the run says
/// each one sits, and `root` what its first world had admitted. None when they are frames of these
/// rules already, or when an older run does not say.
fn reading(actions: &Layout, root: Option<&Part>, maps: &Maps) -> Option<(Carry, Before)> {
    let current = maps.frame_layout();
    if actions.is_empty() || *actions == current {
        return None;
    }
    Some((Carry::between(actions, &current)?, Before::root(root)))
}

#[derive(Clone, Serialize, Deserialize)]
struct RecordedPlayer(#[serde(with = "crate::player::RecordingPlayer")] Player);

#[derive(Clone, Serialize, Deserialize)]
struct RecordedOffer(#[serde(with = "crate::input::offer::RecordingOffer")] crate::OfferId);

#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    tick: u64,
    input: Input,
}

#[derive(Clone, Serialize, Deserialize)]
struct Committed {
    tick: u64,
    digest: u64,
    input: Input,
    /// Where the game's own pause switch was at the commit, while a tool held its clock. The
    /// screen shows that, and not the tool's hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_hold: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    screen_events: Vec<super::observation::Observation>,
}

/// Retain the recording's displaced suffix in replay order, newest first.
/// Repeated rewinds prepend older entries without copying inputs or screen events.
#[derive(Default)]
pub(super) struct Displaced(Vec<Committed>);

impl Displaced {
    pub(super) fn rewind(&mut self, recording: &mut Recording, tick: u64, limit: usize) {
        let ticks = &mut recording.0.ticks;
        let split = ticks.partition_point(|entry| entry.tick <= tick);
        self.0.extend(ticks.drain(split..).rev());
        let over = self.0.len().saturating_sub(limit);
        self.0.drain(..over);
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl TestGame {
    /// History already owns this tick. Reattach exactly what had been observed
    /// on the old branch, even if several rewinds interleaved with replays.
    pub(super) fn rejoin_recording(&mut self) {
        let tick = self.committed_tick();
        let record = self.session.record_mut();
        let Some(recording) = &mut record.recording else {
            return;
        };
        if let Some(entry) = record.displaced.0.pop()
            && entry.tick == tick
        {
            record.screen_events.clear();
            recording.0.ticks.push(entry);
            return;
        }
        // Recording began after the rewind. The retained input is authoritative.
        match Input::capture(&self.session.world().authority().inputs) {
            Ok(input) => self.record_commit(input),
            Err(error) => {
                self.session.record_mut().recording = None;
                self.session.warnings().push(error.to_string());
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Portable {
    name: String,
    schema: u128,
    bytes: Vec<u8>,
}

impl Portable {
    fn new(value: &dyn Value) -> Result<Self> {
        Ok(Self {
            name: crate::names::presented(value.label()).into_owned(),
            schema: value.saved(),
            bytes: crate::data::value::encode(value)
                .ok_or_else(|| Error::invalid(value.label(), "value exceeds recording limit"))?,
        })
    }

    fn check(&self, value: ValueRef) -> Result<ValueRef> {
        // Recordings once named the whole declaration, comments and all.
        if ![value.saved(), value.schema(), value.former_schema()].contains(&self.schema) {
            return Err(Error::invalid(&self.name, "recorded input layout changed"));
        }
        Ok(value)
    }
}

pub(crate) use crate::input::orders::DevEdit;

/// A recorded pause request: the switch, or the sender's modal hold.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RecordedPause {
    Switch(bool),
    Hold(bool),
}

impl From<crate::runtime::PauseAsk> for RecordedPause {
    fn from(ask: crate::runtime::PauseAsk) -> Self {
        match ask {
            crate::runtime::PauseAsk::Switch(on) => Self::Switch(on),
            crate::runtime::PauseAsk::Hold(held) => Self::Hold(held),
        }
    }
}

impl From<RecordedPause> for crate::runtime::PauseAsk {
    fn from(ask: RecordedPause) -> Self {
        match ask {
            RecordedPause::Switch(on) => Self::Switch(on),
            RecordedPause::Hold(held) => Self::Hold(held),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Input {
    #[serde(with = "seat_frames")]
    frames: [crate::input::frame::RecordedFrame; SEAT_COUNT],
    // A recording from before modal holds keeps one switch request here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pause: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pause_by: Option<RecordedPlayer>,
    // Pause requests in the order admitted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pauses: Vec<(RecordedPlayer, RecordedPause)>,
    roster: Vec<RosterChange>,
    restore: Option<super::save::Piece>,
    cancel_restore: bool,
    #[cfg(feature = "multiplayer")]
    #[serde(default, skip_serializing_if = "super::save::profile::Input::is_empty")]
    profile: super::save::profile::Input,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lobby_continue: bool,
    scene: Option<Portable>,
    commands: Vec<(RecordedPlayer, Portable)>,
    settings: Vec<Portable>,
    replies: Vec<(RecordedPlayer, RecordedOffer, Portable)>,
    edit: Option<DevEdit>,
    // Always decode this flag, including in builds that do not link the dev link.
    time_step: bool,
}

/// Every seat's frame in a recording: the first four, and the rest in a tick where one of them had any.
mod seat_frames {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    use crate::{
        input::frame::RecordedFrame,
        player::{FIRST_SEATS, SEAT_COUNT},
    };

    pub(super) fn serialize<S: Serializer>(
        frames: &[RecordedFrame; SEAT_COUNT],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let neutral = |frame: &RecordedFrame| matches!(frame, RecordedFrame::Neutral);
        let further = !frames[FIRST_SEATS..].iter().all(neutral);
        frames[..if further { SEAT_COUNT } else { FIRST_SEATS }].serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[RecordedFrame; SEAT_COUNT], D::Error> {
        let kept = Vec::<RecordedFrame>::deserialize(deserializer)?;
        if kept.len() != FIRST_SEATS && kept.len() != SEAT_COUNT {
            return Err(D::Error::custom("a tick has frames of four seats or all"));
        }
        let mut kept = kept.into_iter();
        Ok(std::array::from_fn(|_| {
            kept.next().unwrap_or(RecordedFrame::Neutral)
        }))
    }
}

/// What becomes of a recorded input that the running rules cannot take: it is left out and said
/// here, or, with nowhere to say it, the whole tick is refused.
struct Terms<'a>(Option<&'a mut Vec<String>>);

impl Terms<'_> {
    const EVERY_INPUT: Terms<'static> = Terms(None);

    fn take<T>(&mut self, taken: Result<T>) -> Result<Option<T>> {
        match (taken, &mut self.0) {
            (Err(why), Some(left)) => {
                left.push(why.to_string());
                Ok(None)
            }
            (taken, _) => taken.map(Some),
        }
    }
}

impl Input {
    pub(super) fn capture(input: &TickInputs) -> Result<Self> {
        AdmittedInput::check(input)?;
        // A prepared edit refers to this world. Record the
        // original instruction so a replay can resolve it again.
        let TickInputs {
            frames,
            settings,
            #[cfg(feature = "dev")]
                edit: _,
            #[cfg(feature = "dev")]
            recorded_edit,
            #[cfg(feature = "dev")]
            time_step,
            pause,
            scene,
            restore,
            cancel_restore,
            #[cfg(feature = "multiplayer")]
            lobby_continue,
            #[cfg(feature = "multiplayer")]
            profile,
            commands,
            replies,
            roster,
        } = input;
        Ok(Self {
            frames: frames.map(OfferedFrame::record),
            pause: None,
            pause_by: None,
            pauses: pause
                .iter()
                .map(|request| {
                    (
                        RecordedPlayer(request.player),
                        RecordedPause::from(request.ask),
                    )
                })
                .collect(),
            roster: roster.clone(),
            restore: restore.clone(),
            cancel_restore: *cancel_restore,
            #[cfg(feature = "multiplayer")]
            profile: profile.clone(),
            #[cfg(feature = "multiplayer")]
            lobby_continue: *lobby_continue,
            #[cfg(not(feature = "multiplayer"))]
            lobby_continue: false,
            scene: scene.as_deref().map(Portable::new).transpose()?,
            commands: commands
                .iter()
                .map(|message| {
                    Ok((
                        RecordedPlayer(message.player),
                        Portable::new(message.value.as_ref())?,
                    ))
                })
                .collect::<Result<_>>()?,
            settings: settings
                .iter()
                .map(|value| Portable::new(value.as_ref()))
                .collect::<Result<_>>()?,
            replies: replies
                .iter()
                .map(|reply| {
                    let (player, id) = reply.key();
                    Ok((
                        RecordedPlayer(player),
                        RecordedOffer(id),
                        Portable::new(reply.choice())?,
                    ))
                })
                .collect::<Result<_>>()?,
            #[cfg(feature = "dev")]
            edit: recorded_edit.clone(),
            #[cfg(not(feature = "dev"))]
            edit: None,
            #[cfg(feature = "dev")]
            time_step: *time_step,
            #[cfg(not(feature = "dev"))]
            time_step: false,
        })
    }

    fn decode(self, game: &TestGame) -> Result<TickInputs> {
        self.decode_on(game, Terms::EVERY_INPUT)
    }

    fn decode_on(self, game: &TestGame, mut terms: Terms<'_>) -> Result<TickInputs> {
        if !cfg!(feature = "dev") && (self.time_step || self.edit.is_some()) {
            return Err(Error::invalid(
                "recording",
                "requires a build with dev enabled",
            ));
        }
        if self.lobby_continue && !cfg!(feature = "multiplayer") {
            return Err(Error::invalid(
                "recording",
                "Continue requires a build with multiplayer enabled",
            ));
        }
        if self.commands.len() > TickInputs::MAX_COMMANDS
            || self
                .commands
                .iter()
                .any(|(player, _)| player.0.seat() >= SEAT_COUNT)
            || self
                .pause_by
                .as_ref()
                .is_some_and(|player| self.pause.is_none() || player.0.seat() >= SEAT_COUNT)
            || (self.pause.is_some() && !self.pauses.is_empty())
            || self.pauses.len() > TickInputs::MAX_PAUSES
            || self
                .pauses
                .iter()
                .any(|(player, _)| player.0.seat() >= SEAT_COUNT)
            || self.roster.iter().any(|edit| !edit.valid_seat())
        {
            return Err(Error::invalid(
                "recording",
                "invalid command budget or seat",
            ));
        }
        let program = game.definition.program();
        let commands = self
            .commands
            .into_iter()
            .map(|(RecordedPlayer(player), portable)| {
                let reader = program
                    .command_readers
                    .iter()
                    .find(|reader| crate::names::recorded_as(reader.name, &portable.name))
                    .ok_or_else(|| {
                        Error::invalid(&portable.name, "recorded command is not registered")
                    })?;
                let value = (reader.decode)(&portable.bytes, program.content.as_ref())
                    .map_err(|why| Error::invalid(&portable.name, why))?;
                Ok(Message {
                    player,
                    value: portable.check(value)?,
                })
            })
            .filter_map(|taken| terms.take(taken).transpose())
            .collect::<Result<_>>()?;
        let settings = self
            .settings
            .into_iter()
            .map(|portable| {
                #[cfg(feature = "multiplayer")]
                if let Some(value) = super::multiplayer::lobby::decode_ready(
                    &portable.name,
                    &portable.bytes,
                    &program.content,
                ) {
                    return portable
                        .check(value.map_err(|why| Error::invalid(&portable.name, why))?);
                }
                #[cfg(feature = "multiplayer")]
                if let Some(setup) = program
                    .lobby_setup
                    .filter(|setup| crate::names::recorded_as(setup.name, &portable.name))
                {
                    return portable.check(
                        (setup.decode)(&portable.bytes, program.content.as_ref())
                            .map_err(|why| Error::invalid(&portable.name, why))?,
                    );
                }
                let setting = game
                    .definition
                    .shared_settings()
                    .iter()
                    .find(|setting| crate::names::recorded_as(setting.name, &portable.name))
                    .ok_or_else(|| {
                        Error::invalid(&portable.name, "recorded setting is not registered")
                    })?;
                let value = (setting.decode)(&portable.bytes, program.content.as_ref())
                    .map_err(|why| Error::invalid(&portable.name, why))?;
                portable.check(value)
            })
            .filter_map(|taken| terms.take(taken).transpose())
            .collect::<Result<_>>()?;
        let scene = self
            .scene
            .map(|scene| scene.check(program.read_scene(&scene.name, &scene.bytes)?))
            .transpose();
        let scene = terms.take(scene)?.flatten();
        let replies = self
            .replies
            .into_iter()
            .map(|(RecordedPlayer(player), RecordedOffer(id), choice)| {
                game.session.world().state().offers.replay_reply(
                    player,
                    id,
                    choice.schema,
                    &choice.bytes,
                )
            })
            .filter_map(|taken| terms.take(taken).transpose())
            .collect::<Result<_>>()?;
        #[cfg(feature = "dev")]
        let edit = self
            .edit
            .as_ref()
            .map(|edit| game.prepare_recorded_edit(edit))
            .transpose();
        #[cfg(feature = "dev")]
        let edit = terms.take(edit)?.flatten();
        let mut frames = Box::new([OfferedFrame::Neutral; SEAT_COUNT]);
        for (frame, recorded) in frames.iter_mut().zip(self.frames) {
            *frame = recorded.into_frame()?;
        }
        Ok(TickInputs {
            frames,
            // An older recording's one request is read as the switch, worked by
            // the player it names.
            pause: self
                .pause
                .map(|on| crate::runtime::PauseRequest {
                    player: self.pause_by.map_or(Player::FIRST, |RecordedPlayer(p)| p),
                    ask: crate::runtime::PauseAsk::Switch(on),
                })
                .into_iter()
                .chain(
                    self.pauses
                        .into_iter()
                        .map(
                            |(RecordedPlayer(player), ask)| crate::runtime::PauseRequest {
                                player,
                                ask: ask.into(),
                            },
                        ),
                )
                .collect(),
            roster: self.roster,
            restore: self.restore,
            cancel_restore: self.cancel_restore,
            #[cfg(feature = "multiplayer")]
            profile: self.profile,
            #[cfg(feature = "multiplayer")]
            lobby_continue: self.lobby_continue,
            scene,
            commands,
            settings,
            replies,
            #[cfg(feature = "dev")]
            edit,
            #[cfg(feature = "dev")]
            recorded_edit: None,
            #[cfg(feature = "dev")]
            time_step: self.time_step,
        })
    }
}

impl Recording {
    /// Read a recording from a native file.
    ///
    /// ```
    /// fn open() -> thrum::Result<thrum::Recording> { thrum::Recording::read("roof.run") }
    /// ```
    /// # Errors
    /// The file could not be read, or its format or length is invalid.
    pub fn read(file: impl AsRef<Path>) -> Result<Self> {
        let path = file.as_ref();
        let error =
            |why: std::io::Error| Error::invalid(path.display().to_string(), why.to_string());
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(error)?
            .take(FILE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(error)?;
        Self::from_bytes(&bytes)
    }

    /// Decode verified take bytes with the same limits and format checks as [`Self::read`].
    ///
    /// ```
    /// assert!(thrum::Recording::from_bytes(b"not a recording").is_err());
    /// ```
    ///
    /// # Errors
    /// The length, encoding, frame order or recording format is invalid.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() as u64 > FILE_LIMIT {
            return Err(Error::invalid(
                "recording",
                "file exceeds the recording limit",
            ));
        }
        let bytes = &*sent::unpacked(bytes)?;
        let decode_error = |why: serde_json::Error| Error::invalid("recording", why.to_string());
        let mut run = if let Some(stream) = bytes.strip_prefix(STREAM) {
            RecordedRun::read_stream(stream, true)?
        } else if let Some(stream) = bytes.strip_prefix(ORIGINAL) {
            RecordedRun::read_stream(stream, false)?
        } else {
            serde_json::from_slice(bytes).map_err(decode_error)?
        };
        if let Some(pending) = &run.pending {
            let last = run
                .ticks
                .last()
                .map_or_else(|| run.initial_tick(), |entry| entry.tick);
            if last.checked_add(1) != Some(pending.tick) {
                return Err(Error::invalid(
                    "recording",
                    "pending input is not the next tick",
                ));
            }
            run.cut_off = true;
        }
        if run.format != FORMAT {
            return Err(Error::invalid("recording", "unrecognized recording format"));
        }
        Ok(Self(run))
    }

    /// Write a recorded run to a native file.
    ///
    /// ```
    /// fn retain(run: &thrum::Recording) -> thrum::Result { run.write("roof.run") }
    /// ```
    /// # Errors
    /// The file could not be written, or the recording exceeds the file limit.
    pub fn write(&self, file: impl AsRef<Path>) -> Result {
        let path = file.as_ref();
        let bytes = serde_json::to_vec(&self.0)
            .map_err(|why| Error::invalid("recording", why.to_string()))?;
        if bytes.len() as u64 > FILE_LIMIT {
            return Err(Error::invalid(
                "recording",
                "file exceeds the recording limit",
            ));
        }
        std::fs::write(path, bytes)
            .map_err(|why| Error::invalid(path.display().to_string(), why.to_string()))
    }

    /// Iterate over the recorded digests, including the initial tick.
    ///
    /// ```
    /// fn ticks(run: &thrum::Recording) -> usize { run.digests().count() }
    /// ```
    pub fn digests(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        std::iter::once((self.0.initial_tick(), self.0.initial_digest))
            .chain(self.0.ticks.iter().map(|entry| (entry.tick, entry.digest)))
    }

    /// Whether the file ended part way through a tick, as when the game that made it was stopped. The
    /// digests include every completed tick. A complete final input without
    /// its outcome replays once without a digest check.
    ///
    /// ```
    /// fn whole(run: &thrum::Recording) -> bool { !run.cut_off() }
    /// ```
    pub const fn cut_off(&self) -> bool {
        self.0.cut_off
    }

    /// Whether this recording ended because of a live code reload.
    ///
    /// ```
    /// fn reloaded(run: &thrum::Recording) -> bool { run.ended_at_reload() }
    /// ```
    pub const fn ended_at_reload(&self) -> bool {
        self.0.ended_at_reload
    }

    /// Whether this recording starts from an installed reload world image.
    ///
    /// ```
    /// fn from_image(run: &thrum::Recording) -> bool { run.starts_from_image() }
    /// ```
    pub const fn starts_from_image(&self) -> bool {
        self.0.image.is_some()
    }

    /// The tick this recording starts at: 0 for one begun at the game's entry, or the tick of
    /// its world image.
    ///
    /// ```
    /// fn first(run: &thrum::Recording) -> u64 { run.first_tick() }
    /// ```
    pub const fn first_tick(&self) -> u64 {
        self.0.initial_tick()
    }

    /// The identity of the rule set this recording was made under, as 64 hexadecimal digits.
    ///
    /// ```
    /// fn rules(run: &thrum::Recording) -> &str { run.__rules() }
    /// ```
    #[doc(hidden)]
    pub fn __rules(&self) -> &str {
        &self.0.rules
    }

    /// The part of this recording after a world image taken while it was made, rooted at that
    /// image. The image comes from `__take_reload_handoff` at any tick the recording covers.
    /// What the screen showed before that tick is not part of the image.
    ///
    /// ```
    /// fn turn(run: thrum::Recording, start: &str) -> thrum::Result<thrum::Recording> {
    ///     run.__starting_from(start)
    /// }
    /// ```
    ///
    /// # Errors
    /// The handoff is malformed, or the recording does not hold its tick.
    #[doc(hidden)]
    pub fn __starting_from(self, handoff_json: &str) -> Result<Self> {
        let handoff: super::reload::ReloadHandoff = serde_json::from_str(handoff_json)
            .map_err(|error| Error::invalid("start state", error.to_string()))?;
        let tick = handoff.image.tick;
        let initial_digest = self
            .digests()
            .find_map(|(at, digest)| (at == tick).then_some(digest))
            .ok_or_else(|| {
                Error::invalid(
                    "start state",
                    format!("the recording does not hold its tick, {tick}"),
                )
            })?;
        let Self(mut run) = self;
        let before = run.ticks.partition_point(|entry| entry.tick <= tick);
        if let Some(last) = run.ticks.drain(..before).next_back() {
            run.tool_hold = last.tool_hold;
        }
        run.start = None;
        run.image = Some(handoff.image);
        run.restart = handoff.restart;
        run.initial_digest = initial_digest;
        Ok(Self(run))
    }

    pub(super) fn truncate(&mut self, tick: u64) {
        self.0
            .ticks
            .truncate(self.0.ticks.partition_point(|entry| entry.tick <= tick));
    }
}

impl TestGame {
    /// Admit a command from the solo player at the next committed tick.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Command)] struct Buy(u16);
    /// fn buy(game: &mut thrum::TestGame) { let _ = game.send(Buy(12)); }
    /// ```
    pub fn send(&mut self, command: impl Command) -> Delivery {
        if self.screens.active().primary().submission.outbox_closed
            || self.session.controls().pending_commands.len() == COMMAND_LIMIT
        {
            return Delivery::Closed;
        }
        let Some(message) = Message::new(Player::FIRST, command) else {
            return Delivery::Closed;
        };
        self.session.controls_mut().pending_commands.push(message);
        Delivery::Queued
    }

    /// Record admitted inputs from this point of the game.
    ///
    /// A recording begun at the game's entry starts from its seed and first scene. One begun
    /// after the test changed the world, or after it stepped, starts from an image of the world
    /// as it is now, and its first tick is this one.
    ///
    /// ```
    /// fn start(game: &mut thrum::TestGame) -> thrum::Result { game.start_recording() }
    /// ```
    /// # Errors
    /// The rules are not checkable or the world cannot be written as an image.
    pub fn start_recording(&mut self) -> Result {
        let rules = self.definition.rules_digest().ok_or_else(unchecked)?;
        let digest = self.digest();
        let at_entry = self.session.record().initial_digest == Some(digest)
            && self.session.world().tick()
                == self
                    .session
                    .record()
                    .initial_image
                    .as_ref()
                    .map_or(0, |image: &super::reload::ReloadImage| image.tick);
        let (start, image) = match (
            &self.session.record().initial_image,
            &self.session.record().initial_entry,
        ) {
            (Some(image), _) if at_entry => (None, Some(image.clone())),
            (None, Some(start)) if at_entry => (Some(start.clone()), None),
            _ => (None, Some(self.world_image("recording")?)),
        };
        self.session.record_mut().screen_events.clear();
        self.session.record_mut().displaced.clear();
        self.session.record_mut().recording = Some(Recording(RecordedRun {
            format: FORMAT,
            rules: rules.into(),
            start,
            image,
            ended_at_reload: false,
            actions: self.definition.program().input.frame_layout(),
            restart: None,
            moved: Some(self.moved_settings()?),
            initial_digest: digest,
            tool_hold: self.screens.active().primary().tool_hold,
            ticks: Vec::new(),
            pending: None,
            cut_off: false,
            sent: None,
        }));
        Ok(())
    }

    /// A change the test made between ticks is not an input, so a recording in progress starts
    /// again from the world as the change left it.
    pub(super) fn restart_recording_after_change(&mut self) -> Result {
        #[cfg(feature = "dev")]
        {
            self.session.record_mut().edits += 1;
        }
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        if self.session.record().recorded_file.is_some() {
            return Ok(());
        }
        let Some(recording) = &self.session.record().recording else {
            return Ok(());
        };
        let image = self.world_image("recording")?;
        let digest = self.digest();
        let run = &recording.0;
        let restarted = RecordedRun {
            format: run.format,
            rules: run.rules.clone(),
            start: None,
            image: Some(image),
            ended_at_reload: false,
            actions: run.actions.clone(),
            restart: None,
            moved: Some(self.moved_settings()?),
            initial_digest: digest,
            tool_hold: self.screens.active().primary().tool_hold,
            ticks: Vec::new(),
            pending: None,
            cut_off: false,
            sent: None,
        };
        self.session.record_mut().screen_events.clear();
        self.session.record_mut().displaced.clear();
        self.session.record_mut().recording = Some(Recording(restarted));
        Ok(())
    }

    /// Finish recording and return its committed history.
    ///
    /// ```
    /// fn finish(game: &mut thrum::TestGame) -> Option<thrum::Recording> {
    ///     game.finish_recording()
    /// }
    /// ```
    pub const fn finish_recording(&mut self) -> Option<Recording> {
        self.session.record_mut().recording.take()
    }

    /// End an active recording at a live code reload, marking it as ended at reload.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// assert!(game.__finish_recording_at_reload().is_none());
    /// ```
    #[doc(hidden)]
    pub fn __finish_recording_at_reload(&mut self) -> Option<Recording> {
        self.finish_recording_at_reload()
    }

    pub(crate) fn finish_recording_at_reload(&mut self) -> Option<Recording> {
        let mut recording = self.session.record_mut().recording.take()?;
        recording.0.ended_at_reload = true;
        Some(recording)
    }

    #[cfg(any(
        all(thrum_play, target_os = "macos"),
        all(feature = "dev", not(target_arch = "wasm32"))
    ))]
    pub(super) fn record_to_file(&mut self, path: &Path) -> Result {
        use std::io::Write;
        self.start_recording()?;
        let error =
            |why: std::io::Error| Error::invalid(path.display().to_string(), why.to_string());
        let mut file = std::fs::File::create(path).map_err(error)?;
        file.write_all(STREAM).map_err(error)?;
        let mut stream = Stream {
            file,
            bytes: STREAM.len() as u64,
            admitted: None,
        };
        stream.append(
            &self
                .session
                .record()
                .recording
                .as_ref()
                .expect("started recording")
                .0,
        )?;
        self.session.record_mut().recorded_file = Some(stream);
        Ok(())
    }

    /// Flush admitted input before a rule can hang. A cancelled restore may
    /// replace that admission at the same endpoint. An ordinary refusal ends it.
    pub(super) fn write_admission(&mut self, input: Option<&Input>) {
        if self.session.record().recording.is_none() {
            return;
        }
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        {
            let tick = self.committed_tick().saturating_add(1);
            #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
            self.keep_admission(tick, input);
            if let Some(stream) = &mut self.session.record_mut().recorded_file {
                let sent = match input {
                    Some(input) => stream.begin(tick, input),
                    None => stream.refuse(tick),
                };
                if let Err(why) = sent {
                    self.end_stream(tick, &why);
                }
            }
        }
        #[cfg(not(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        )))]
        let _ = input;
    }

    #[cfg(any(
        all(thrum_play, target_os = "macos"),
        all(feature = "dev", not(target_arch = "wasm32"))
    ))]
    fn end_stream(&mut self, tick: u64, why: &Error) {
        self.session.record_mut().recorded_file = None;
        #[cfg(feature = "dev")]
        let retained = self.session.record().trace_live.is_some();
        #[cfg(not(feature = "dev"))]
        let retained = false;
        if !retained {
            self.session.record_mut().recording = None;
        }
        self.session.warnings().push(format!(
            "T0905: the recording ends before tick {tick}, and play goes on: {}",
            why.why()
        ));
    }

    /// Add a committed tick. A file that cannot take it ends there, and play goes on.
    pub(super) fn record_commit(&mut self, input: Input) {
        self.record_known(input, None);
    }

    pub(super) fn record_known(&mut self, input: Input, digest: Option<u64>) {
        let entry = Committed {
            screen_events: std::mem::take(&mut self.session.record_mut().screen_events),
            tick: self.session.world().tick(),
            digest: digest.unwrap_or_else(|| self.digest()),
            input,
            tool_hold: self.screens.active().primary().tool_hold,
        };
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        {
            let state = self.session.record_mut();
            if let Some(stream) = &mut state.recorded_file {
                #[cfg(feature = "dev")]
                let retained = state.trace_live.is_some();
                #[cfg(not(feature = "dev"))]
                let retained = false;
                if let Err(error) = stream.finish(&entry) {
                    self.end_stream(entry.tick, &error);
                }
                if !retained {
                    return;
                }
            }
        }
        #[cfg(feature = "dev")]
        let observations = entry.screen_events.len();
        if let Some(recording) = &mut self.session.record_mut().recording {
            recording.0.ticks.push(entry);
        }
        #[cfg(feature = "dev")]
        self.rotate_history(observations);
        #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
        self.keep_run();
    }
}

impl Game {
    /// Replay a file under the current rules and return the game at its ending committed tick.
    ///
    /// ```
    /// fn replay(game: thrum::Game) -> thrum::Result<thrum::TestGame> {
    ///     game.play_recording("roof.run")
    /// }
    /// ```
    /// # Errors
    /// The rules are not checkable, the file is invalid, an input is no longer compatible,
    /// or identical rules diverge from the recording.
    pub fn play_recording(self, file: impl AsRef<Path>) -> Result<TestGame> {
        self.play_run(Recording::read(file)?)
    }

    /// Replay an in-memory recording under the current rules.
    ///
    /// ```
    /// fn replay(game: thrum::Game, run: thrum::Recording) -> thrum::Result<thrum::TestGame> {
    ///     game.play_run(run)
    /// }
    /// ```
    /// # Errors
    /// The rules are not checkable, an input is no longer compatible, or identical rules diverge.
    pub fn play_run(self, run: Recording) -> Result<TestGame> {
        let mut game = self.open_recording(run)?;
        while game.session.replaying() {
            game.replay_commit()?;
        }
        game.session.resume_after_replay();
        // The tool that held the clock is gone, and the switch is the game's again.
        game.screens.active_mut().primary_mut().tool_hold = None;
        Ok(game)
    }

    pub(super) fn open_recording(self, run: Recording) -> Result<TestGame> {
        self.open_playback(run)
    }

    #[cfg(feature = "dev")]
    fn recording_root(
        self,
        start: Option<Start>,
        image: Option<super::reload::ReloadImage>,
        compare: bool,
        initial_digest: u64,
    ) -> Result<TestGame> {
        self.replay_root(start, image, compare, initial_digest)
    }
}

/// A file opened at startup needs a fresh description. A running tool owns
/// the exact validated revision and starts an independent run from it.
trait ReplaySource: Sized {
    fn replay_digest(&self) -> Option<&'static str>;

    fn launch_replay(
        self,
        starting: Option<super::save::StartingValues>,
        seed: u64,
        entry: restart::Entry,
    ) -> Result<TestGame>;

    fn open_playback(self, Recording(run): Recording) -> Result<TestGame> {
        let rules = self.replay_digest().ok_or_else(unchecked)?;
        let compare = rules == run.rules;
        let first = run.initial_tick();
        let last = run.ticks.last().map_or(first, |entry| entry.tick);
        let part = run.image.as_ref().and_then(|image| image.input.clone());
        let mut game = self.replay_root(run.start, run.image, compare, run.initial_digest)?;
        game.screens.active_mut().primary_mut().tool_hold = run.tool_hold;
        if run.sent.is_some() {
            game.session.record_mut().audience = Audience::Receiver;
        }
        let maps = &game.definition.program().input;
        let carry = reading(&run.actions, part.as_ref(), maps);
        // A recording with no commit is a playback too, so a trace of its root still knows which
        // rules made it.
        game.session.begin_replay(Playback {
            compare,
            rules: run.rules,
            carry,
            first,
            last,
            remaining: run.ticks.into_iter().peekable(),
            pending: run.pending,
        });
        if run.cut_off {
            game.session.warnings().push(format!(
                "T0904: the recording was cut off. The last verified tick is {last}. Any remaining complete input replays without a digest."
            ));
        }
        Ok(game)
    }

    fn replay_root(
        self,
        start: Option<Start>,
        image: Option<super::reload::ReloadImage>,
        compare: bool,
        initial_digest: u64,
    ) -> Result<TestGame> {
        let (seed, initial_tick, starting, entry) = match (start, image) {
            (Some(start), None) => (
                start.seed,
                0,
                Some(start.starting_values),
                restart::Entry::Replay {
                    epoch: start.epoch,
                    start: start.scene,
                    restore_counts: start.tool_entry,
                    headless: start.headless_match,
                },
            ),
            (None, Some(image)) => (0, image.tick, None, restart::Entry::ReplayImage(image)),
            _ => {
                return Err(Error::invalid(
                    "recording",
                    "recording must have either a scene entry or a world image root",
                ));
            }
        };
        let game = self.launch_replay(starting, seed, entry)?;
        verify(&game, compare, initial_tick, initial_digest)?;
        Ok(game)
    }
}

impl ReplaySource for Game {
    fn replay_digest(&self) -> Option<&'static str> {
        self.__rules_digest()
    }

    fn launch_replay(
        mut self,
        starting: Option<super::save::StartingValues>,
        seed: u64,
        entry: restart::Entry,
    ) -> Result<TestGame> {
        if let Some(values) = starting {
            self.description.save_setup = super::save::Setup::replay(values);
        }
        let value = (self.first)();
        self.start_with_entry(value, seed, super::DEFAULT_HISTORY, &entry)
    }
}

#[cfg(feature = "dev")]
impl ReplaySource for &std::sync::Arc<super::GameDefinition> {
    fn replay_digest(&self) -> Option<&'static str> {
        self.rules_digest()
    }

    fn launch_replay(
        self,
        starting: Option<super::save::StartingValues>,
        seed: u64,
        entry: restart::Entry,
    ) -> Result<TestGame> {
        if self.program().epoch != entry.epoch() {
            return Err(Error::invalid(
                "recording",
                "the retained root belongs to a different digest epoch",
            ));
        }
        // Never open the live game's files from the replay. A world image
        // carries its slots, and an entry root carries its starting values.
        let launch = super::Launch {
            diagnostics: crate::fault::Diagnostics::default(),
            value: self.first(),
            setup: super::save::Setup::replay(starting.unwrap_or_default()),
            crew: Some(thrum_core::sim::CrewPolicy::Serial),
            // This root also serves an explicit time jump. Only open_playback
            // installs a cursor that owns the next input.
            mode: super::SessionMode::Solo,
            overrides: Vec::new(),
        };
        self.start(launch, seed, super::DEFAULT_HISTORY, &entry)
    }
}

#[cfg_attr(
    not(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )),
    expect(
        dead_code,
        reason = "only a trace names the recording's rules and range"
    )
)]
pub(super) struct Playback {
    compare: bool,
    /// The rule-set identity the recording was made under.
    rules: String,
    /// How the recorded frames are read, when these rules declare other actions.
    carry: Option<(Carry, Before)>,
    first: u64,
    last: u64,
    remaining: std::iter::Peekable<std::vec::IntoIter<Committed>>,
    pending: Option<Box<Pending>>,
}

/// A complete entry has a recorded outcome. At the end of a cut-off
/// recording there can also be one input with no outcome to check.
pub(super) struct ReplayStep(RecordedStep);

enum RecordedStep {
    Complete(Committed, bool),
    LastInput(Pending),
}

impl Playback {
    pub(super) fn read(&mut self, world: &super::WorldRun) -> Result<Option<ReplayStep>> {
        let step = if let Some(mut entry) = self.remaining.next() {
            self.translate(world, entry.tick, &mut entry.input)?;
            RecordedStep::Complete(entry, self.compare)
        } else if let Some(mut last) = self.pending.take() {
            self.translate(world, last.tick, &mut last.input)?;
            RecordedStep::LastInput(*last)
        } else {
            return Ok(None);
        };
        Ok(Some(ReplayStep(step)))
    }

    pub(super) fn at_end(&self) -> bool {
        self.remaining.len() == 0 && self.pending.is_none()
    }

    fn translate(&mut self, world: &super::WorldRun, tick: u64, input: &mut Input) -> Result {
        if let Some((carry, before)) = &mut self.carry {
            let maps = &world.state().players.input;
            let gone = before.carry(carry, &mut input.frames, maps);
            if let Some(gone) = gone.first() {
                return Err(Error::invalid(
                    "recording",
                    format!("it works {gone} at tick {tick}, an action these rules do not have"),
                ));
            }
        }
        Ok(())
    }
}

impl TestGame {
    pub(super) fn replay_commit(&mut self) -> Result {
        let result = self.apply_recorded_input();
        self.session.settle_replay(&result);
        result
    }

    fn apply_recorded_input(&mut self) -> Result {
        match self.session.replay_input()? {
            Some(ReplayStep(RecordedStep::Complete(entry, compare))) => {
                self.replay_entry(entry, compare)
            }
            Some(ReplayStep(RecordedStep::LastInput(pending))) => {
                let input = pending.input.decode(self)?;
                self.step_admitted(&input)
            }
            None => Ok(()),
        }
    }

    fn replay_entry(&mut self, entry: Committed, compare: bool) -> Result {
        if self.session.world().tick().saturating_add(1) != entry.tick {
            return Err(Error::invalid(
                "recording",
                "committed ticks are not consecutive",
            ));
        }
        let input = entry.input.decode(self)?;
        self.step_admitted(&input)?;
        self.screens.active_mut().primary_mut().tool_hold = entry.tool_hold;
        verify(self, compare, entry.tick, entry.digest)
    }

    /// The number of commits since this world started, including ticks committed during pause.
    ///
    /// ```
    /// let game = thrum::Game::new("Ship").scene(|_: &mut thrum::Scene| {}).test()?;
    /// assert_eq!(game.committed_tick(), 0);
    /// # Ok::<(), thrum::Error>(())
    /// ```
    pub fn committed_tick(&self) -> u64 {
        self.session.world().tick()
    }
}

fn verify(game: &TestGame, compare: bool, tick: u64, expected: u64) -> Result {
    if compare && game.digest() != expected {
        if tick == 0 {
            // No input was taken yet, so what the world is made of is not what it was.
            return Err(Error::refused(
                "T0401",
                "recording",
                "the world begins otherwise than the recorded one did",
                "A level file, a model, a setting or content was saved since. Bring back the one that it was recorded with, or record it again.",
            ));
        }
        return Err(Error::invalid(
            "recording",
            format!("digest mismatch at committed tick {tick}"),
        ));
    }
    Ok(())
}

pub(super) fn unchecked() -> Error {
    Error::refused(
        "T0209",
        "recording",
        "recordings need checkable rules",
        "Put rules in mod rules { .. } and add .add(rules_module!(crate::rules)). Then run thrum check.",
    )
}

/// The input of a recording, for a play whose world follows another seed or other settings.
#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
pub(super) struct Hands {
    start: Start,
    inputs: std::vec::IntoIter<Committed>,
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
impl Hands {
    pub(super) fn read(file: &Path) -> Result<Self> {
        let Recording(run) = Recording::read(file)?;
        let start = run.start.ok_or_else(|| {
            Error::invalid(
                file.display().to_string(),
                "it starts from an image of the world, as one does that was begun part way through a play or by a playtest with settings of its own. Use one that starts with its scene, such as `thrum run --record best.thrum-rec` keeps",
            )
        })?;
        Ok(Self {
            start,
            inputs: run.ticks.into_iter(),
        })
    }

    pub(super) fn epoch(&self) -> crate::ids::Epoch {
        self.start.epoch
    }

    /// The recorded entry belongs to a run. Reuse the declarations of its digest epoch.
    pub(super) fn entry(&self) -> (restart::Entry, super::save::Setup) {
        let Start {
            scene,
            tool_entry,
            headless_match,
            starting_values,
            epoch,
            ..
        } = self.start.clone();
        let entry = restart::Entry::Replay {
            epoch,
            start: scene,
            restore_counts: tool_entry,
            headless: headless_match,
        };
        (entry, super::save::Setup::replay(starting_values))
    }

    /// Play the next recorded tick. False once there is none.
    pub(super) fn step(&mut self, game: &mut TestGame) -> Result<bool> {
        let Some(entry) = self.inputs.next() else {
            return Ok(false);
        };
        let input = entry.input.decode(game)?;
        let again = game
            .session
            .record()
            .recording
            .is_some()
            .then(|| Input::capture(&input))
            .transpose()?;
        if let Some(again) = &again {
            game.write_admission(Some(again));
        }
        if let Err(why) = game.step_admitted(&input) {
            if again.is_some() {
                game.write_admission(None);
            }
            return Err(why);
        }
        if let Some(again) = again {
            game.record_commit(again);
        }
        Ok(true)
    }
}

impl super::TestSetup {
    /// Replay from the recording's entry, ignoring the test's local slot fixtures.
    ///
    /// ```
    /// fn replay(setup: thrum::TestSetup) -> thrum::Result<thrum::TestGame> {
    ///     setup.play_recording("run.thrum")
    /// }
    /// ```
    /// # Errors
    /// The file could not be read, or replay refused it.
    pub fn play_recording(self, file: impl AsRef<Path>) -> Result<TestGame> {
        self.game.play_recording(file)
    }
}

#[cfg(all(test, feature = "multiplayer"))]
mod match_tests {
    use super::{Error, Recording, Result};

    impl Recording {
        #[cfg(feature = "multiplayer")]
        pub(in crate::game) fn checkpoint_is_only_at_entry(&self, slot: crate::Slot) -> bool {
            let Some(start) = &self.0.start else {
                return false;
            };
            start.starting_values.contains_key(slot.name())
                && self
                    .0
                    .ticks
                    .iter()
                    .all(|commit| commit.input.restore.is_none())
        }

        pub(in crate::game) fn copied_for_replay(&self) -> Result<Self> {
            Self::from_bytes(
                &serde_json::to_vec(&self.0)
                    .map_err(|why| Error::invalid("recording", why.to_string()))?,
            )
        }
    }
}
