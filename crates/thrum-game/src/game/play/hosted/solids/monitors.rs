//! Decide which mounted pictures can reach a player before spending a GPU
//! turn. Camera and screen poses come from the same dressed publication.

use super::super::surfaces::{Channel, Channels};
use super::{Entity, FrameError, Model, Solids, Stored, Transform3d};
use glam::Vec3;
use thrum_render::{
    monitor::{MONITOR_SLOTS, Monitor, Monitors},
    runtime::ViewPane,
};
use {
    crate::definition::material::Under,
    crate::frame::camera3d::View,
    crate::game::screen::published::PublishedView,
    crate::{View3d, ViewName},
};

fn owner(game: PublishedView<'_>, mut entity: Entity) -> usize {
    let players = crate::Players(&game.state().players.roster);
    let count = game.presentation.count_for(game.definition);
    loop {
        if let Some(seat) = game.viewers()[..count].iter().position(|viewer| {
            viewer.player.and_then(|player| players.character(player)) == Some(entity)
        }) {
            return seat;
        }
        let Some(parent) = game.state().hierarchy.tree.parent(entity) else {
            return 0;
        };
        entity = parent;
    }
}

fn mount(
    game: PublishedView<'_>,
    entity: Entity,
    handle: thrum_core::Handle,
    view: View3d,
    alpha: f32,
) -> Result<Monitor, FrameError> {
    let seat = owner(game, entity);
    let screen = &game.viewers()[seat];
    let standing = screen.standing(game.state(), game.presentation.published().slots());
    let looks = screen.looks.borrow();
    let at = standing
        .dressed(alpha, &looks.poses)
        .shown::<Transform3d>(handle, entity)
        .ok_or_else(|| {
            FrameError::Scene(format!("View3d '{}' needs a Transform3d", view.channel()))
        })?;
    Ok(view.mount(
        entity,
        u8::try_from(seat).expect("a local player"),
        at.pose.position,
        at.pose.rotation,
    ))
}

struct Eye {
    view: View,
    aspect: f32,
}
impl Eye {
    fn sees(&self, point: [f32; 3], radius: f32) -> bool {
        let at = self.view.rotation.conjugate()
            * (Vec3::from_array(point) - Vec3::from_array(self.view.eye));
        let z = -at.z;
        if z + radius < self.view.near {
            return false;
        }
        let y = (0.5 * self.view.fov.to_radians()).tan();
        let inside = |axis: f32, slope: f32| axis.abs() <= z * slope + radius * slope.hypot(1.0);
        inside(at.x, y * self.aspect) && inside(at.y, y)
    }
}

fn show(views: &mut Monitors, channels: &Channels, name: ViewName) {
    for (channel, camera) in channels.iter().zip(&mut views.slots) {
        if channel.is_some_and(|channel| channel.name == name)
            && let Some(view) = camera
        {
            view.visible = true;
        }
    }
}

