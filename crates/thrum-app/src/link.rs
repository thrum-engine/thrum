//! The development link of an engine scene: `thrum mcp` drives a scene that draws off-screen.
//!
//! The scene connects to the tools that launched it and answers the same requests an SDK game does:
//! its settings are its own [`Controls`](thrum_controls::Controls), a step advances its clock tick by
//! tick, and a picture, its costs and a pixel come from the frames it submits. The clock is held
//! until a request moves it, so what an agent sees repeats. What a scene has no answer for, such as
//! entities or a rewind, is refused with the reason.
//!
//! Only the `dev-link` feature builds this, and a shipped scene does not select it.

use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
pub use thrum_link::ADDRESS_VARIABLE;
use thrum_link::{Envelope, Link, costs};
use thrum_render::{runtime::CaptureLimits, synthetic::CaptureSource};

use crate::{
    ContentStatus,
    offscreen::{
        Offscreen,
        pixel::{PixelError, RESTORE_WAIT, identity},
    },
};

mod request;
mod saves;
mod scene;

use request::{Operation, Refused, Request};
pub use saves::Followed;
use saves::Saves;
pub use scene::{LinkError, LinkedScene};
use scene::{Scene, say};

/// How long a paused scene sleeps before it looks at its files and its link again.
const IDLE: Duration = Duration::from_millis(12);
/// How long cooked content may take to draw for the first time.
const CONTENT_WAIT: Duration = Duration::from_secs(40);
/// How long a picture's timestamps may take to come back once its frame has finished.
const SAMPLE_WAIT: Duration = Duration::from_secs(2);

/// Answer the tools at `address` from `output` until they close the link. `name` is what the scene
/// calls itself, and `parameters` the file its settings were read from.
///
/// # Errors
/// Returns a link that cannot be opened, content that never draws, and the first failure to draw.
/// A request the scene refuses is answered, and the scene goes on.
pub fn serve<G: LinkedScene>(
    name: &str,
    output: Offscreen<G>,
    parameters: Option<Followed>,
    address: &str,
) -> Result<(), LinkError> {
    let address: SocketAddr = address.parse().map_err(LinkError::Address)?;
    let link = Link::open(address).map_err(LinkError::Connect)?;
    let mut session = Session::new(name, output, parameters, link);
    session.first_picture()?;
    while !session.scene.link.closed() {
        session.turn()?;
    }
    Ok(())
}

type Answer = Result<Value, Refused>;

fn no_clock() -> Refused {
    Refused::new(
        "refused",
        "this scene has no clock: its picture follows its settings alone, so there is no tick to step",
    )
}

struct Session<G: LinkedScene> {
    name: String,
    revisions: thrum_link::EditRevisions,
    scene: Scene<G>,
    paused: bool,
    pictures: u64,
    saves: Saves,
}

impl<G: LinkedScene> Session<G> {
    fn new(name: &str, output: Offscreen<G>, parameters: Option<Followed>, link: Link) -> Self {
        let scene = Scene::new(output, link);
        let saves = Saves::new(parameters, scene.output.reload_files());
        Self {
            name: name.to_owned(),
            revisions: thrum_link::EditRevisions::default(),
            scene,
            paused: true,
            pictures: 0,
            saves,
        }
    }

