//! Drive a picture to completion while the session and world can be
//! elsewhere. Presentation holds the only endpoints a frame can read.

use super::Presentation;
use crate::game::screen::recipe::FrameRecipe;
mod camera;
#[cfg(not(thrum_flat))]
mod camera3d;
mod labels;

/// The dependencies of one picture. The caller admits completed requests
/// after all viewers have returned their controllers.
pub(crate) struct FrameDriver<'a> {
    viewer: usize,
    definition: FrameRecipe<'a>,
    presentation: &'a mut Presentation,
    hosted: bool,
    sound_warnings: Option<&'a mut Vec<String>>,
}

impl<'a> FrameDriver<'a> {
    pub(crate) fn new(
        definition: FrameRecipe<'a>,
        presentation: &'a mut Presentation,
        hosted: bool,
    ) -> Self {
        Self {
            viewer: 0,
            definition,
            presentation,
            hosted,
            sound_warnings: None,
        }
    }

    pub(crate) fn collect_sound_warnings(&mut self, warnings: &'a mut Vec<String>) {
        self.sound_warnings = Some(warnings);
    }
}

#[cfg(not(thrum_flat))]
impl FrameDriver<'_> {
    /// Each viewer takes the same published inputs into its own animation history.
    pub(crate) fn sample_all_figures(&mut self) {
        let rate = self.definition.program().rate();
        for screen in &mut self.presentation.viewers {
            Self::note_figures(screen, &mut self.presentation.published, rate, self.hosted);
        }
    }

    fn note_figures(
        screen: &mut crate::frame::ViewerScreen,
        pair: &mut super::PublishedPair,
        rate: u32,
        hosted: bool,
    ) {
        let current = &pair.current;
        let Some(inputs) =
            screen
                .figures
                .begin_sample(&current.page, &current.context.bodies, || {
                    pair.cast.gather(current)
                })
        else {
            return;
        };
        screen.for_figures(&current.context, &pair.slots).sample(
            &inputs,
            &current.context.bodies,
            rate,
            hosted,
        );
    }

    fn draw_figures(&mut self, alpha: f32, dt: f32, viewport: Option<[f32; 2]>) {
        let pair = &mut self.presentation.published;
        let screen = &mut self.presentation.viewers[self.viewer];
        // An entire world can arrive without a local tick.
        Self::note_figures(screen, pair, self.definition.program().rate(), self.hosted);
        if screen.figures.has_no_host() {
            return;
        }
        screen.for_figures(&pair.current.context, &pair.slots).draw(
            alpha,
            dt,
            viewport,
            #[cfg(not(target_arch = "wasm32"))]
            &self.presentation.products,
            #[cfg(not(target_arch = "wasm32"))]
            self.hosted,
        );
    }
}

use crate::{Frame, Result, data::Stored, frame::events::EventRing};

#[cfg(not(thrum_flat))]
impl FrameDriver<'_> {
    /// A frame can select a new look. Its only sources are the screen
    /// device and the controls that came with this picture.
    fn camera_turn(&self, camera: Option<&crate::Camera3d>) -> Option<[f32; 2]> {
        Self::turn_for(&self.presentation.viewers()[self.viewer], camera)
    }

    fn turn_for(
        screen: &crate::frame::ViewerScreen,
        camera: Option<&crate::Camera3d>,
    ) -> Option<[f32; 2]> {
        let look = camera?.look?;
        let input = &screen.input;
        if !look.is_read(input) {
            return None;
        }
        let sampled = screen
            .turns
            .iter()
            .find(|t| t.map == look.map && t.field == look.field);
        let crate::Aim { yaw, pitch } = sampled
            .and_then(|t| {
                t.chosen
                    .or_else(|| (!input.speaks() || t.replay).then_some(t.current).flatten())
            })
            .unwrap_or_else(|| look.on_device(input))
            .within(look.limits);
        Some(
            [yaw.turns_f32(), pitch.signed_turns().float()]
                .map(|turns| turns * std::f32::consts::TAU),
        )
    }
}

