//! Bring the world's models to the picture. An adjacent publication can name just the
//! slots that changed. A complete walk also covers cuts, a changed level and a new tree.
use thrum_core::Handle;
use thrum_render::extract::{RenderPatchSink, RenderSink};

use super::{
    Covered, Entity, ExtractReport, For, Model, PARTS, POOLS, Pose3d, PublicationPage,
    RenderExtractor, RenderRow, Retained, Solid, Solids, SourceTick, Stands, Stored, Transform3d,
    level_ground, life, parts,
};
use crate::frame::standing::Standing;

impl Solids {
    pub(in super::super) fn extract(
        &self,
        into: &mut RenderExtractor,
        page: &PublicationPage,
        game: crate::game::screen::published::PublishedView<'_>,
    ) -> ExtractReport {
        debug_assert!(std::ptr::eq(page, game.page()));
        let id = page.id();
        let source = SourceTick {
            epoch: id.epoch.0,
            tick: id.tick,
            timeline: page.timeline(),
        };
        let state = game.state();
        let standing = game.standing();
        let mut held = self.retained.borrow_mut();
        let retained = &mut *held;
        let previous = retained.source.replace(source);
        let new_tree = retained.tree_stamp != state.hierarchy.tree.stamp();
        retained.tree_stamp = state.hierarchy.tree.stamp();
        retained.ground[0] = retained.ground[1];
        retained
            .level
            .shelf()
            .follow(&game.presentation.primary().notes);
        retained.level.shelf().begin(state.stage.scene_entry);
        let relaid = retained.level.follow(
            &state.environment.level3d,
            &mut retained.materials,
            |material| {
                retained.changed.push(material);
            },
        );
        // Another scene may own a meadow. Only the ground on this page needs its walkers.
        let meadow = retained.lands.as_mut().is_some_and(|lands| {
            lands.follow(&state.environment.level3d);
            lands.ask_who_stands(game)
        });
        let endpoint = page.source_endpoint().map(|(id, timeline)| SourceTick {
            epoch: id.epoch.0,
            tick: id.tick,
            timeline,
        });
        let dirty = page.dirty();
        let changes = [
            dirty.structural(),
            dirty.component::<Stored<Model>>(),
            dirty.temporal::<Stored<Transform3d>>(),
        ];
        // Looking up each slot separately loses to walking the bound columns when nearly
        // everyone moves. Count before sorting, even if a slot could appear twice.
        let visits =
            retained.revisit.len() + changes.iter().map(|slots| slots.len()).sum::<usize>();
        let all = page.len() + retained.level.standing().len();
        // A cut may move an unchanged row, and grass asks who stands near the eye each tick.
        // A patch needs the same starting point for the retained materials and the visual rows.
        let patch = endpoint == previous
            && visits < all - all / 4
            && !new_tree
            && !relaid
            && !meadow
            && game.presentation.primary().pending_pose_cuts.is_empty()
            && state.hierarchy.cuts.identities().is_empty();
        drop(held);

        let models = Models {
            solids: self,
            game,
            standing,
            jumped: &game.presentation.primary().pending_pose_cuts,
            new_tick: previous != Some(source),
        };
        let report = into.extract_adaptive(
            source,
            if patch { endpoint } else { None },
            [0.0; 3],
            |sink| models.complete(page, sink),
            |sink| models.patch(page, changes, sink),
        );
        let mut held = self.retained.borrow_mut();
        let retained = &mut *held;
        retained.wheels.follow(
            page,
            |handle| {
                life(
                    handle.generation,
                    retained.cuts[handle.slot as usize],
                    false,
                )
            },
            &mut retained.materials,
            |material| retained.changed.push(material),
        );
        report
    }
}

struct Models<'a> {
    solids: &'a Solids,
    game: crate::game::screen::published::PublishedView<'a>,
    standing: Standing<'a>,
    jumped: &'a std::collections::HashSet<Entity>,
    new_tick: bool,
}