    /// Draw until the content does, while the clock stands at zero.
    fn first_picture(&mut self) -> Result<(), LinkError> {
        let started = Instant::now();
        loop {
            self.scene.draw()?;
            match self.scene.output.game().content() {
                None | Some(ContentStatus::Drawn(_)) => break,
                Some(ContentStatus::Failed(message)) => return Err(LinkError::Content(message)),
                Some(ContentStatus::Loading) if started.elapsed() > CONTENT_WAIT => {
                    return Err(LinkError::Content(format!(
                        "nothing drew in {} s",
                        CONTENT_WAIT.as_secs()
                    )));
                }
                Some(ContentStatus::Loading) => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        self.saves.reload_own(&mut self.scene)?;
        self.scene.unsettle();
        Ok(())
    }

    /// Answer what arrived, then let time pass if it runs.
    fn turn(&mut self) -> Result<(), LinkError> {
        if self.paused {
            // An unreadable socket is closed by the read that follows.
            drop(self.scene.link.wait_for_input(IDLE));
        }
        for Envelope { id, request } in self.scene.link.receive::<serde_json::Map<String, Value>>()
        {
            self.scene.answering = Some((id, Instant::now()));
            let answer = match Request::read(request) {
                Ok(request) => self.answer(request)?,
                Err(refused) => Err(refused),
            };
            self.scene.answering = None;
            let tick = self.scene.tick();
            self.scene.link.send(&match answer {
                Ok(result) => json!({"id": id, "tick": tick, "result": result}),
                Err(refused) => json!({
                    "id": id, "tick": tick, "error": refused.message, "error_code": refused.code,
                }),
            });
        }
        self.scene.link.flush_all(Duration::from_secs(2));
        if !self.paused {
            self.scene.advance()?;
        }
        Ok(())
    }

    /// The outer error ends the session: nothing can be drawn any more.
    fn answer(&mut self, request: Request) -> Result<Answer, LinkError> {
        Ok(match request {
            Request::Status => Ok(self.with_refused(self.status())),
            Request::Settings => Ok(self.settings()),
            Request::SetSetting { edit } => self.set(&edit),
            Request::Pause => {
                self.paused = true;
                Ok(Value::Null)
            }
            Request::Resume => {
                self.paused = false;
                Ok(Value::Null)
            }
            Request::Step { ticks } => match self.step(ticks)? {
                Ok(()) => Ok(Value::Null),
                Err(refused) => Err(refused),
            },
            Request::Picture { step, .. } if step > 0 && !self.scene.output.game().ticks() => {
                Err(no_clock())
            }
            // The picture shows the frame of the last tick, so its costs are those of a moving scene.
            Request::Picture { step, published } => {
                self.saves.take_saves(&mut self.scene, published)?;
                match self.step(step.saturating_sub(1))? {
                    Ok(()) => self
                        .picture(step > 0)?
                        .map(|picture| self.with_refused(picture)),
                    Err(refused) => Err(refused),
                }
            }
            Request::FrameCosts {
                operation,
                gpu,
                session,
                submission,
            } => self.frame_costs(operation, gpu, session.zip(submission))?,
            Request::Pixel {
                x,
                y,
                parts,
                published,
            } => {
                self.saves.take_saves(&mut self.scene, published)?;
                self.settle()?;
                self.pixel([x, y], parts)?
                    .map(|pixel| self.with_refused(pixel))
            }
            Request::Saves { published } => {
                self.saves.take_saves(&mut self.scene, published)?;
                Ok(self.with_refused(json!({})))
            }
        })
    }

    /// `answer` with every save that is not in the picture, and why.
    fn with_refused(&self, mut answer: Value) -> Value {
        let refused = self.saves.refused();
        if !refused.is_empty() {
            answer["refused_saves"] = json!(refused);
        }
        answer
    }

    fn status(&self) -> Value {
        let host = self.scene.output.host();
        let adapter = host.device_capabilities().adapter();
        let look = self.scene.output.game().look();
        let parts: Vec<_> = crate::frame_costs::choices(host, &look)
            .into_iter()
            .map(|choice| {
                json!({"part": choice.part, "asked": choice.asked, "chosen": choice.chosen, "why": choice.why})
            })
            .collect();
        let content = match self.scene.output.game().content() {
            None => json!({"state": "none"}),
            Some(ContentStatus::Loading) => json!({"state": "loading"}),
            Some(ContentStatus::Drawn(generation)) => {
                json!({"state": "drawn", "generation": generation})
            }
            Some(ContentStatus::Failed(message)) => json!({"state": "failed", "reason": message}),
        };
        json!({
            "version": thrum_link::VERSION,
            "kind": "engine scene",
            "scene": self.name,
            "paused": self.paused,
            "game_tick": self.scene.tick(),
            "ticks": self.scene.output.game().ticks(),
            "extent": self.scene.output.extent(),
            "frames": self.scene.frames(),
            "content": content,
            "frame_costs": {
                "armed": self.scene.costs.armed(),
                "gpu": self.scene.costs.wants_gpu(),
                "retained": self.scene.costs.retained(),
            },
            "look": {"parts": parts},
            "adapter": {
                "name": adapter.name,
                "backend": format!("{:?}", adapter.backend),
                "driver": adapter.driver,
            },
        })
    }

    fn settings(&mut self) -> Value {
        let mut described: Value =
            serde_json::from_str(&self.scene.output.controls().describe_json())
                .unwrap_or(Value::Null);
        for control in described["controls"].as_array_mut().into_iter().flatten() {
            let shown_only = matches!(control["kind"].as_str(), Some("readout" | "table"));
            control["editable"] = (!shown_only).into();
            if let Some(key) = control["key"].as_str() {
                let rev = self.revisions.observe(key, &control["value"], false);
                control["rev"] = rev.into();
            }
        }
        described
    }

    fn set(&mut self, edit: &thrum_link::EditRequest) -> Answer {
        let key = edit.id.as_str();
        if let Some(base) = edit.base_rev
            && let Some(control) = self.settings()["controls"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["key"] == key)
            && control["rev"] != base
        {
            return Err(Refused::new(
                "changed-since",
                "the setting changed. Read settings again",
            ));
        }
        let value = match &edit.requested {
            Value::Bool(on) => thrum_controls::Value::Flag(*on),
            Value::String(text) => thrum_controls::Value::Text(text.clone()),
            Value::Number(number) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "controls hold single precision, and what does not fit is refused below"
                )]
                let value = number.as_f64().unwrap_or(f64::NAN) as f32;
                // A panel takes a number that is not finite for the end of its slider.
                if !value.is_finite() {
                    return Err(Refused::new(
                        "refused",
                        format!("`{key}` cannot hold {number}: it is too large"),
                    ));
                }
                thrum_controls::Value::Number(value)
            }
            _ => {
                return Err(Refused::new(
                    "invalid-arguments",
                    "a setting is a number, true, false or text",
                ));
            }
        };
        let changed = self
            .scene
            .output
            .edit_control(key, value)
            .map_err(|error| Refused::new("refused", error.to_string()))?;
        if changed {
            self.scene.unsettle();
        }
        let panel: Value = serde_json::from_str(&self.scene.output.controls().describe_json())
            .map_err(|why| Refused::new("refused", why.to_string()))?;
        let accepted = panel["controls"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["key"] == key)
            .ok_or_else(|| Refused::new("refused", "no such setting"))?["value"]
            .clone();
        let new_rev = self.revisions.observe(key, &accepted, true);
        let mut reply = json!(thrum_link::EditReceipt {
            accepted,
            new_rev,
            applied_tick: self.scene.tick()
        });
        reply["changed"] = changed.into();
        Ok(reply)
    }

    /// Advance the clock by whole ticks, drawing each as a window would.
    fn step(&mut self, ticks: u32) -> Result<Result<(), Refused>, LinkError> {
        if ticks == 0 {
            return Ok(Ok(()));
        }
        if !self.scene.output.game().ticks() {
            return Ok(Err(no_clock()));
        }
        for _ in 0..ticks {
            self.scene.advance()?;
        }
        Ok(Ok(()))
    }

    /// Draw until the last change has settled, with the clock held.
    fn settle(&mut self) -> Result<u32, LinkError> {
        let started = Instant::now();
        let mut frames = 0;
        while self.scene.needs_frame() {
            if started.elapsed() > RESTORE_WAIT
                && !self.scene.output.host_mut().contribution_restored()
            {
                self.saves.materials_missing();
                break;
            }
            self.scene.draw()?;
            frames += 1;
        }
        Ok(frames)
    }

    fn picture(&mut self, ticks: bool) -> Result<Answer, LinkError> {
        let settled = self.settle()?;
        if ticks {
            self.scene.advance_clock();
        }
        self.pictures += 1;
        let session = self.pictures;
        let gpu = self.scene.costs.wants_gpu();
        self.scene.output.set_timing_requested(gpu);
        self.scene.output.enable_capture_from(
            session,
            CaptureLimits {
                staging_slots: 1,
                cpu_buffers: 1,
                ..CaptureLimits::default()
            },
            CaptureSource::Sdr,
        )?;
        let submitted = self.scene.captured(session);
        self.scene.output.host_mut().disable_submitted_capture();
        self.scene.output.set_timing_requested(false);
        let image = submitted?;
        let tick = image.sample.tick;
        self.scene.costs.pictured(
            session,
            image.sample.submission_order,
            costs::Pictured {
                device_generation: image.device_generation,
                tick,
            },
        );
        let png = match thrum_link::picture::png(&image.rgba, image.extent) {
            Ok(png) => thrum_link::picture::base64(&png),
            Err(error) => return Ok(Err(Refused::new("refused", error.to_string()))),
        };
        Ok(Ok(json!({
            "session": session,
            "submission": image.sample.submission_order,
            "device_generation": image.device_generation,
            "newer_tick": tick,
            "older_tick": if image.sample.clock_interpolating {
                tick.saturating_sub(1)
            } else {
                tick
            },
            "fraction": image.sample.presentation_alpha,
            "extent": image.extent,
            "settled_frames": settled,
            "png": png,
        })))
    }

    fn frame_costs(
        &mut self,
        operation: Operation,
        gpu: bool,
        picture: Option<(u64, u64)>,
    ) -> Result<Answer, LinkError> {
        Ok(match operation {
            Operation::Start => {
                self.scene.costs.arm(gpu);
                Ok(json!({"armed": true, "gpu": gpu, "retained": costs::RETAINED}))
            }
            Operation::Stop => {
                self.scene.costs.disarm();
                Ok(json!({"armed": false}))
            }
            Operation::Read => match picture {
                Some((session, submission)) => self.report(session, submission)?,
                None => Err(Refused::new(
                    "refused",
                    "name the session and submission of a picture taken after starting frame costs",
                )),
            },
        })
    }

    /// The report of one picture, once its timestamps are back: a held scene draws nothing that
    /// would bring them.
    fn report(&mut self, session: u64, submission: u64) -> Result<Answer, LinkError> {
        let started = Instant::now();
        loop {
            self.scene.drain()?;
            let report = match self.scene.costs.report(session, submission) {
                Ok(report) => report,
                Err(error) => return Ok(Err(Refused::new("refused", error.to_string()))),
            };
            if report["state"] != "pending" || started.elapsed() > SAMPLE_WAIT {
                return Ok(Ok(report));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn pixel(&mut self, at: [u32; 2], parts: Option<bool>) -> Result<Answer, LinkError> {
        let settle = self.scene.output.game().settle_frames();
        let tick = self.scene.tick();
        let now = self.scene.now();
        let Scene {
            output,
            link,
            answering,
            ..
        } = &mut self.scene;
        let Some(parts) = parts else {
            return Ok(match output.pick_pixel(at, now) {
                Ok(picked) => Ok(json!({
                    "pixel": at, "extent": picked.extent, "identity": identity(&picked),
                })),
                Err(PixelError::Host(error)) => return Err(LinkError::Scene(error)),
                Err(refused) => Err(Refused::new("refused", refused.to_string())),
            });
        };
        let mut told = |part: &str| say(link, answering, tick, Some(part));
        match output.explain_pixel(at, now, settle, parts, &mut told) {
            Ok(pixel) => Ok(Ok(pixel.report())),
            Err(PixelError::Host(error)) => Err(LinkError::Scene(error)),
            // Sprites have no light to explain, and are as well known as anything else.
            Err(refused @ PixelError::TwoD) => Ok(match output.pick_pixel(at, now) {
                Ok(picked) => Ok(json!({
                    "pixel": at, "extent": picked.extent, "identity": identity(&picked),
                    "light": {"known": false, "reason": refused.to_string()},
                })),
                Err(PixelError::Host(error)) => return Err(LinkError::Scene(error)),
                Err(refused) => Err(Refused::new("refused", refused.to_string())),
            }),
            Err(refused) => {
                // It may have been refused half way, with new frame histories.
                self.scene.unsettle();
                Ok(Err(Refused::new("refused", refused.to_string())))
            }
        }
    }
}