impl FrameDriver<'_> {
    pub(crate) fn render(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        world_is_theirs: bool,
    ) -> Result<f32> {
        let published = self.presentation.published().current().clone();
        let state = &*published.context;
        let confirmed = published.confirmed_context.as_deref();
        let page = published.page;
        let entry = state.stage.scene_entry;
        let entering = self.presentation.viewers()[self.viewer].shown_scene != Some(entry);
        #[cfg(not(thrum_flat))]
        let turn = if entering {
            self.camera_turn(
                self.definition.views()[state.stage.scene]
                    .camera3d()
                    .as_ref(),
            )
        } else {
            self.camera_turn(self.presentation.viewers()[self.viewer].value().as_ref())
        };
        let (inputs, screens) = self.presentation.frame_inputs();
        let world = inputs.published().slots();
        let screen = &mut screens[self.viewer];
        #[cfg(feature = "multiplayer")]
        screen.prediction.draw(dt);
        screen.looks.get_mut().fit(world);
        let effective_viewport = viewport.or(screen.test_window);
        screen.interface.get_mut().draft_viewport = effective_viewport;
        if entering {
            self.definition.views()[state.stage.scene].start(screen, effective_viewport);
            screen.shown_scene = Some(entry);
        } else if let Some(viewport) = effective_viewport
            && let Some(mut camera) = screen.value::<crate::Camera2d>()
            && camera.observe_viewport(viewport)
        {
            screen.set_value(camera);
        }
        #[cfg(feature = "dev")]
        if entering {
            self.presentation
                .retune_scene(self.viewer, |tuned, screen, look| {
                    tuned.again(self.definition.program(), state.stage.scene, screen, look);
                });
        }
        let (inputs, screens) = self.presentation.frame_inputs();
        let world = inputs.published().slots();
        let screen = &mut screens[self.viewer];
        #[cfg(all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        let previous_view = (
            screen.view3d,
            screen
                .value::<crate::Camera2d>()
                .map(|camera| camera.view()),
        );
        let committed = page.id().tick;
        if screen.last_page != Some((page.id(), page.timeline())) {
            screen.since_tick = 0.0;
        }
        screen.clocks_go_on(dt);
        let rate = self.definition.program().rate();
        let tick = state.shown_tick(committed, rate);
        let adjacent = !state.rules_wait() && page.previous_id().is_some();
        let alpha = sample_alpha.unwrap_or_else(|| screen.way_through(tick));
        let alpha = state.way_through(alpha);
        let frame = Frame::sample(tick, alpha, adjacent, screen.seconds, dt);
        // A test's picture stands for all of its tick, whatever time it is given, so it reads what the
        // tick told. A host says how far on the way its picture is.
        let behind = sample_alpha.map_or(0.0, |_| frame.behind.into());
        screen.shader_clocks = [frame.seconds(), frame.in_scene()];
        let empty = EventRing::default();
        let frame_scene = state.stage.scene;
        #[cfg(feature = "multiplayer")]
        let frame_scene = if screen.session.is_closed() {
            self.definition
                .program()
                .names()
                .scene::<crate::Lobby>()
                .unwrap_or(frame_scene)
        } else {
            frame_scene
        };
        // The rig settles before the frame functions, so a centre or view read
        // in one is this picture's before any shake. A teleport stays pending
        // until a picture shows it.
        let level_bounds = Some(
            crate::Level2d::view(
                &state.environment.level_built.0,
                &state.environment.level,
                None,
                crate::Num::ratio(1, u64::from(rate)),
            )
            .bounds(),
        );
        #[cfg(not(thrum_flat))]
        let alone = screen.snap_camera || entering;
        #[cfg(not(thrum_flat))]
        let went = screen.world_went(frame, page.timeline());
        #[cfg(not(thrum_flat))]
        let view = &self.definition.views()[state.stage.scene];
        #[cfg(not(thrum_flat))]
        let picture3d = view.camera3d().map(|_| camera3d::Picture {
            state,
            index: world,
            rate,
            turn,
            alpha,
            dt,
            viewport: effective_viewport,
            ground: view.floor(),
            cut: alone,
            snap: alone || (dt <= 0.0 && !screen.keep_camera),
            went: went.filter(|_| !alone),
        });
        #[cfg(thrum_flat)]
        let space = false;
        let settled = camera::settle_before_frame(
            screen,
            state,
            world,
            alpha,
            dt,
            entering,
            rate,
            effective_viewport,
            level_bounds,
        );
        #[cfg(not(thrum_flat))]
        let settled3d =
            picture3d.and_then(|picture| camera3d::settle_before_frame(screen, picture));
        screen.draw(
            &self.definition.frames()[frame_scene],
            crate::frame::Picture {
                world: state,
                tool_hold: inputs.tool_hold,
                confirmed,
                names: self.definition.program().names(),
                command_readers: &self.definition.program().command_readers,
                events: inputs.events().unwrap_or(&empty),
                reached: crate::run::events::reached(committed, behind),
                frame,
                index: world,
                page: &page,
                alpha,
                saves: (
                    inputs.saves(),
                    &self.definition.program().content,
                    &self.definition.program().prefabs,
                ),
                offered: crate::frame::menu::offer::Offered {
                    local: inputs.local_settings(),
                    shared: self.definition.shared_settings(),
                    world_is_theirs,
                },
            },
        )?;
        // A frame function that edited the rig, cut, retargeted or shook lands
        // in the picture that made the call.
        camera::finish_after_frame(
            settled,
            screen,
            state,
            world,
            alpha,
            dt,
            rate,
            effective_viewport,
            level_bounds,
        );
        #[cfg(not(thrum_flat))]
        let space = picture3d.is_some();
        #[cfg(not(thrum_flat))]
        if let Some(mut picture) = picture3d {
            // A frame function can name another look.
            picture.turn = Self::turn_for(screen, screen.value().as_ref());
            camera3d::finish_after_frame(settled3d, screen, picture);
        }
        // Before anything that is drawn in a hand or beside one.
        #[cfg(not(thrum_flat))]
        self.draw_figures(alpha, tick.dt().float(), effective_viewport);
        let max_particles = self.definition.views()[frame_scene].max_particles();
        #[cfg(not(thrum_flat))]
        self.settle_drawn3d([alpha, dt], effective_viewport, max_particles);
        let (inputs, screens) = self.presentation.frame_inputs();
        settle_drawing(
            &mut screens[self.viewer],
            effective_viewport,
            (!space).then_some(max_particles),
            inputs.effects(),
        );
        self.settle_labels([alpha, dt], effective_viewport);
        #[cfg(all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        {
            let screen = &mut self.presentation.viewers_mut()[self.viewer];
            screen.activity.camera_moved = entering
                || previous_view
                    != (
                        screen.view3d,
                        screen
                            .value::<crate::Camera2d>()
                            .map(|camera| camera.view()),
                    );
        }
        self.gather_picture(&page, alpha, dt);
        Ok(alpha)
    }
    fn gather_picture(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32, dt: f32) {
        report_sprite_limit(
            &mut self.presentation.viewers_mut()[self.viewer],
            self.hosted,
        );
        self.presentation.viewers_mut()[self.viewer].seal_dressing(alpha);
        self.presentation.viewers_mut()[self.viewer].drawn_alpha = Some(alpha);
        if self.viewer + 1 == self.presentation.viewers().len() {
            finish_sound(
                self.presentation,
                [alpha, dt],
                self.hosted,
                self.sound_warnings.as_deref_mut(),
            );
        }
        self.gather_lights(page, alpha);
        #[cfg(not(thrum_flat))]
        self.gather_lamps(page, alpha);
        if !self.hosted {
            self.gather_sprite_poses(page, alpha);
        }
    }
}

