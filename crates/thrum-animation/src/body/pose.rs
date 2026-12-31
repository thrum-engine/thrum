//! Foot planting, ground fitting and full-body pose evaluation for [`Body`].

use super::{
    ASIDE_SHARE, Body, DEEPEST, DIP_HALF_LIFE, Damped, Decay, Fit, Foot, FootSamples, GroundHit,
    HARDEST_LANDING, Locomotion, MAX_FEET, Mat4, Pose, PoseReport, Published, Quat, REACH_SECONDS,
    RELEASE_SECONDS, Release, SAME_LANDING, STEP_HEIGHT, STEP_SECONDS, Shared, Snapshot, Support,
    TUCK_HALF_LIFE, TUCK_POINT, TUCK_SHARE, Transition, Turned, Vec3, Went, ground, leg, look,
    reaches, smooth, sole, wrap,
};

impl Body {
    /// The feet and the ground fit at `at`'s tick: fit the body to the ground and turn it to
    /// what it watches, then hold a foot that lands, keep one that stays down, and release one
    /// that lifts or whose leg would overreach.
    pub(super) fn plant(
        &mut self,
        locomotion: &Locomotion,
        at: &mut Snapshot,
    ) -> ([Foot; MAX_FEET], Fit) {
        let set = locomotion.set();
        let mut pose = std::mem::take(&mut self.scratch[0]);
        let FootSamples {
            floors,
            carried,
            heights,
            clip_feet,
            plain_feet,
            rolled,
        } = self.foot_samples(locomotion, at, &mut pose);
        let at = &*at;
        let soled = !set.soles().is_empty();
        let world = at.at.world(self.base);
        let world_rotation = at.at.rotation() * self.base_rotation;
        let mut fit = at.fit;
        let grounded = at.at.support == Support::Ground;
        let exact = if let Some(ground) = self.ground.clone().filter(|_| grounded) {
            let feet = (&clip_feet, &plain_feet, &heights);
            self.fit(locomotion, &ground, at, &mut pose, feet, &mut fit)
        } else {
            let shift = world_rotation.inverse() * self.stop.shift(1.0) / self.scale;
            ground::fit_body(locomotion, 0.0, 0.0, shift, &mut pose);
            [None; MAX_FEET]
        };
        self.watch(locomotion, at, &pose, &mut fit);
        let lands = std::mem::take(&mut fit.lands);
        if at.at.support == Support::Air {
            let feet = self.leave(locomotion, at, &world, world_rotation, &clip_feet, &heights);
            self.fly(locomotion, at, &world, &clip_feet, &mut fit);
            self.scratch[0] = pose;
            return (feet, fit);
        }
        if at.at.support == Support::Held {
            // Nothing holds a held body's feet, and the ground under it says nothing of them.
            self.scratch[0] = pose;
            return ([Foot::default(); MAX_FEET], fit.held());
        }
        self.give(&mut fit);
        let mut feet = at.feet;
        let mut landed = [None; MAX_FEET];
        let changed = self.current.playing != at.playing;
        let travels = set.loops()[at.playing].role().goes();
        let lateral = world_rotation * locomotion.forward().cross(Vec3::Y);
        // The way a foot points as its clip lands it.
        let facing = world_rotation * at.stride.shape().turn();
        for (i, l) in set.legs().iter().enumerate() {
            let (leaned, clip_model_rotation) = clip_feet[i];
            let flat = world
                .transform_point3(Vec3::new(leaned.x, locomotion.grounds()[i], leaned.z))
                .y;
            let (offset, turn) = self
                .ground
                .as_ref()
                .map_or_else(Default::default, |_| fit.under(i, flat));
            let clip_position = world.transform_point3(Vec3::new(leaned.x, heights[i], leaned.z))
                + Vec3::Y * offset;
            let clip_rotation = turn * world_rotation * clip_model_rotation;
            let aside = Self::aside(&feet[..set.legs().len()], i, lateral, clip_position);
            let hangs = (
                world.transform_point3(pose.model_position(l.chain()[0] as usize)),
                leg::reach(&pose, l) * self.scale,
            );
            let state = &mut feet[i];
            let down = self.contact_down(locomotion, at, i, state, heights[i] - floors[i]);
            let clip_rate = state
                .clip
                .map_or(Vec3::ZERO, |last| (clip_position - last) / self.dt);
            state.clip = Some(clip_position);
            let release =
                |(position, rotation): (Vec3, Quat), velocity: Vec3, seconds: f32, lift: f32| {
                    Some(Release {
                        start: at.tick,
                        offset: Decay::new(position - clip_position, velocity - clip_rate, seconds),
                        turn: rotation * clip_rotation.inverse(),
                        seconds,
                        lift,
                    })
                };
            let since = |start| self.ticks_since(start, at.tick, 0.0);
            if let Some(step) = self.stop.step.filter(|s| s.leg == i) {
                state.held = None;
                state.over = None;
                state.wait = false;
                state.release = None;
                if self.stop.redirected() {
                    state.release = release(step.to, step.velocity(self.dt), RELEASE_SECONDS, 0.0);
                } else if step.planted() {
                    let position = step.to.0;
                    state.held = Some(step.to);
                    state.lift = 0.0;
                    if soled {
                        let floor = flat - locomotion.grounds()[i] * self.scale;
                        let under = self.asked(locomotion, i, (position, world_rotation));
                        let under = (under, floor);
                        state.plant = Some(self.hold(at, step.to, &rolled[i], under, (0.0, 0.0)));
                    }
                    let (top, reach) = hangs;
                    landed[i] = Some((top, position, position.with_y(flat), reach));
                } else if let Some((p, _)) = at.feet[i].held {
                    state.left_ground = Some(p.y);
                }
                continue;
            }
            let stepping = state.advance_release(since);
            let down = down && !stepping;
            if down {
                state.over = None;
            } else if changed && state.held.is_none() {
                state.over = travels.then(|| self.arch(locomotion, at, i, 1.0));
            }
            match (state.held, down) {
                (Some((position, rotation)), true) => {
                    let (_, reach) = hangs;
                    if self.stop.step.is_none()
                        && (!reaches(hangs, position, clip_position)
                            || aside > reach * ASIDE_SHARE
                            || sole::digs(
                                self.scale,
                                state.plant.as_ref(),
                                (position, rotation),
                                &rolled[i],
                                |at| self.clearance(at),
                            ))
                    {
                        // Out of reach on the ground, or splayed: step under the leg rather than
                        // slide.
                        state.held = None;
                        state.left_ground = self.left(locomotion, i, position);
                        state.release = release(
                            (position, rotation),
                            Vec3::ZERO,
                            STEP_SECONDS,
                            STEP_HEIGHT * self.scale,
                        );
                    }
                }
                (Some((position, rotation)), false) => {
                    state.held = None;
                    state.left_ground = self.left(locomotion, i, position);
                    // An ankle that rises over the ball goes on as it was.
                    let going = match (state.plant, self.current.feet[i].held) {
                        (Some(_), Some((before, _))) => (position - before) / self.dt,
                        _ => Vec3::ZERO,
                    };
                    let stray = position - clip_position + world.transform_vector3(carried[i]);
                    let stray = stray.with_y(0.0).length() / self.scale;
                    let (seconds, lift, over) = self.lift_off(locomotion, at, i, stray);
                    state.over = over;
                    state.release = release((position, rotation), going, seconds, lift);
                }
                (None, true) => {
                    // A foot lands on the floor its loop gives it, not where a change's decaying
                    // difference shows it; one still easing out of a release lands that far off.
                    // On the ground it lands on the ground under it, turned to its normal.
                    let (eased, left) = state.landing_offset(since);
                    let straight = eased.with_y(0.0) == Vec3::ZERO;
                    let eased = eased + fit.aims[i].0;
                    let under = if straight {
                        exact[i]
                    } else {
                        // The ground straight under where the clip has it is not under it.
                        self.asked(locomotion, i, (clip_position + eased, facing))
                    };
                    let (landing, turn) = under.map_or((offset, turn), |under| {
                        (
                            sole::stands(self.scale, locomotion, at.playing, i, &under) - flat,
                            ground::tilt(ground::limited(under.hit.normal)),
                        )
                    });
                    let floor = world.transform_point3(Vec3::new(leaned.x, floors[i], leaned.z))
                        + Vec3::Y * landing;
                    let clip_rotation = turn * world_rotation * clip_model_rotation;
                    let (position, rotation) = (floor + eased, left * clip_rotation);
                    // Ground out of the leg's reach, even with the hips lowered, is not held: the
                    // leg reaches towards it short of straight instead.
                    let (top, reach) = hangs;
                    let plant = soled.then(|| {
                        let floor = flat - locomotion.grounds()[i] * self.scale;
                        // A change's difference that is not shed yet has it over where it lands.
                        let over = clip_position.y + eased.y - position.y;
                        let comes = (over, clip_rate.y);
                        self.hold(at, (position, rotation), &rolled[i], (under, floor), comes)
                    });
                    if reaches(hangs, position, clip_position)
                        && plant.is_none_or(|plant| self.borne(&plant))
                    {
                        state.held = Some(plant.map_or((position, rotation), |plant| {
                            plant.at(&rolled[i], 0.0, self.scale)
                        }));
                        state.lift = (floors[i] - locomotion.grounds()[i]) * self.scale;
                        state.plant = plant;
                        if self.stop.standing()
                            && let Some(under) = under
                        {
                            fit.settle(i, flat + landing, under.hit.normal);
                        }
                        landed[i] = Some((top, position, position - Vec3::Y * landing, reach));
                    }
                }
                (None, false) => {}
            }
        }
        for (foot, lands) in feet.iter_mut().zip(lands) {
            foot.lands = lands;
            foot.plant = foot.plant.filter(|_| foot.held.is_some());
        }
        self.lower_for(locomotion, landed.iter().flatten(), &mut fit);
        self.scratch[0] = pose;
        (feet, fit)
    }

