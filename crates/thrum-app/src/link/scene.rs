//! Held scene, picture clock and observation of completed frames.

use std::{
    error::Error,
    fmt, io,
    time::{Duration, Instant},
};

use serde_json::json;
use thrum_link::{ADDRESS_VARIABLE, Link, costs};
use thrum_render::{
    look::Look,
    runtime::{FrameError, FrameSample, FrameWorld as _, SubmittedImage},
};

use crate::{
    ContentStatus, Game,
    offscreen::{Offscreen, OffscreenError},
};

/// How often a long answer says that it is still being worked on. The tools take a longer silence for
/// a scene that hangs.
const WORD: Duration = Duration::from_secs(1);

/// What the link asks of a scene besides what every [`Game`] gives its host.
pub trait LinkedScene: Game {
    /// The rendering choices the scene asked for.
    fn look(&self) -> Look;
    /// Whether cooked content draws yet. `None` when the scene has none.
    fn content(&self) -> Option<ContentStatus>;
    /// Whether its content is cooked, so that it counts the generations of the cooked store.
    fn draws_store(&self) -> bool;
    /// How many times it has kept its content because it refused a newer generation, and why the
    /// last one was refused, if nothing newer has drawn since.
    fn refused_content(&self) -> (u64, Option<&str>);
    /// What became of the last [`Game::reload`], or `None` while that is not known.
    fn reloaded(&self) -> Option<Result<(), &str>>;
    /// Frames its picture takes to settle after a change, on a held clock.
    fn settle_frames(&self) -> u32;
    /// Whether its clock ticks. A still scene has one picture for each set of settings.
    fn ticks(&self) -> bool;
}

/// Why a scene stopped answering its tools.
#[derive(Debug)]
pub enum LinkError {
    /// The address in the environment is not a socket address.
    Address(std::net::AddrParseError),
    /// The tools could not be reached.
    Connect(io::Error),
    /// The scene could not be prepared or drawn.
    Scene(OffscreenError),
    /// The scene's content did not draw.
    Content(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(error) => {
                write!(formatter, "{ADDRESS_VARIABLE}: {error}")
            }
            Self::Connect(error) => write!(formatter, "connect to the tools: {error}"),
            Self::Scene(error) => error.fmt(formatter),
            Self::Content(message) => write!(formatter, "the scene's content: {message}"),
        }
    }
}

impl Error for LinkError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Address(error) => Some(error),
            Self::Connect(error) => Some(error),
            Self::Scene(error) => Some(error),
            Self::Content(_) => None,
        }
    }
}

impl From<OffscreenError> for LinkError {
    fn from(error: OffscreenError) -> Self {
        Self::Scene(error)
    }
}

impl From<FrameError> for LinkError {
    fn from(error: FrameError) -> Self {
        Self::Scene(OffscreenError::Frame(error))
    }
}

/// The same scene supplies normal frames, frames drawn to admit a save and the captured picture.
pub(super) struct Scene<G: LinkedScene> {
    pub(super) link: Link,
    pub(super) output: Offscreen<G>,
    /// The scene's own clock, which only a step or a resumed run moves.
    now: Duration,
    /// Frames still to draw on a held clock before a picture shows the last change settled.
    unsettled: u32,
    frames: u64,
    pub(super) costs: costs::Recorder,
    /// The request being answered, and when the tools last heard about it.
    pub(super) answering: Option<(u64, Instant)>,
    /// The content and the device that the last frame drew with. New ones have to settle.
    drawn_with: (Option<u64>, u64),
}

impl<G: LinkedScene> Scene<G> {
    pub(super) fn new(mut output: Offscreen<G>, link: Link) -> Self {
        output.set_timing_requested(false);
        let unsettled = output.game().settle_frames();
        Self {
            link,
            output,
            now: Duration::ZERO,
            unsettled,
            frames: 0,
            costs: costs::Recorder::default(),
            answering: None,
            drawn_with: (None, 0),
        }
    }

