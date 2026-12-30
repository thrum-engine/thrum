use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::restart;
use crate::{
    Error, Player, Result,
    input::frame::{
        Maps, OfferedFrame,
        carry::{Before, Carry, Layout, Part},
    },
    player::{RosterChange, SEAT_COUNT},
    run::input::{AdmittedInput, TickInputs},
    runtime::{AuthorityState, Value, ValueRef},
};

#[cfg(feature = "dev")]
pub(super) mod carried;
mod envelope;
#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
pub(super) mod kept;
#[cfg(feature = "dev")]
pub(super) mod live;
mod sent;
pub(super) mod state;
pub(super) use envelope::Audience;
pub(super) use envelope::FILE_LIMIT;
#[cfg(all(
    feature = "dev",
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(super) mod trace;

#[cfg(test)]
mod tests;

pub(super) const FORMAT: u32 = 1;
mod lines;
const ORIGINAL: &[u8] = b"THRUM RUN 1\n";
pub(super) const STREAM: &[u8] = b"THRUM RUN 2\n";

#[cfg(any(
    all(thrum_play, target_os = "macos"),
    all(feature = "dev", not(target_arch = "wasm32"))
))]
pub(super) struct Stream {
    pub(super) file: std::fs::File,
    pub(super) bytes: u64,
    pub(super) admitted: Option<u64>,
}

#[cfg(any(
    all(thrum_play, target_os = "macos"),
    all(feature = "dev", not(target_arch = "wasm32"))
))]
impl Stream {
    pub(super) fn append(&mut self, value: &impl Serialize) -> Result {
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

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Start {
    #[serde(default = "crate::ids::Epoch::original")]
    pub(super) epoch: crate::ids::Epoch,
    pub(super) seed: u64,
    pub(super) scene: restart::Restart,
    pub(super) tool_entry: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) headless_match: bool,
    pub(super) starting_values: super::save::StartingValues,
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
pub struct Recording(pub(super) RecordedRun);

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct RecordedRun {
    pub(super) format: u32,
    pub(super) rules: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) start: Option<Start>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) image: Option<super::session::handoff::ReloadImage>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) ended_at_reload: bool,
    /// Where each action sits in the recorded frames, so that rules which declare others can still
    /// take them by name. An older recording does not say.
    #[serde(default, skip_serializing_if = "Layout::is_empty")]
    pub(super) actions: Layout,
    /// How to enter the scene of the image again, for rules the image does not fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) restart: Option<restart::Restart>,
    /// The shared settings that somebody had moved from their starts when the run began. Any other
    /// stands where its rules put it. An older recording does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) moved: Option<Vec<String>>,
    pub(super) initial_digest: u64,
    /// Where the game's own pause switch was at the root, while a tool held its clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) tool_hold: Option<bool>,
    pub(super) ticks: Vec<Committed>,
    /// The input that was flushed but has no outcome. It can be replayed,
    /// but is never presented as a verified commit or used in a trace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pending: Option<Box<Pending>>,
    /// Whether a file ended part way through a tick.
    #[serde(skip)]
    pub(super) cut_off: bool,
    /// Set in a play that somebody sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) sent: Option<envelope::Sent>,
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

    /// A kept moment and a sent play carry the same facts about their first tick.
    fn handoff(
        &self,
        entry_image: Option<&super::session::handoff::ReloadImage>,
        restart: Option<&restart::Restart>,
        seconds: f64,
    ) -> Option<super::session::handoff::ReloadHandoff> {
        let image = self.image.as_ref().or(entry_image)?;
        let restart = restart.or(self.restart.as_ref());
        let origin =
            super::session::handoff::RecordingOrigin::new(self.initial_digest, self.moved.clone());
        Some(super::session::handoff::ReloadHandoff::at(
            image.clone(),
            restart.cloned(),
            seconds,
            Some(origin),
        ))
    }

    pub(super) const fn initial_tick(&self) -> u64 {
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
    if actions.is_empty() || actions.fits_current(&current) {
        return None;
    }
    Some((Carry::between(actions, &current)?, Before::root(root)))
}