    /// Lower the hips for feet that land where the ground asks more than their clip does, from this
    /// tick, so each is drawn where it is held. Each has the top of its leg, where it landed,
    /// where it lands on level ground and its leg's reach.
    fn lower_for<'a>(
        &self,
        locomotion: &Locomotion,
        landed: impl Iterator<Item = &'a (Vec3, Vec3, Vec3, f32)>,
        fit: &mut Fit,
    ) {
        if self.ground.is_none() {
            return;
        }
        let most = ground::MAX_DROP_SHARE * locomotion.leg_reach() * self.scale;
        let extra = landed
            .map(|&(top, position, level, reach)| {
                let limit = top
                    .distance(level)
                    .max(reach * leg::STRAIGHT_SHARE * leg::STRAIGHT_SHARE);
                ground::drop_for(top, position, limit)
            })
            .fold(0.0, f32::max);
        fit.drop.value = (fit.drop.value + extra).min(most);
    }

    /// The feet of a body in the air: one that was held or solved to the ground at the tick
    /// before eases from there to its clip.
    fn leave(
        &self,
        locomotion: &Locomotion,
        at: &Snapshot,
        world: &Mat4,
        world_rotation: Quat,
        clip_feet: &[(Vec3, Quat); MAX_FEET],
        heights: &[f32; MAX_FEET],
    ) -> [Foot; MAX_FEET] {
        let mut feet = [Foot::default(); MAX_FEET];
        for (i, foot) in feet
            .iter_mut()
            .enumerate()
            .take(locomotion.set().legs().len())
        {
            let (leaned, rotation) = clip_feet[i];
            let clip = world.transform_point3(Vec3::new(leaned.x, heights[i], leaned.z));
            let before = &at.feet[i];
            foot.clip = Some(clip);
            foot.release = if let Some((position, held)) = before.held {
                let rate = before
                    .clip
                    .map_or(Vec3::ZERO, |last| (clip - last) / self.dt);
                Some(Release {
                    start: at.tick,
                    offset: Decay::new(position - clip, -rate, RELEASE_SECONDS),
                    turn: held * (world_rotation * rotation).inverse(),
                    seconds: RELEASE_SECONDS,
                    lift: 0.0,
                })
            } else {
                let since = |r: &Release| self.ticks_since(r.start, at.tick, 0.0);
                let left = before.release.filter(|r| since(r) < r.seconds);
                let leaves = self.current.at.support == Support::Ground
                    && self.ground.is_some()
                    && locomotion.sole(i).is_some();
                if leaves {
                    // What the ground asked of a swinging foot goes with it into the air.
                    let raised = Vec3::Y * self.raised(locomotion, i) + at.fit.aims[i].0;
                    let (offset, turn) = left
                        .and_then(|r| {
                            let (offset, left) = r.at(since(&r))?;
                            Some((offset, Quat::IDENTITY.slerp(r.turn, left)))
                        })
                        .unwrap_or_default();
                    Some(Release {
                        start: at.tick,
                        offset: Decay::new(raised + offset, Vec3::ZERO, RELEASE_SECONDS),
                        turn: turn * ground::tilt(at.fit.normals[i]),
                        seconds: RELEASE_SECONDS,
                        lift: 0.0,
                    })
                } else {
                    left
                }
            };
        }
        feet
    }

    /// How far the ground at the current tick has `leg`'s swinging foot over where the clip has it.
    fn raised(&self, locomotion: &Locomotion, leg: usize) -> f32 {
        let stood = Vec3::Y * locomotion.grounds()[leg];
        let flat = self.current.at.world(self.base).transform_point3(stood).y;
        self.current.fit.grounds[leg].value - flat
    }

    /// How a body on the ground gives as it lands, by as much as it fell.
    fn give(&self, fit: &mut Fit) {
        if self.current.at.support == Support::Air {
            fit.dip.rate = self
                .current
                .fit
                .fall
                .clamp(0.0, HARDEST_LANDING * self.scale);
        }
        fit.dip = fit.dip.step(0.0, self.dt, DIP_HALF_LIFE);
        fit.tuck = Damped::default();
    }

    /// How a body in the air is posed at `at`'s tick: what the ground asked of it eases away, and
    /// its legs draw up until it nears the ground again.
    fn fly(
        &self,
        locomotion: &Locomotion,
        at: &Snapshot,
        world: &Mat4,
        clip_feet: &[(Vec3, Quat); MAX_FEET],
        fit: &mut Fit,
    ) {
        let position = at.at.position;
        fit.fall = (self.current.at.position.y - position.y) / self.dt;
        let below = self.ground.as_ref().and_then(|ground| {
            let hit = ground.probe(position.x, position.z, position.y + 0.1 * self.scale)?;
            Some((position.y - hit.height).max(0.0))
        });
        let lands = below.is_some_and(|height| height < fit.fall * REACH_SECONDS);
        // A clip that plays in the air has its own legs.
        let clip = at.doing.is_some_and(|doing| !doing.ended);
        let goal = f32::from(u8::from(!clip && !lands));
        fit.tuck = fit.tuck.step(goal, self.dt, TUCK_HALF_LIFE);
        for eased in [&mut fit.pitch, &mut fit.roll] {
            *eased = eased.step(0.0, self.dt, ground::BODY_HALF_LIFE);
        }
        for eased in [&mut fit.rise, &mut fit.drop, &mut fit.dip] {
            *eased = eased.step(0.0, self.dt, TUCK_HALF_LIFE);
        }
        fit.probed = false;
        let left =
            self.current.at.support == Support::Ground && !locomotion.set().soles().is_empty();
        // The floor its clips stand on goes with the body.
        for (i, _) in locomotion.set().legs().iter().enumerate() {
            let (leaned, _) = clip_feet[i];
            let stood = Vec3::new(leaned.x, locomotion.grounds()[i], leaned.z);
            // At the tick it leaves the ground, that still has the feet where it had them.
            let raised = if left {
                self.raised(locomotion, i)
            } else {
                0.0
            };
            fit.grounds[i] = Damped {
                value: world.transform_point3(stood).y + raised,
                rate: 0.0,
            };
            if !left {
                fit.normals[i] = Vec3::Y;
                fit.aims[i] = (Vec3::ZERO, 0.0);
            }
        }
    }

    /// Fit `pose`, the body at `at`'s tick before any leg is solved, to `ground`: ask for the
    /// ground under each foot and under the stance, pitch and roll the body to the stance's
    /// plane, ease a step's change of height, and lower the hips until every foot's target is in
    /// reach. Updates `fit` and returns the ground straight under each foot.
    fn fit(
        &self,
        locomotion: &Locomotion,
        ground: &Shared,
        at: &Snapshot,
        pose: &mut Pose,
        (clip_feet, plain_feet, heights): (
            &[(Vec3, Quat); MAX_FEET],
            &[Vec3; MAX_FEET],
            &[f32; MAX_FEET],
        ),
        fit: &mut Fit,
    ) -> [Option<sole::Floor>; MAX_FEET] {
        let set = locomotion.set();
        let legs = set.legs();
        let world = at.at.world(self.base);
        let settle = |d: Damped, goal: f32, half_life: f32, first: bool| {
            if first {
                Damped {
                    value: goal,
                    rate: 0.0,
                }
            } else {
                d.step(goal, self.dt, half_life)
            }
        };
        let first = !fit.probed;
        let facing = at.at.rotation() * self.base_rotation * at.stride.shape().turn();
        let ease = 1.0 - (-std::f32::consts::LN_2 * self.dt / ground::GROUND_HALF_LIFE).exp();
        let mut exact = [None; MAX_FEET];
        let mut tops = [Vec3::ZERO; MAX_FEET];
        // The ground under each foot where its clip puts it, and a little ahead of a swinging
        // one so it rises before a step's edge rather than into it.
        for (i, l) in legs.iter().enumerate() {
            let (leaned, _) = clip_feet[i];
            let top = world.transform_point3(pose.model_position(l.chain()[0] as usize));
            let position = world.transform_point3(Vec3::new(leaned.x, heights[i], leaned.z));
            let flat = world
                .transform_point3(Vec3::new(leaned.x, locomotion.grounds()[i], leaned.z))
                .y;
            tops[i] = top;
            let aim = std::mem::take(&mut fit.aims[i]);
            // What a foot stands on is known.
            if let Some(plant) = at.feet[i].plant.filter(|_| !first) {
                let height = plant.height(position);
                let hit = GroundHit {
                    height,
                    normal: plant.normal,
                };
                exact[i] = Some(sole::Floor::whole(hit));
                let goal = sole::joint_over(self.scale, locomotion, i, hit);
                fit.grounds[i] = settle(fit.grounds[i], goal, ground::GROUND_HALF_LIFE, false);
                fit.normals[i] = fit.normals[i]
                    .lerp(ground::limited(plant.normal), ease)
                    .normalize_or(Vec3::Y);
                continue;
            }
            // A swinging foot with a sole is over where it is at the end of the next tick.
            let swings = at.feet[i].held.is_none() && !set.contact(at.playing, i).down(at.phase);
            let ahead = at.feet[i].clip.map(|last| (position - last).with_y(0.0));
            let soled = locomotion.sole(i).is_some();
            let ahead_of = if soled && swings { ahead } else { None };
            if !swings && let Some(lands) = at.feet[i].lands {
                fit.aims[i] = (lands.shift, 1.0);
            }
            let place = position + ahead_of.unwrap_or(fit.aims[i].0) + aim.0 * f32::from(swings);
            exact[i] = sole::under(self.scale, locomotion, i, (place, facing), top.y, ground);
            let stands =
                |floor: &sole::Floor| sole::stands(self.scale, locomotion, at.playing, i, floor);
            // A drop that no leg reaches down pulls no foot after it.
            let deep = flat - DEEPEST * locomotion.leg_reach() * self.scale;
            let reached = |height: f32| if soled && height < deep { flat } else { height };
            let under = exact[i]
                .as_ref()
                .map_or(flat, |floor| reached(stands(floor)));
            fit.bears[i] = exact[i].map_or([true; 2], |floor| floor.bears);
            let mut goal = under;
            let mut lowest = f32::NEG_INFINITY;
            let contact = set.contact(at.playing, i);
            if swings {
                // A swinging foot travels from the ground it left to the ground where it will
                // land, never under the ground beneath it.
                let swing = (contact.start - contact.end).rem_euclid(1.0).max(1e-3);
                let left = (contact.start - at.phase).rem_euclid(1.0);
                let progress = smooth(1.0 - left / swing);
                let landing = self.landing(locomotion, at, i, left, top.y, ground);
                fit.lands[i] = landing.filter(|_| !set.soles().is_empty());
                if let Some(landing) = landing.filter(|_| soled) {
                    // The rest of the way over the rest of the swing, however the place moves.
                    let share = ((progress - aim.1) / (1.0 - aim.1).max(1e-3)).clamp(0.0, 1.0);
                    fit.aims[i] = (aim.0.lerp(landing.shift, share), progress);
                }
                let landing = landing.map(|landing| reached(landing.height));
                let from = at.feet[i].left_ground.unwrap_or(under);
                let lift = ((heights[i] - locomotion.grounds()[i]) * self.scale).max(0.0);
                // Where the foot will be shortly, at the rate its clip carries it: a foot about
                // to cross a riser's edge rises before it rather than at it.
                let toe = locomotion
                    .sole(i)
                    .map_or(Vec3::ZERO, |[_, ball]| facing * ball * self.scale);
                let over = |ticks: f32| {
                    ahead
                        .and_then(|step| {
                            let place = position + toe + step * ticks;
                            ground
                                .probe(place.x, place.z, top.y)
                                .map(|h| sole::joint_over(self.scale, locomotion, i, h))
                        })
                        .map_or(under, |h| h.max(under))
                };
                // Above the ground under it and where it will be at the next tick, so a frame
                // drawn between the two is too.
                lowest = if soled { under } else { over(1.0) } - lift;
                goal = (from + (landing.unwrap_or(under) - from) * progress)
                    .max(over(ground::SWING_AHEAD / self.dt) - lift);
            }
            fit.grounds[i] = settle(fit.grounds[i], goal, ground::GROUND_HALF_LIFE, first);
            // The easing never carries a swinging foot into the ground under it, as it could
            // past a riser's edge, where the ground under the foot rises a step at once.
            fit.grounds[i].value = fit.grounds[i].value.max(lowest);
            let normal = ground::limited(exact[i].map_or(Vec3::Y, |floor| floor.hit.normal));
            fit.normals[i] = if first || fit.normals[i] == Vec3::ZERO {
                normal
            } else {
                fit.normals[i].lerp(normal, ease).normalize_or(Vec3::Y)
            };
        }
        // The plane under the stance.
        let stance = locomotion.stance();
        let mut under = [0.0; MAX_FEET];
        // The feet of two legs span no plane, and ask nothing.
        let level = legs.len() == 2 && !set.soles().is_empty();
        for (i, home) in stance.homes.iter().enumerate().filter(|_| !level) {
            let place = world.transform_point3(*home);
            // Ground beyond what the legs can reach says nothing about the body's lean.
            let most = 0.5 * locomotion.leg_reach() * self.scale;
            under[i] = ground
                .probe(place.x, place.z, tops[i].y)
                .map_or(place.y, |h| sole::joint_over(self.scale, locomotion, i, h))
                .clamp(place.y - most, place.y + most);
        }
        let (pitch, roll) = ground::plane(stance, &under[..stance.homes.len()], self.scale);
        fit.pitch = settle(fit.pitch, pitch, ground::BODY_HALF_LIFE, first);
        fit.roll = settle(fit.roll, roll, ground::BODY_HALF_LIFE, first);
        // A step's change of height is eased out of the body; a slope's is not.
        if !first {
            let climbed = at.at.position.y - self.current.at.position.y;
            let limit = ground::RISE_RATE * self.scale * self.dt;
            fit.rise.value -= climbed - climbed.clamp(-limit, limit);
        }
        fit.rise = fit.rise.step(0.0, self.dt, ground::RISE_HALF_LIFE);
        let shift = (at.at.rotation() * self.base_rotation).inverse() * self.stop.shift(1.0);
        ground::fit_body(
            locomotion,
            fit.pitch.value,
            fit.roll.value,
            (Vec3::Y * fit.rise.value + shift) / self.scale,
            pose,
        );
        // Lower the hips until every target is in reach.
        let (mut need, mut held_need): (f32, f32) = (0.0, 0.0);
        for (i, l) in legs.iter().enumerate() {
            let top = world.transform_point3(pose.model_position(l.chain()[0] as usize));
            let reach = leg::reach(pose, l) * self.scale;
            // Each target, and where it would be on the flat floor the clips stand on: the hips
            // lower only for what the ground asks beyond that.
            let (leaned, _) = clip_feet[i];
            let plain = plain_feet[i];
            let (target, level) = if let Some((position, _)) = at.feet[i].held {
                let flat = world
                    .transform_point3(Vec3::new(position.x, locomotion.grounds()[i], position.z))
                    .y;
                let mut level = position;
                level.y = flat + at.feet[i].lift;
                (position, level)
            } else {
                let flat = world
                    .transform_point3(Vec3::new(leaned.x, locomotion.grounds()[i], leaned.z))
                    .y;
                // A longer step is asked of the hips as the ground's own heights are.
                let level = world.transform_point3(Vec3::new(plain.x, heights[i], plain.z));
                let placed = world.transform_point3(Vec3::new(leaned.x, heights[i], leaned.z));
                let placed = placed + fit.aims[i].0;
                (placed + Vec3::Y * (fit.grounds[i].value - flat), level)
            };
            let level_distance = top.distance(level);
            let room = (reach * ground::REACH_SHARE - level_distance).max(0.0);
            let mut limit = level_distance + room * ground::EXTENSION_SHARE;
            if top.distance(target) > level_distance + 1e-4 * self.scale {
                // Where the ground asks for more, keep the target within what the leg solve can
                // reach, so a held foot is drawn where it is held.
                limit = limit.min(reach * leg::STRAIGHT_SHARE * leg::STRAIGHT_SHARE);
            }
            let wanted = ground::drop_for(top, target, limit);
            need = need.max(wanted);
            if at.feet[i].held.is_some() {
                held_need = held_need.max(wanted);
            }
        }
        let most = ground::MAX_DROP_SHARE * locomotion.leg_reach() * self.scale;
        fit.drop = settle(fit.drop, need.min(most), ground::DROP_HALF_LIFE, first);
        // A held foot moves continuously as the body moves on, so the hips keep up with it at
        // once rather than easing behind it.
        fit.drop.value = fit.drop.value.max(held_need.min(most)).clamp(0.0, most);
        ground::fit_body(
            locomotion,
            0.0,
            0.0,
            Vec3::Y * (-(fit.drop.value + fit.dip.value) / self.scale),
            pose,
        );
        fit.probed = true;
        exact
    }

    /// Where `leg`'s swinging foot will land, `left` of a cycle from now, if the body keeps its
    /// present velocity and turn rate.
    fn landing(
        &self,
        locomotion: &Locomotion,
        at: &Snapshot,
        leg: usize,
        left: f32,
        top: f32,
        ground: &Shared,
    ) -> Option<sole::Landing> {
        let step = at.at.position - self.current.at.position;
        let step = Vec3::new(step.x, 0.0, step.z);
        let turn = wrap(at.at.yaw - self.current.at.yaw);
        let went = Went {
            distance: step.length(),
            turn,
            climbed: 0.0,
        };
        let stride = at.stride.shape();
        let rate = self.advance_of(locomotion, at.playing, went, stride.length) / self.dt;
        let seconds = if rate > 1e-6 {
            (left / rate).min(ground::LANDING_HORIZON)
        } else {
            0.0
        };
        let ticks = seconds / self.dt;
        let then = Published::new(at.at.position + step * ticks, at.at.yaw + turn * ticks);
        let lands = locomotion.landing(at.playing, leg);
        let lands = if stride.plain() {
            lands
        } else {
            let turned = locomotion.hips() + stride.turn() * (lands - locomotion.hips());
            stride.place(locomotion, leg, turned)
        };
        let place = then.world(self.base).transform_point3(lands);
        let near = |known: &sole::Landing| {
            (known.clip - place).with_y(0.0).length() < SAME_LANDING * self.scale
        };
        if let Some(known) = at.feet[leg].lands.filter(near) {
            return Some(known);
        }
        let facing = then.rotation() * self.base_rotation * stride.turn();
        let shift = sole::shift(self.scale, locomotion, leg, (place, facing), top, ground);
        let floor = sole::under(
            self.scale,
            locomotion,
            leg,
            (place + shift, facing),
            top,
            ground,
        )?;
        Some(sole::Landing {
            clip: place,
            shift,
            height: sole::stands(self.scale, locomotion, at.playing, leg, &floor),
        })
    }

    /// Turn the look chain towards what the body watches at `at`'s tick, or back when it
    /// watches nothing.
    fn watch(&self, locomotion: &Locomotion, at: &Snapshot, pose: &Pose, fit: &mut Fit) {
        if locomotion.set().look().is_empty() {
            return;
        }
        let (yaw, pitch) = at.at.look.map_or((0.0, 0.0), |target| {
            let model = at.at.world(self.base).inverse().transform_point3(target);
            look::wanted(locomotion, pose, model, fit.look_yaw.value)
        });
        fit.look_yaw = fit.look_yaw.step(yaw, self.dt, look::LOOK_HALF_LIFE);
        fit.look_pitch = fit.look_pitch.step(pitch, self.dt, look::LOOK_HALF_LIFE);
    }

    /// The locomotion pose with its change and turn applied, before any leg is solved.
    pub(super) fn unsolved(
        locomotion: &Locomotion,
        playing: usize,
        phase: f32,
        transition: Option<&Transition>,
        since: f32,
        turned: Turned,
        pose: &mut Pose,
    ) -> u32 {
        let evaluated = locomotion.sample(playing, phase, pose);
        if let Some(t) = transition {
            t.apply(since, pose);
        }
        Self::turned(locomotion, turned, pose);
        evaluated
    }

    /// Lean and bend a sampled pose into a turn.
    pub(super) fn turned(locomotion: &Locomotion, turned: Turned, pose: &mut Pose) {
        let parents = locomotion.parents();
        let Turned { bend, lean, hips } = turned;
        if hips != 0.0 {
            // The whole body turns with the hips, and the trunk turns back over them.
            let turn = Quat::from_rotation_y(hips);
            let about = locomotion.hips();
            pose.rotations[0] = turn * pose.rotations[0];
            pose.translations[0] = about + turn * (pose.translations[0] - about);
            let torso = locomotion.set().torso();
            let back = -hips / f32::from(u8::try_from(torso.len()).unwrap_or(u8::MAX)).max(1.0);
            for joint in torso {
                pose.globals(parents);
                turn_about_up(parents, pose, *joint as usize, back);
            }
        }
        // Lean rolls the whole body about the forward axis at the root, into the turn.
        let forward = locomotion.forward();
        pose.rotations[0] = Quat::from_axis_angle(forward, -lean) * pose.rotations[0];
        pose.globals(parents);
        // Each bending joint turns its subtree about model up through itself.
        for b in locomotion.set().bends() {
            let j = b.joint as usize;
            let angle = (b.share * bend).clamp(-b.limit, b.limit);
            turn_about_up(parents, pose, j, angle);
        }
        pose.globals(parents);
    }

    /// How high a step holds `leg`'s foot up at least, whatever a change carries it through.
    fn lifted(&self, locomotion: &Locomotion, leg: usize, alpha: f32) -> f32 {
        let (from, to) = (&self.previous, &self.current);
        from.feet[leg].over.map_or(0.0, |over| {
            let contact = locomotion.set().contact(from.playing, leg);
            let phase = from.phase + (to.reached - from.phase) * alpha;
            let left = if contact.down(phase) {
                0.0
            } else {
                (contact.start - phase).rem_euclid(1.0)
            };
            over.at(self.ticks_since(over.start, from.tick, alpha), left) / self.scale
        })
    }

    /// The pose at `alpha` between the last two published ticks, in model space. The entity is
    /// drawn with [`Body::presented`] on the same base.
    pub fn pose(&self, locomotion: &Locomotion, alpha: f32, pose: &mut Pose) -> PoseReport {
        let locomotion_poses = self.sample_pose(locomotion, alpha, pose);
        let (from, to) = (&self.previous, &self.current);
        let alpha = alpha.clamp(0.0, 1.0);
        let mut report = PoseReport {
            locomotion_poses,
            legs_solved: 0,
            ground_queries: 0,
        };
        let presented = from.at.lerp(to.at, alpha);
        let world = presented.world(self.base);
        let inverse = world.inverse();
        let world_rotation = presented.rotation() * self.base_rotation;
        let inverse_rotation = world_rotation.inverse();
        let parents = locomotion.parents();
        let legs = locomotion.set().legs();
        let lerp = |a: f32, b: f32| a + (b - a) * alpha;
        // Where the clip puts each foot before the body is fitted to the ground.
        let turned = self.turned_at(alpha);
        let stride = from.stride.between(&to.stride, alpha);
        let mut plain_feet = [Vec3::ZERO; MAX_FEET];
        let clip_feet = Self::clip_feet(locomotion, turned, &stride, pose, &mut plain_feet);
        let mut plants = [None; MAX_FEET];
        let mut rolled = [None; MAX_FEET];
        if !locomotion.set().soles().is_empty() {
            let turned = turned.feet(locomotion);
            for (i, held) in plants.iter_mut().enumerate().take(legs.len()) {
                let foot = sole::Rolled::of(locomotion, i, pose, turned);
                *held = from.feet[i].plant.map(|plant| {
                    let since = self.ticks_since(plant.since(), from.tick, alpha);
                    plant.at(&foot, since, self.scale)
                });
                rolled[i] = Some(foot);
            }
        }
        let grounded = self.ground.is_some() && from.at.support == Support::Ground;
        let shift = inverse_rotation * self.stop.shift(alpha);
        let mut fitted = shift != Vec3::ZERO || !stride.plain();
        // A foot keeps level under a body that leans.
        fitted |= turned.lean.abs() > 1e-4 && !locomotion.set().soles().is_empty();
        let airborne = from.at.support == Support::Air;
        if grounded || airborne {
            let (a, b) = (&from.fit, &to.fit);
            let rise = lerp(a.rise.value, b.rise.value)
                - lerp(a.drop.value, b.drop.value)
                - lerp(a.dip.value, b.dip.value);
            let (pitch, roll) = (
                lerp(a.pitch.value, b.pitch.value),
                lerp(a.roll.value, b.roll.value),
            );
            fitted |= pitch.abs() + roll.abs() + rise.abs() > 1e-6;
            ground::fit_body(
                locomotion,
                pitch,
                roll,
                (Vec3::Y * rise + shift) / self.scale,
                pose,
            );
        } else if fitted {
            ground::fit_body(locomotion, 0.0, 0.0, shift / self.scale, pose);
        }
        look::turn(
            locomotion,
            lerp(from.fit.look_yaw.value, to.fit.look_yaw.value),
            lerp(from.fit.look_pitch.value, to.fit.look_pitch.value),
            pose,
        );
        for (i, l) in legs.iter().enumerate() {
            let foot = l.foot() as usize;
            let (clip, clip_rotation) = clip_feet[i];
            let solve = |pose: &mut Pose, target, rotation| {
                let hinge = locomotion.hinges().get(i).copied();
                let keep_bend = legs.len() == 2 && from.transition.is_some();
                let skeleton = (parents, locomotion.lasts());
                leg::solve_about(pose, skeleton, l, target, rotation, hinge, keep_bend);
            };
            if let Some((position, rotation)) = self.stop.sample(i, alpha) {
                let target = inverse.transform_point3(position);
                solve(pose, target, inverse_rotation * rotation);
                report.legs_solved += 1;
                continue;
            }
            // The ground under the clip's foot, as a model-space offset from the flat floor its
            // clips stand on, and the turn to its normal.
            let (offset, turn) = if grounded {
                let flat = world
                    .transform_point3(Vec3::new(clip.x, locomotion.grounds()[i], clip.z))
                    .y;
                let height = lerp(from.fit.grounds[i].value, to.fit.grounds[i].value);
                let normal = from.fit.normals[i]
                    .lerp(to.fit.normals[i], alpha)
                    .normalize_or(Vec3::Y);
                ((height - flat) / self.scale, ground::tilt(normal))
            } else {
                (0.0, Quat::IDENTITY)
            };
            let aim = from.fit.aims[i].0.lerp(to.fit.aims[i].0, alpha);
            let aim = if grounded {
                inverse_rotation * aim
            } else {
                Vec3::ZERO
            };
            // Ground that is level within rounding at the clips' own height under an unfitted
            // body leaves a swinging foot as the clip has it.
            let meets = fitted
                || aim != Vec3::ZERO
                || offset.abs() > 1e-4
                || turn.angle_between(Quat::IDENTITY) > 1e-3;
            let aim = aim / self.scale;
            let swing = clip + Vec3::Y * offset + aim;
            let swing_rotation = inverse_rotation * turn * world_rotation * clip_rotation;
            let mut lifted = self.lifted(locomotion, i, alpha);
            let target = match from.feet[i] {
                Foot {
                    held: Some(held), ..
                } => Some({
                    let (position, rotation) = plants[i].unwrap_or(held);
                    (
                        inverse.transform_point3(position),
                        inverse_rotation * rotation,
                        true,
                    )
                }),
                Foot {
                    release: Some(r), ..
                } => r
                    .at(self.ticks_since(r.start, from.tick, alpha))
                    .map(|(shifted, left)| {
                        let arc = r.arc(self.ticks_since(r.start, from.tick, alpha));
                        lifted = lifted.max(arc / self.scale);
                        let shown = world.transform_point3(swing) + shifted;
                        let rotation =
                            Quat::IDENTITY.slerp(r.turn, left) * world_rotation * swing_rotation;
                        (
                            inverse.transform_point3(shown),
                            inverse_rotation * rotation,
                            false,
                        )
                    }),
                Foot { .. } => None,
            };
            if airborne {
                let up = lerp(from.fit.tuck.value, to.fit.tuck.value).max(0.0);
                if fitted || up > 1e-4 || target.is_some() {
                    let (point, turn, _) = target.unwrap_or((clip, clip_rotation, false));
                    let point = point + Vec3::Y * up * TUCK_SHARE * locomotion.leg_reach();
                    let lateral = locomotion.forward().cross(Vec3::Y);
                    let turn = Quat::from_axis_angle(lateral, -up * TUCK_POINT) * turn;
                    solve(pose, point, turn);
                    report.legs_solved += 1;
                }
                continue;
            }
            // A change's decaying difference or a release may carry a swinging foot under the
            // ground its clips stand on: it is drawn on the ground instead. On the ground, a
            // swinging foot is solved to the clip's foot moved onto the ground under it.
            let floor = locomotion.floor(from.playing, i) + offset;
            let target = target.or_else(|| {
                if meets || rolled[i].is_some() {
                    Some((swing, swing_rotation, false))
                } else {
                    let shown = pose.model_position(foot);
                    (shown.y < floor + lifted).then(|| (shown, pose.model_rotation(foot), false))
                }
            });
            if self.stop.standing()
                && from.feet[i].held.is_none()
                && let Some((p, q)) = to.feet[i].held
            {
                // The change can end a few millimetres above the toe's final height.
                // Close that last distance over the tick, never at the next draw.
                let (point, turn, _) = target.unwrap_or((swing, swing_rotation, false));
                let amount = smooth(alpha);
                let target = point.lerp(inverse.transform_point3(p), amount);
                let rotation = turn.slerp(inverse_rotation * q, amount);
                solve(pose, target, rotation);
                report.legs_solved += 1;
            } else if let Some((target, rotation, held)) = target {
                let target = if held && grounded {
                    target
                } else if let Some(foot) = rolled[i].filter(|_| grounded) {
                    // Its heel and its ball stay over the ground, however far it tips.
                    let normal = from.fit.normals[i].lerp(to.fit.normals[i], alpha);
                    let flat = GroundHit {
                        height: 0.0,
                        normal,
                    };
                    let sole = sole::joint_over(self.scale, locomotion, i, flat);
                    let under = locomotion.grounds()[i] + offset - sole / self.scale + lifted;
                    let normal = inverse_rotation * normal.normalize_or(Vec3::Y);
                    target
                        + Vec3::Y * foot.sunk((target, rotation), (under, normal), to.fit.bears[i])
                } else {
                    Vec3::new(target.x, target.y.max(floor + lifted), target.z)
                };
                let target = if held {
                    target
                } else {
                    let over = lerp(from.fit.aims[i].1, to.fit.aims[i].1.max(from.fit.aims[i].1));
                    leg::eased(
                        pose,
                        l,
                        target,
                        smooth(over * 4.0) * smooth((1.0 - over) * 4.0),
                    )
                };
                solve(pose, target, rotation);
                report.legs_solved += 1;
            }
        }
        report
    }
}

/// Turn joint `j` about model up through itself.
fn turn_about_up(parents: &[Option<usize>], pose: &mut Pose, j: usize, angle: f32) {
    let above = parents[j].map_or(Quat::IDENTITY, |p| pose.model_rotation(p));
    pose.rotations[j] =
        (above.inverse() * Quat::from_rotation_y(angle) * above * pose.rotations[j]).normalize();
}