impl FrameDriver<'_> {
    /// Gather the picture's ambient colour and lights, at the poses this picture shows, once
    /// its frame functions have dressed and drawn them.
    #[expect(
        clippy::print_stderr,
        reason = "publish the game-maker diagnostic in the hosted game"
    )]
    fn gather_lights(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32) {
        let (inputs, screens) = self.presentation.frame_inputs();
        let state = &inputs.published().current().context;
        let view = &self.definition.views()[state.stage.scene];
        let screen = &mut screens[self.viewer];
        let ambient = screen
            .value::<crate::Lighting2d>()
            .unwrap_or_default()
            .ambient;
        let mut lights = std::mem::take(&mut screen.looks.get_mut().lights);
        let looks = screen.looks.borrow();
        let standing = screen.standing(state, inputs.published().slots());
        let showing = standing.dressed(alpha, &looks.poses);
        let pose = |handle, entity| {
            let stood = (!state.hierarchy.tree.is_disabled(entity))
                .then(|| showing.place::<crate::Transform2d>(handle, entity))??;
            (!stood.hidden).then_some(stood.pose)
        };
        let mut diagnostics = Vec::new();
        lights.gather(
            &crate::frame::light::LightScene {
                bounds: screen
                    .value::<crate::Camera2d>()
                    .unwrap_or(view.camera())
                    .picture_bounds(),
                scene: state.stage.scene,
                label: view.label(),
                declared: view.lighting(),
                ambient,
                page,
                pose: &pose,
            },
            &mut diagnostics,
        );
        drop(looks);
        screen.looks.get_mut().lights = lights;
        for message in diagnostics {
            if self.hosted {
                eprintln!("{message}");
            }
            screen.diagnostics.push(message);
        }
    }

    /// Settle what `Draw3d` drew, now that the view and every pose are final.
    #[cfg(not(thrum_flat))]
    fn settle_drawn3d(
        &mut self,
        [alpha, dt]: [f32; 2],
        viewport: Option<[f32; 2]>,
        most_particles: usize,
    ) {
        use crate::frame::{draw3d, particle::Particles};
        let (inputs, screens) = self.presentation.frame_inputs();
        let screen = &mut screens[self.viewer];
        let looks = screen.looks.get_mut();
        let Some(mut drawn) = looks.drawn3d.take() else {
            return;
        };
        let mut particles = looks.particles.take().unwrap_or_default();
        let uses = screen.with_value::<draw3d::writer::UsesDraw3d, _>(|uses| {
            uses.map(|uses| (uses.settle, uses.thrown.get(), uses.shapes.borrow().clone()))
        });
        if let (Some((settle, thrown, shapes)), Some(view)) = (uses, screen.view3d) {
            let looks = screen.looks.borrow();
            let standing = screen.standing(
                &inputs.published().current().context,
                inputs.published().slots(),
            );
            let level = inputs
                .published()
                .current()
                .context
                .environment
                .level3d
                .view(None, crate::Num::ZERO);
            settle(
                &mut drawn,
                &mut particles,
                &draw3d::Settling {
                    now: screen.seconds_f64,
                    dt,
                    eye: view.eye,
                    showing: standing.showing(alpha, Some(&looks.poses)),
                    events: inputs.events(),
                    most_particles,
                    amount: thrown * screen.with_value::<Particles, _>(Particles::share),
                    effects: inputs.effects(),
                    // A test reads all that there is, and a host draws what the picture shows.
                    sight: viewport
                        .filter(|_| self.hosted)
                        .map(|extent| draw3d::Settling::sight(view, extent)),
                    shapes: &shapes,
                    level,
                    roofs: self.hosted.then(|| draw3d::roof::Roofs::new(level)),
                },
            );
        }
        let looks = screen.looks.get_mut();
        for line in drawn.take_notices() {
            if self.hosted {
                crate::notice::say(&line);
            }
            screen.diagnostics.push(line);
        }
        looks.particles = Some(particles);
        looks.drawn3d = Some(drawn);
    }

    /// Gather a 3D picture's lamps, as [`Self::gather_lights`] does a 2D one's.
    #[expect(
        clippy::print_stderr,
        reason = "publish the game-maker diagnostic in the hosted game"
    )]
    #[cfg(not(thrum_flat))]
    fn gather_lamps(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32) {
        let (inputs, screens) = self.presentation.frame_inputs();
        let state = &inputs.published().current().context;
        if self.definition.views()[state.stage.scene]
            .camera3d()
            .is_none()
        {
            return;
        }
        let screen = &mut screens[self.viewer];
        let mut lamps = std::mem::take(&mut screen.looks.get_mut().lamps);
        let looks = screen.looks.borrow();
        let standing = screen.standing(state, inputs.published().slots());
        let showing = standing.dressed(alpha, &looks.poses);
        let place = |handle, entity| {
            (!state.hierarchy.tree.is_disabled(entity))
                .then(|| showing.shown::<crate::Transform3d>(handle, entity))?
        };
        let carrier = |entity| {
            let mut above =
                std::iter::successors(standing.parent(entity), |of| standing.parent(*of));
            above.find_map(|person| {
                let handle = standing.handle(person)?;
                let walks = page.component::<Stored<crate::Figure>>(handle).is_some()
                    || page.component::<Stored<crate::Walker3d>>(handle).is_some();
                let model = page
                    .component::<Stored<crate::Model>>(handle)
                    .filter(|_| walks)?;
                let stood = showing.shown::<crate::Transform3d>(handle, person)?;
                Some(crate::frame::light3d::Carrier::round(
                    person, &model.0, &stood,
                ))
            })
        };
        let drawn = looks.drawn3d.as_ref();
        let diagnostic = lamps.gather(
            &crate::frame::light3d::LightScene3d {
                label: self.definition.views()[state.stage.scene].label(),
                page,
                eye: screen.view3d.map_or([0.0; 3], |view| view.eye),
                limit: inputs.look().lamps as usize,
                models: &looks.poses.models,
                level: &state.environment.level3d.recipe,
                place: &place,
                carrier: &carrier,
                attached: &|carriers| standing.carried_by(carriers.iter().copied()),
                seconds: screen.seconds_f64,
            },
            drawn.map_or(&[], |drawn| &drawn.shown_lights),
        );
        drop(looks);
        screen.looks.get_mut().lamps = lamps;
        if let Some(message) = diagnostic {
            if self.hosted {
                eprintln!("{message}");
            }
            screen.diagnostics.push(message);
        }
    }

    /// Keep where a test's picture shows each sprite and shape.
    fn gather_sprite_poses(&mut self, page: &thrum_core::sim::PublicationPage, alpha: f32) {
        use crate::{Shape2d, Sprite, Transform2d};
        let (inputs, screens) = self.presentation.frame_inputs();
        let state = &inputs.published().current().context;
        let screen = &mut screens[self.viewer];
        let mut poses = std::mem::take(&mut screen.looks.get_mut().entity_poses);
        poses.clear();
        let looks = screen.looks.borrow();
        let standing = screen.standing(state, inputs.published().slots());
        let showing = standing.dressed(alpha, &looks.poses);
        page.visit2::<Stored<Sprite>, Stored<Shape2d>>(|handle, stable, sprite, shape| {
            let entity = crate::Entity(stable.0);
            if sprite.is_none() && shape.is_none() || state.hierarchy.tree.is_disabled(entity) {
                return;
            }
            let stood = showing.shown::<Transform2d>(handle, entity);
            if let Some(stood) = stood.filter(|stood| !stood.hidden) {
                poses.insert(entity, stood.pose);
            }
        });
        drop(looks);
        screen.looks.get_mut().entity_poses = poses;
    }
}