#[derive(Clone, Serialize, Deserialize)]
struct RecordedPlayer(#[serde(with = "crate::player::RecordingPlayer")] Player);

#[derive(Clone, Serialize, Deserialize)]
struct RecordedOffer(#[serde(with = "crate::input::offer::RecordingOffer")] crate::OfferId);

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Pending {
    pub(super) tick: u64,
    pub(super) input: Input,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Committed {
    pub(super) tick: u64,
    pub(super) digest: u64,
    pub(super) input: Input,
    /// Where the game's own pause switch was at the commit, while a tool held its clock. The
    /// screen shows that, and not the tool's hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) tool_hold: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) screen_events: Vec<super::observation::Observation>,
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

    pub(super) fn recover(&mut self, tick: u64) -> Option<Committed> {
        self.0.pop().filter(|entry| entry.tick == tick)
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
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
        if !value.recorded_as(self.schema) {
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
    pub(super) time_step: bool,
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
pub(super) struct Terms<'a>(pub(super) Option<&'a mut Vec<String>>);

impl Terms<'_> {
    pub(super) const EVERY_INPUT: Terms<'static> = Terms(None);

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
                        RecordedPlayer(message.player()),
                        Portable::new(message.value())?,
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

    /// Read against the declarations and offers that admitted the input. The
    /// caller validates tool edits against that same world before the barrier.
    pub(super) fn resolve(
        self,
        program: &crate::execution::program::Program,
        offers: &crate::input::offer::OfferBook,
        #[cfg(feature = "dev")] prepare: impl FnOnce(&DevEdit) -> Result<crate::run::input::WorldEdit>,
        mut terms: Terms<'_>,
    ) -> Result<TickInputs> {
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
        let commands = self
            .commands
            .into_iter()
            .map(|(RecordedPlayer(player), portable)| {
                let reader = program
                    .command_readers
                    .recorded(&portable.name)
                    .ok_or_else(|| {
                        Error::invalid(&portable.name, "recorded command is not registered")
                    })?;
                let value = (reader.decode)(&portable.bytes, program.content.as_ref())
                    .map_err(|why| Error::invalid(&portable.name, why))?;
                program
                    .command_readers
                    .restored(player, portable.check(value)?)
                    .ok_or_else(|| Error::invalid("recording", "decoded command has no reader"))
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
                let decode = program
                    .shared_settings
                    .recorded(&portable.name)
                    .ok_or_else(|| {
                        Error::invalid(&portable.name, "recorded setting is not registered")
                    })?;
                let value = decode(&portable.bytes, program.content.as_ref())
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
                offers.replay_reply(player, id, choice.schema, &choice.bytes)
            })
            .filter_map(|taken| terms.take(taken).transpose())
            .collect::<Result<_>>()?;
        #[cfg(feature = "dev")]
        let edit = self.edit.as_ref().map(prepare).transpose();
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
        let bytes = &*envelope::unpacked(bytes)?;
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
    /// The handoff is malformed, or the recording does not hold its tick and world.
    #[doc(hidden)]
    pub fn __starting_from(self, handoff_json: &str) -> Result<Self> {
        let handoff: super::session::handoff::ReloadHandoff = serde_json::from_str(handoff_json)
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
        if let Some(origin) = handoff.origin {
            run.moved = origin.settings_at(tick, initial_digest)?;
        }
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
    remaining: std::vec::IntoIter<Committed>,
    pending: Option<Box<Pending>>,
}

/// A complete entry has a recorded outcome. At the end of a cut-off
/// recording there can also be one input with no outcome to check.
pub(super) struct ReplayStep(pub(super) RecordedStep);

pub(super) enum RecordedStep {
    Complete(Committed, bool),
    LastInput(Pending),
}

impl Playback {
    /// The host has opened the recording's root and knows the action maps of the running game.
    pub(super) fn start(
        run: RecordedRun,
        compare: bool,
        first: u64,
        root: Option<&Part>,
        maps: &Maps,
    ) -> Self {
        Self {
            compare,
            rules: run.rules,
            first,
            last: run.ticks.last().map_or(first, |entry| entry.tick),
            remaining: run.ticks.into_iter(),
            pending: run.pending,
            carry: reading(&run.actions, root, maps),
        }
    }

    pub(super) fn last_commit(&self) -> u64 {
        self.last
    }

    /// Replay and trace agree on what each recorded action means. Only a
    /// replay can go on to the last input that has no recorded outcome.
    pub(super) fn read_committed(
        &mut self,
        world: &crate::run::WorldRun,
    ) -> Result<Option<Committed>> {
        let Some(mut entry) = self.remaining.next() else {
            return Ok(None);
        };
        self.translate(world, entry.tick, &mut entry.input)?;
        Ok(Some(entry))
    }

    pub(super) fn read(&mut self, world: &crate::run::WorldRun) -> Result<Option<ReplayStep>> {
        let step = if let Some(entry) = self.read_committed(world)? {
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

    fn translate(&mut self, world: &crate::run::WorldRun, tick: u64, input: &mut Input) -> Result {
        if let Some((carry, before)) = &mut self.carry {
            let maps = &world.state().players.input;
            let gone = before.carry(carry, &mut input.frames, maps)?;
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

pub(super) fn unchecked() -> Error {
    Error::refused(
        "T0209",
        "recording",
        "recordings need checkable rules",
        "Put rules in mod rules { .. } and add .add(rules_module!(crate::rules)). Then run thrum check.",
    )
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
