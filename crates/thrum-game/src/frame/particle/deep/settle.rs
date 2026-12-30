//! Settle this picture's 3D groups, including the bursts requested by the viewer.
use super::{Aim, Birth, Burst3d, Group, Made, Point, Scene, Spotted, mark};
use crate::frame::particle::{
    ScreenParticles,
    life::{burst_seed, nth_seed, thrown},
};
impl ScreenParticles {
    pub(crate) fn burst3d(
        &mut self,
        asked: &Burst3d,
        place: Spotted,
        made: Made,
        scene: &Scene<'_>,
    ) {
        let known = scene.effects.get(&asked.effect.id);
        if known.is_some_and(|spec| !self.fits(asked.effect, spec, true))
            || !place.at.iter().all(|part| part.is_finite())
        {
            return;
        }
        let spec = known.unwrap_or_else(|| mark());
        let aim = Aim {
            of: None,
            spot: asked.spot,
            place,
            toward: asked.toward,
            drift: asked.drift,
            made,
        };
        let count = if known.is_some() {
            thrown(spec.count, asked.rate, scene.amount)
        } else {
            1
        };
        let base = burst_seed(asked.effect, self.burst_counter);
        self.burst_counter = self.burst_counter.wrapping_add(1);
        let most = count.min(scene.most);
        self.skipped_births = self.skipped_births.saturating_add((count - most) as u64);
        let group = u32::try_from(self.groups.len()).expect("a screen shows fewer than 2^32");
        self.groups.push(Group {
            mark: known.is_none(),
            ..Group::new(asked.effect, &aim, true)
        });
        for index in 0..most {
            let birth = Birth {
                effect: asked.effect,
                time: scene.now,
                at: place.at,
                scale: asked.scale,
                color: asked.color.0.map(crate::Num::float),
                seed: nth_seed(base, index as u64),
                group,
            };
            let mut particle = birth.spawn(spec, &aim);
            if known.is_none() {
                particle.life = f64::from(asked.lasting.max(1e-4));
            }
            self.births.push(particle);
        }
    }

    /// Settle a 3D picture, after its bursts and streams are asked for.
    pub(crate) fn settle3d(&mut self, scene: &Scene<'_>) {
        let (most, amount) = (scene.most, scene.amount);
        self.settle_with(scene.now, most, amount, scene.effects, |all| {
            all.count_groups();
            all.evaluate3d(scene);
        });
    }

    /// Let go of the bursts and streams that have nothing alive and are not asked for, and find
    /// where the others' particles were born.
    fn count_groups(&mut self) {
        for group in &mut self.groups {
            group.alive = 0;
        }
        for particle in &self.live {
            let group = &mut self.groups[particle.deep.group as usize];
            let at = Point::from_array(particle.origin);
            if group.alive == 0 {
                (group.born, group.since) = ([at; 2], particle.birth_time);
                group.scale = particle.scale;
            } else {
                let [least, most] = group.born;
                group.born = [least.min(at), most.max(at)];
                group.since = group.since.min(particle.birth_time);
                group.scale = group.scale.max(particle.scale);
            }
            group.alive += 1;
        }
        let mut asked = vec![false; self.groups.len()];
        for index in self.streams.values().filter_map(|stream| stream.group) {
            asked[index as usize] = true;
        }
        let mut moved = Vec::with_capacity(self.groups.len());
        let mut kept = 0;
        for (group, asked) in self.groups.iter().zip(&asked) {
            moved.push(kept);
            kept += u32::from(group.alive > 0 || *asked);
        }
        if kept as usize == self.groups.len() {
            return;
        }
        let mut asked = asked.into_iter();
        self.groups
            .retain(|group| asked.next().unwrap_or(false) || group.alive > 0);
        for particle in &mut self.live {
            particle.deep.group = moved[particle.deep.group as usize];
        }
        for index in self.streams.values_mut().filter_map(|s| s.group.as_mut()) {
            *index = moved[*index as usize];
        }
    }

    fn evaluate3d(&mut self, scene: &Scene<'_>) {
        self.settled3d.clear();
        // What a group's particles are drawn by, or none for one that does not show.
        let mut shown = Vec::with_capacity(self.groups.len());
        for group in &mut self.groups {
            let own = scene.effects.get(&group.effect.id);
            let spec = if group.mark { Some(mark()) } else { own };
            // A file that a live edit made 2D shows no more of its particles.
            let spec = spec.and_then(|spec| Some((spec, spec.deep.as_ref()?)));
            let Some((spec, deep)) = spec.filter(|_| group.alive > 0) else {
                shown.push(None);
                continue;
            };
            if spec.follows
                && let Some(place) = (scene.place)(group.spot)
            {
                group.place = place;
            }
            let seen = scene
                .sight
                .is_none_or(|sight| group.seen(&sight, scene, spec, deep));
            shown.push(seen.then_some((spec, deep)));
        }
        let mut middles = vec![(Point::ZERO, 0.0_f32); self.groups.len()];
        for particle in &mut self.live {
            let index = particle.deep.group;
            let Some((spec, deep)) = shown[index as usize] else {
                particle.deep.before = None;
                continue;
            };
            let group = &self.groups[index as usize];
            if let Some(settled) = particle.settle(scene, group, spec, deep) {
                let (sum, count) = &mut middles[index as usize];
                *sum += Point::from_array(settled.drawn.at);
                *count += 1.0;
                self.settled3d.push(settled);
            }
        }
        for (group, (sum, count)) in self.groups.iter_mut().zip(middles) {
            if count > 0.0 {
                group.middle = (sum / count).to_array();
                #[cfg(not(thrum_flat))]
                group.sky.follow(group.middle, scene.dt, scene.roofs);
            }
        }
    }
}