/// Settle the shapes a picture's frame functions drew, and a 2D picture's particles.
fn settle_drawing(
    screen: &mut crate::frame::ViewerScreen,
    viewport: Option<[f32; 2]>,
    max_particles: Option<usize>,
    effects: &std::collections::BTreeMap<u128, crate::frame::particle::EffectSpec>,
) {
    let camera = screen.value::<crate::Camera2d>().unwrap_or_default();
    let view = crate::frame::shape::ShapeView::from_camera(camera, viewport);
    let amount = screen.with_value(crate::frame::particle::Particles::share);
    let now = screen.seconds_f64;
    let looks = screen.looks.get_mut();
    let remaining = looks.sprite_limit.saturating_sub(looks.sprites.len());
    looks.shapes.settle(view, remaining);
    if let Some(max_particles) = max_particles {
        looks.settle_particles(now, max_particles, amount, effects);
    }
}

/// The doorways that a leaf stands in, and how much each muffles.
#[cfg(not(thrum_flat))]
fn shut_doors(
    page: &thrum_core::sim::PublicationPage,
) -> Vec<(crate::definition::door::Doorway, f32)> {
    let mut doors = Vec::new();
    page.visit2::<Stored<crate::Door3d>, Stored<crate::Transform3d>>(|_, _, door, _| {
        let door = door.map(|door| &door.0);
        let shut = door.and_then(|door| Some((*door.doorway()?, door.muffles())));
        doors.extend(shut.filter(|(_, takes)| *takes > 0.0));
    });
    doors
}