fn find_screens(
    game: PublishedView<'_>,
    alpha: f32,
    window: [u32; 2],
    solids: &Solids,
    channels: &Channels,
    views: &mut Monitors,
) {
    let state = game.state();
    let count = game.presentation.count_for(game.definition);
    let level = solids.retained.borrow();
    for (seat, screen) in game.viewers()[..count].iter().enumerate() {
        let view = screen
            .view3d
            .filter(|_| screen.shown_scene == Some(state.stage.scene_entry))
            .unwrap_or_else(|| {
                game.definition.views()[state.stage.scene]
                    .camera3d
                    .unwrap_or_default()
                    .view()
            });
        let Some(pane) = ViewPane::player(
            window,
            u8::try_from(count).expect("local players"),
            u8::try_from(seat).expect("a seat"),
        ) else {
            continue;
        };
        #[expect(clippy::cast_precision_loss, reason = "display pixels fit in a float")]
        let aspect = pane.extent[0] as f32 / pane.extent[1] as f32;
        let eye = Eye { view, aspect };
        let looks = screen.looks.borrow();
        let showing = screen
            .standing(state, game.presentation.published().slots())
            .dressed(alpha, &looks.poses);
        game.page()
            .visit2::<Stored<Model>, Stored<Transform3d>>(|handle, id, model, _| {
                let Some(model) = model else {
                    return;
                };
                let entity = Entity(id.0);
                let dressing = looks.poses.models.get(entity);
                let material =
                    dressing.map_or(model.0.material, |change| change.material(model.0.material));
                let Under::View { name, .. } = material.cover.under else {
                    return;
                };
                if state.hierarchy.tree.is_disabled(entity) {
                    return;
                }
                let Some(at) = showing.shown::<Transform3d>(handle, entity) else {
                    return;
                };
                let reach = (model.0.size.length() / 2 + model.0.off_centre().length()).float();
                let radius = reach * Vec3::from_array(at.scale).abs().max_element();
                if !at.hidden
                    && dressing.is_none_or(crate::frame::model::ModelDressing::own_eyes)
                    && (at.held.is_some() || eye.sees(at.pose.position, radius))
                {
                    show(views, channels, name);
                }
            });
        for row in level.level.standing() {
            let Some(slot) = row
                .material
                .checked_sub(1)
                .and_then(|i| usize::try_from(i).ok())
            else {
                continue;
            };
            let Some(piece) = level.materials.get(slot) else {
                continue;
            };
            let Under::View { name, .. } = piece.material.cover.under else {
                continue;
            };
            let radius = row.basis.map_or(1.0, |basis| {
                basis
                    .into_iter()
                    .map(|axis| Vec3::from_array(axis).length())
                    .sum()
            });
            #[expect(
                clippy::cast_possible_truncation,
                reason = "matches the packed GPU position"
            )]
            let point = row.position.map(|n| n as f32);
            if eye.sees(point, radius) {
                show(views, channels, name);
            }
        }
    }
}

impl Solids {
    pub(super) fn needs_cameras(page: &thrum_core::sim::PublicationPage) -> bool {
        page.bind::<Stored<View3d>>().is_selected()
    }

    pub(in super::super) fn monitors(
        &self,
        game: PublishedView<'_>,
        alpha: f32,
        window: [u32; 2],
    ) -> Result<Monitors, FrameError> {
        let mut views = Monitors {
            now: game.viewers()[0].observed,
            slots: [None; MONITOR_SLOTS],
        };
        let previous = self
            .retained
            .borrow()
            .pictures
            .cameras
            .as_deref()
            .copied()
            .unwrap_or_default();
        let mut fresh: [Option<(ViewName, Monitor)>; MONITOR_SLOTS] = [None; MONITOR_SLOTS];
        let mut error = None;
        game.page()
            .visit2::<Stored<View3d>, Stored<Transform3d>>(|handle, id, camera, _| {
                let Some(view) = camera.map(|column| column.0) else {
                    return;
                };
                let entity = Entity(id.0);
                if error.is_some() || game.state().hierarchy.tree.is_disabled(entity) {
                    return;
                }
                if fresh
                    .iter()
                    .flatten()
                    .any(|(key, _)| *key == view.channel())
                {
                    error = Some(FrameError::Scene(format!(
                        "more than one View3d named '{}'",
                        view.channel()
                    )));
                    return;
                }
                let Some(free) = fresh.iter_mut().find(|entry| entry.is_none()) else {
                    error = Some(FrameError::Scene(format!(
                        "a scene can show at most {MONITOR_SLOTS} in-world cameras"
                    )));
                    return;
                };
                match mount(game, entity, handle, view, alpha) {
                    Ok(camera) => *free = Some((view.channel(), camera)),
                    Err(why) => error = Some(why),
                }
            });
        if let Some(error) = error {
            return Err(error);
        }
        let mut channels = Channels::default();
        for (slot, old) in previous.iter().enumerate() {
            let Some(channel) = old else {
                continue;
            };
            if let Some(entry) = fresh.iter_mut().find(|entry| {
                entry.is_some_and(|(name, view)| {
                    channel.name == name
                        && channel.camera == view.camera
                        && channel.size.map(u32::from) == view.extent
                })
            }) {
                views.slots[slot] = entry.take().map(|(_, view)| view);
                channels[slot] = Some(*channel);
            }
        }
        for (name, view) in fresh.into_iter().flatten() {
            let slot = channels
                .iter()
                .position(Option::is_none)
                .expect("bounded view count");
            views.slots[slot] = Some(view);
            channels[slot] = Some(Channel {
                camera: view.camera,
                name,
                size: view
                    .extent
                    .map(|side| u16::try_from(side).expect("declared extent")),
                ready: false,
            });
        }
        if channels.iter().any(Option::is_some) {
            find_screens(game, alpha, window, self, &channels, &mut views);
        }
        if previous != channels {
            let pictures = &mut self.retained.borrow_mut().pictures;
            *pictures.cameras.get_or_insert_with(Box::default).as_mut() = channels;
            pictures.changed_cameras = true;
        }
        Ok(views)
    }