    pub(super) const fn frames(&self) -> u64 {
        self.frames
    }

    pub(super) const fn now(&self) -> Duration {
        self.now
    }

    pub(super) const fn needs_frame(&self) -> bool {
        self.unsettled > 0
    }

    pub(super) fn advance_clock(&mut self) {
        self.now += self.output.host().world().tick_duration();
    }

    pub(super) fn tick(&self) -> u64 {
        self.output.host().world().source().tick
    }

    pub(super) fn advance(&mut self) -> Result<(), LinkError> {
        self.advance_clock();
        self.draw()
    }

    /// Submit one frame at the held time and wait until the GPU has finished it.
    pub(super) fn draw(&mut self) -> Result<(), LinkError> {
        let tick = self.tick();
        say(&mut self.link, &mut self.answering, tick, None);
        for sample in self.output.draw_at(self.now)? {
            self.completed(&sample);
        }
        self.frames += 1;
        self.unsettled = self.unsettled.saturating_sub(1);
        let content = match self.output.game().content() {
            Some(ContentStatus::Drawn(generation)) => Some(generation),
            _ => None,
        };
        let drawn_with = (
            content,
            self.output.host().device_capabilities().generation(),
        );
        if self.drawn_with != drawn_with || !self.output.host_mut().contribution_restored() {
            self.drawn_with = drawn_with;
            self.unsettle();
        }
        Ok(())
    }

    /// Something changed that builds up over frames.
    pub(super) fn unsettle(&mut self) {
        self.unsettled = self.output.game().settle_frames();
        // Until a scene has its own materials back a plain one stands in, and the frame after
        // draws them.
        if !self.output.host_mut().contribution_restored() {
            self.unsettled = self.unsettled.max(1);
        }
    }

    /// Draw the frame a picture shows and bind its costs to it.
    pub(super) fn captured(&mut self, session: u64) -> Result<SubmittedImage, LinkError> {
        let before = self.tick();
        // Bound before the frame's own sample can come back.
        self.output.step_at(self.now)?;
        self.frames += 1;
        let ticks = u32::try_from(self.tick() - before).unwrap_or(u32::MAX);
        if self.costs.armed()
            && let Some(submission) = self.output.last_submission()
        {
            let host = self.output.host();
            let look = self.output.game().look();
            self.costs.bind(costs::Bound {
                session,
                submission,
                call: costs::Call {
                    ticks,
                    rules: Vec::new(),
                },
                scene: Some(crate::frame_costs::scene(host, &look)),
                declared: crate::frame_costs::declared(host),
                ..costs::Bound::default()
            });
        }
        let started = Instant::now();
        loop {
            if let Some(image) = self.output.image()? {
                return Ok(image);
            }
            if started.elapsed() > Duration::from_secs(10) {
                return Err(FrameError::InvalidState("the picture was not read back").into());
            }
            self.drain()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Take the frame samples that came back since the last look.
    pub(super) fn drain(&mut self) -> Result<(), LinkError> {
        while let Some(sample) = self.output.completed()? {
            self.completed(&sample);
        }
        Ok(())
    }

    fn completed(&mut self, sample: &FrameSample) {
        if self.costs.armed() {
            let declared = crate::frame_costs::declared(self.output.host());
            self.costs
                .complete(crate::frame_costs::completed(sample, &declared));
        }
    }
}

/// Tell the tools that a request is still being worked on, at most once every [`WORD`].
pub(super) fn say(
    link: &mut Link,
    answering: &mut Option<(u64, Instant)>,
    tick: u64,
    part: Option<&str>,
) {
    if let Some((id, heard)) = answering
        && heard.elapsed() > WORD
    {
        link.send(&json!({"id": id, "progress": {"tick": tick, "part": part}}));
        link.flush();
        *heard = Instant::now();
    }
}