/// Give the speaker what this picture's world and frame functions sound like.
pub(crate) fn finish_sound(
    presentation: &mut Presentation,
    [alpha, dt]: [f32; 2],
    hosted: bool,
    warnings: Option<&mut Vec<String>>,
) {
    use crate::sound::{Ear, Place, Surroundings};
    let (inputs, screens) = presentation.frame_inputs();
    let world = inputs.published().current();
    let page = &*world.page;
    let state = &*world.context;
    let index = inputs.published().slots();
    let events = inputs.events();
    let deep = screens[0].heard3d.is_some();
    #[cfg(not(thrum_flat))]
    let doors = if deep { shut_doors(page) } else { Vec::new() };
    #[cfg(not(thrum_flat))]
    let rooms: smallvec::SmallVec<[_; 4]> = screens
        .iter()
        .map(|screen| {
            screen.with_value::<crate::Acoustics, _>(|acoustics| {
                acoustics.cloned().unwrap_or_default()
            })
        })
        .collect();
    let mut places = smallvec::SmallVec::<[Place<'_>; 4]>::new();
    for screen in screens.iter() {
        let looks = screen.looks.borrow();
        let showing = screen
            .standing(state, index)
            .showing(alpha, Some(&looks.poses));
        let mut speaker = screen.speaker.borrow_mut();
        if deep {
            // What the player holds is nearer than any wall.
            let held: Vec<_> = looks.poses.models.held().collect();
            let carried = showing.standing.carried_by(held.iter().copied());
            speaker.in_hand(held.into_iter().chain(carried));
        }
        speaker.find_spots(&|spot| {
            let spotted = showing.spot(spot, events)?;
            Some((spotted.at, spotted.held.is_some()))
        });
        let place = match screen.heard3d {
            #[cfg(not(thrum_flat))]
            Some(view) => Place {
                player: screen.player,
                #[cfg(not(thrum_flat))]
                doors: &doors,
                ear: speaker.ear(Ear::deep(view)),
                level: Some((
                    state.environment.level3d.view(None, crate::Num::ZERO),
                    &rooms[places.len()],
                )),
            },
            _ => Place {
                #[cfg(not(thrum_flat))]
                player: screen.player,
                #[cfg(not(thrum_flat))]
                doors: &doors,
                ear: speaker.ear(Ear::flat(
                    screen.value::<crate::Camera2d>().unwrap_or_default(),
                )),
                level: None,
            },
        };
        places.push(place);
    }
    let (screen, others) = screens.split_first_mut().expect("primary screen");
    screen.speaker.get_mut().direct(
        screen.seconds_f64,
        state.paused(),
        others.iter_mut().map(|view| view.speaker.get_mut()),
    );
    let volumes = screen.with_value::<crate::Mix, _>(|mix| {
        let mix = mix.cloned().unwrap_or_default();
        [mix.master, mix.music, mix.effects]
    });
    let music = screen.with_value::<crate::Music, _>(|music| music.cloned().unwrap_or_default());
    let looks = screen.looks.borrow();
    let standing = screen.standing(state, index);
    let showing = standing.dressed(alpha, &looks.poses);
    // Where this picture shows each entity, and through that what it is heard from.
    let stands = |handle, entity| {
        if deep {
            let stood = showing.place::<crate::Transform3d>(handle, entity)?;
            return Some(stood.pose.position);
        }
        let [x, y] = showing
            .place::<crate::Transform2d>(handle, entity)?
            .pose
            .position;
        Some([x, y, 0.0])
    };
    let around = Surroundings {
        places: &places,
        volumes,
        seconds: screen.seconds_f64,
        dt,
        hosted,
    };
    let mut speaker = screen.speaker.borrow_mut();
    speaker.finish(state, page, &stands, &music, around);
    let lines = speaker.take_notices();
    if let Some(batch) = warnings {
        // The tick reports and displays each of these notices once.
        batch.extend(lines);
        return;
    }
    for line in lines {
        if hosted {
            crate::notice::say(&line);
        }
        screen.diagnostics.push(line);
    }
}

#[expect(
    clippy::print_stderr,
    reason = "publish the game-maker diagnostic in the hosted game"
)]
fn report_sprite_limit(screen: &mut crate::frame::ViewerScreen, hosted: bool) {
    let looks = screen.looks.get_mut();
    let limit = looks.sprite_limit;
    let unfit = looks.particles.as_mut();
    let unfit = unfit.map_or_else(Vec::new, |particles| particles.unfit_notices());
    for message in [
        looks.limit_diagnostic(),
        looks.shapes.limit_diagnostic(limit),
        looks.shapes.invalid_diagnostic(),
        looks
            .particles
            .as_mut()
            .and_then(|particles| particles.repeated_diagnostic()),
    ]
    .into_iter()
    .flatten()
    .chain(unfit)
    {
        if hosted {
            eprintln!("{message}");
        }
        screen.diagnostics.push(message);
    }
}

impl FrameDriver<'_> {
    /// Complete the viewer loop with only the installed definition and the
    /// sealed endpoints. This also runs when the world is with the worker.
    pub(crate) fn draw_all(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        world_is_theirs: bool,
    ) -> Result<f32> {
        let definition = self.definition;
        let hosted = self.hosted;
        self.presentation
            .draw(viewport, |presentation, viewer, area| {
                let mut driver = FrameDriver {
                    viewer,
                    definition,
                    presentation,
                    hosted,
                    sound_warnings: self.sound_warnings.as_deref_mut(),
                };
                driver.render(dt, sample_alpha, area, world_is_theirs && viewer == 0)
            })
    }
}

#[cfg(test)]
mod inspection {
    impl super::FrameDriver<'_> {
        pub(crate) fn select(&mut self, viewer: usize) {
            assert!(viewer < self.presentation.viewers().len());
            self.viewer = viewer;
        }
        #[cfg(not(thrum_flat))]
        pub(crate) fn figure_inputs(
            &mut self,
        ) -> std::sync::Arc<crate::presentation::FigureInputs> {
            let pair = &mut self.presentation.published;
            pair.cast.gather(&pair.current)
        }
    }
}