    pub(in super::super) fn monitor_submitted(&self, slot: usize) {
        let pictures = &mut self.retained.borrow_mut().pictures;
        if let Some(channel) = pictures
            .cameras
            .as_deref_mut()
            .and_then(|channels| channels[slot].as_mut())
            && !channel.ready
        {
            channel.ready = true;
            pictures.changed_cameras = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Camera3d, Game, Material, Scene,
        game::play::hosted::surfaces::{Covered, Shown},
    };
    use thrum_render::{abi::MaterialRecord, synthetic::Reconstruction};

    #[test]
    fn a_replacement_camera_never_inherits_a_finished_picture_or_aliases_a_name() -> crate::Result {
        let mut game = Game::new("Station")
            .component::<View3d>()
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::looking_at([0.0, 0.0, 6.0], [0.0; 3]));
            })
            .test()?;
        let name = ViewName::new("gate");
        let lens = View3d::new(name);
        let first = game.spawn((Transform3d::ORIGIN, lens))?;
        let material = Material::monitor(name);
        game.spawn((
            Transform3d::ORIGIN,
            Model::cuboid(1, 1, 1).material(material),
        ))?;
        game.step()?;
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let solids = Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (None, Shown::new(None, None)),
        );
        let submitted = || {
            let record =
                Covered::from(material).record(1.0, &mut solids.retained.borrow_mut().pictures);
            record.flags[0] & MaterialRecord::VIEW != 0
        };
        let request = solids
            .monitors(game.published_view(), 1.0, [320, 240])
            .unwrap();
        assert!(request.slots[0].is_some_and(|view| view.visible));
        assert!(!submitted());
        solids.monitor_submitted(0);
        assert!(submitted());
        let next = game.spawn((Transform3d::at(1, 2, 0), lens))?;
        game.step()?;
        let error = solids
            .monitors(game.published_view(), 1.0, [320, 240])
            .err()
            .expect("two gates");
        assert!(error.to_string().contains("gate"));
        assert!(submitted());
        game.despawn(first)?;
        game.step()?;
        let request = solids
            .monitors(game.published_view(), 1.0, [320, 240])
            .unwrap();
        assert_eq!(request.slots[0].unwrap().camera, next.0);
        assert!(!submitted());
        for i in 1..=8 {
            game.spawn((Transform3d::ORIGIN, View3d::new(name.nth(i))))?;
        }
        game.step()?;
        let error = solids
            .monitors(game.published_view(), 1.0, [320, 240])
            .err()
            .expect("ninth gate");
        assert!(error.to_string().contains("at most 8"));
        Ok(())
    }
}