impl Models<'_> {
    fn complete(&self, page: &PublicationPage, sink: &mut RenderSink<'_>) {
        let mut retained = self.solids.retained.borrow_mut();
        if level_ground(self.game).is_some() {
            sink.push_row(retained.ground[0].row());
        }
        for row in retained.level.standing() {
            sink.push_row(*row);
        }
        #[cfg(debug_assertions)]
        {
            retained.complete_walks += 1;
        }
        retained.revisit.clear();
        retained.swinging.clear();
        page.visit2::<Stored<Model>, Stored<Transform3d>>(|handle, id, model, transform| {
            if let (Some(model), Some(_)) = (model, transform)
                && self.place(&mut retained, handle, Entity(id.0), &model.0, |_, row| {
                    sink.push_row(row);
                })
            {
                retained.revisit.push(handle.slot);
            }
        });
    }

    fn patch(&self, page: &PublicationPage, changes: [&[u32]; 3], sink: &mut RenderPatchSink<'_>) {
        let mut retained = self.solids.retained.borrow_mut();
        retained.swinging.clear();
        if level_ground(self.game).is_some() {
            sink.set_row(retained.ground[0].row());
        } else {
            sink.remove(0);
        }
        let mut slots = std::mem::take(&mut retained.revisit);
        for changed in changes {
            slots.extend_from_slice(changed);
        }
        slots.sort_unstable();
        slots.dedup();
        slots.retain(|&slot| {
            // A slot can disappear, lose its model or change from a three-piece capsule to one box.
            let mut shown = [false; POOLS as usize];
            let mut revisit = false;
            if let Some(handle) = page.handle(slot)
                && let Some(id) = page.stable_id(slot)
                && let Some(model) = page.component::<Stored<Model>>(handle)
                && page.component::<Stored<Transform3d>>(handle).is_some()
            {
                revisit = self.place(
                    &mut retained,
                    handle,
                    Entity(id.0),
                    &model.0,
                    |pool, row| {
                        shown[pool as usize] = true;
                        sink.set_row(row);
                    },
                );
            }
            for pool in 0..POOLS {
                if !shown[pool as usize] {
                    sink.remove(self.solids.layout.slot(pool, slot));
                }
            }
            revisit
        });
        retained.revisit = slots;
    }

    /// Return whether the model needs another visit without a change to its own components.
    fn place(
        &self,
        retained: &mut Retained,
        handle: Handle,
        entity: Entity,
        model: &Model,
        mut write: impl FnMut(u32, RenderRow),
    ) -> bool {
        if self.game.state().hierarchy.tree.is_disabled(entity) {
            return false;
        }
        let model = retained
            .level
            .shelf()
            .cuts()
            .whole(model, retained.level.moving());
        let ends = self.standing.ends::<Transform3d>(handle, entity);
        if ends.swings {
            retained.swinging.push(entity);
        }
        let slot = handle.slot as usize;
        let covered = if model.material.cover.laid().is_some() {
            let scale = [ends.now.scale.float(); 3];
            let seed = u16::try_from(entity.0 & 0xffff).unwrap_or(0);
            Covered::new(&model, scale, Stands::Free { seed })
        } else {
            model.material.into()
        };
        if retained.materials[slot] != covered {
            retained.materials[slot] = covered;
            retained.changed.push(handle.slot);
        }
        if let Solid::Made(ref made) = model.solid {
            let at = ends.now.position.f32();
            let reach =
                (model.size.length() / 2 + model.off_centre().length()) * ends.now.scale.abs();
            let cameras = self.game.viewers().iter().filter_map(|screen| {
                let [w, h] = screen.rectangle.size();
                Some((screen.view3d?, w / h))
            });
            let near = retained.made[slot].1.finest(cameras, at, reach.float());
            let mesh = retained.level.shelf().mesh(made, near, For::Tick);
            retained.made[slot] = (mesh, near);
        }
        let made = retained.made[slot].0;
        if let Some(lands) = &mut retained.lands {
            lands.stands(entity, &model, ends.now, ends.from != ends.now);
        }
        if self.new_tick && self.jumped.contains(&entity) {
            retained.cuts[slot] = retained.cuts[slot].wrapping_add(1);
        }
        let life = life(handle.generation, retained.cuts[slot], false);
        let stood = |at: Transform3d| {
            let pose = Pose3d::sample(at, None, 1.0, false, false);
            parts(&model, pose, [pose.scale; 3])
        };
        let mut before = [None; PARTS as usize];
        // Most of a world stands still, and there each piece comes from where it is.
        if ends.from != ends.now {
            for (slot, part) in before.iter_mut().zip(stood(ends.from)) {
                *slot = Some(part);
            }
        }
        for part in stood(ends.now) {
            let mut row = RenderRow::new(
                self.solids.layout.slot(part.pool, handle.slot),
                life,
                entity.0,
                part.position.map(f64::from),
                u64::from(handle.slot) + 1,
            )
            .with_basis(part.basis);
            if matches!(model.solid, Solid::Made(_)) {
                row = row.with_mesh(made);
            }
            // A piece that had no size a tick ago comes from nowhere.
            let from = before.iter().flatten().find(|from| from.pool == part.pool);
            let from = from.unwrap_or(&part);
            let position = from.position.map(f64::from);
            write(part.pool, row.with_previous(position, Some(from.basis)));
        }
        matches!(model.solid, Solid::Made(_)) || self.standing.parent(entity).is_some()
    }
}
