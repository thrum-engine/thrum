//! What shows a model from the game's assets, an entity or a piece of the level, as copies the
//! cooked contribution draws.
//!
//! The list is written once for each picture, after its frame functions. Only a game whose
//! catalog has models names the code that draws it: the catalog's own source installs it.
use std::{cell::RefCell, collections::BTreeSet};

use glam::{Mat3, Mat4, Vec3};
use thrum_asset_gpu::{
    InstanceClip, InstanceClips, InstanceLook, InstancePose, InstancedModel, ModelInstance,
    ModelInstances,
};
use thrum_render::extract::SourceTick;

use super::{Source, shades::Surfaces, solids::Solids};
use crate::{
    Entity, Model, ModelClip, Num, Pose3d,
    data::Stored,
    frame::held::Shrink,
    game::{
        assets::{CatalogModel, ModelOrder, Models},
        figures,
    },
    level3d::{Drawn, Held},
};
use crate::{
    Material,
    definition::{clip::PlayedPose, material::Under, model::Solid},
};

/// Sets the pieces' keys apart from the entities', which are 32 bits long.
const PIECES: u64 = 1 << 63;

/// The piece of the level that a copy shows, or none for an entity's, whose key is its slot.
#[cfg(feature = "dev")]
pub(super) const fn piece_of(key: u64) -> Option<u64> {
    if key & PIECES == 0 {
        None
    } else {
        Some(key & !PIECES)
    }
}

/// How much brighter than white a surface with a glow of one is.
pub(super) const GLOW: f32 = 2.5;

/// The generated catalog links the device implementation for a model.
#[derive(Clone, Copy)]
pub(in crate::game) struct Make(fn(Vec<InstancedModel>) -> ModelInstances);
pub(in crate::game) static LINK: Make = Make(ModelInstances::new);

/// The copies of one picture and the joints of those that walk, kept from picture to picture.
type Lists = (Vec<ModelInstance>, Vec<[[f32; 4]; 4]>);

/// The models of a running 3D game.
pub(in crate::game::play) struct Props {
    list: ModelInstances,
    order: ModelOrder,
    spare: RefCell<Lists>,
    /// The mistakes already told, by asset and clip.
    told: RefCell<BTreeSet<(u128, u128)>>,
}

impl Props {
    /// Prepare a list of the catalog's models, or `None` for a catalog without any.
    pub(in crate::game::play) fn new(models: &Models, factory: Option<Make>) -> Option<Self> {
        let Make(draw) = factory.filter(|_| !models.is_empty())?;
        let order = models.order().clone();
        let models = models
            .iter()
            .map(|model| InstancedModel {
                name: model.name.clone(),
                clips: model.clips.iter().map(|clip| clip.name.clone()).collect(),
                walks: model.no_figure.is_none(),
                cloths: model.cloths.clone(),
            })
            .collect();
        Some(Self {
            list: draw(models),
            order,
            spare: RefCell::default(),
            told: RefCell::default(),
        })
    }

    /// The list to attach to the cooked contribution.
    pub(in crate::game::play) fn list(&self) -> ModelInstances {
        self.list.clone()
    }

    /// The place of a planted model in the list, and what stands it on a plant's foot.
    pub(super) fn stands(&self, model: &Model, models: &[CatalogModel]) -> Option<(usize, Mat4)> {
        let Solid::Asset(asset) = model.solid else {
            return None;
        };
        let id = asset.name.id();
        let index = self.order.position(id);
        if index.is_none() {
            self.tell(id, 0, || {
                crate::game::assets::missing_model("a planting", asset)
            });
        }
        let shown = Shown {
            model,
            material: model.material,
            pose: Pose3d::sample(crate::Transform3d::ORIGIN, None, 1.0, false, false),
            scale: [1.0; 3],
            played: None,
            figure: None,
            held: None,
            key: 0,
            life: 0,
            of_carrier: false,
            audience_mask: u8::MAX,
            stands: false,
        };
        index.map(|index| (index, transform(&shown, &models[index], asset)))
    }

    /// Say once that something cannot be shown, and why.
    fn tell(&self, asset: u128, clip: u128, error: impl FnOnce() -> crate::Error) {
        if self.told.borrow_mut().insert((asset, clip)) {
            crate::notice::say(&error().to_string());
        }
    }
}

/// One copy of an asset in a picture.
pub(super) struct Shown<'a> {
    pub(super) model: &'a Model,
    pub(super) material: Material,
    pub(super) pose: Pose3d,
    /// The scale on each of the model's own axes, the pose's included.
    pub(super) scale: [f32; 3],
    pub(super) played: Option<PlayedPose>,
    /// How its body has it, when it is a figure.
    pub(super) figure: Option<figures::host::Drawn<'a>>,
    /// How a model in the player's hand is drawn from that pose.
    pub(super) held: Option<Shrink>,
    pub(super) key: u64,
    pub(super) life: u64,
    /// It is somebody who carries a lamp, or is attached to them.
    pub(super) of_carrier: bool,
    audience_mask: u8,
    /// It is a piece of the level.
    pub(super) stands: bool,
}

/// The level's pieces that show an asset, where the level holds them.
fn pieces(level: &Held, time: (u64, f32, u32)) -> impl Iterator<Item = Shown<'_>> {
    let (tick, alpha, rate) = time;
    level.drawn().filter_map(move |(piece, drawn)| {
        let Drawn::Model(model, at) = drawn else {
            return None;
        };
        matches!(model.solid, Solid::Asset(_)).then(|| Shown {
            model,
            material: model.material,
            pose: Pose3d::sample(at, None, 1.0, false, false),
            scale: [at.scale.float(); 3],
            played: model.played.map(|played| played.pose(tick, alpha, rate)),
            figure: None,
            held: None,
            key: PIECES | piece.0,
            life: 1,
            of_carrier: false,
            audience_mask: u8::MAX,
            stands: true,
        })
    })
}

/// Where a model's own file coordinates are in the world.
fn transform(shown: &Shown<'_>, file: &CatalogModel, own: crate::ModelAsset) -> Mat4 {
    // A figure is turned from the front of its own file, which its feet give away, to the way an
    // entity faces. Any other model says so itself.
    let (own_turn, front) = shown.figure.map_or_else(
        || (shown.model.facing(), 0.0),
        |figure| (crate::Rot3::IDENTITY, figure.front),
    );
    let rotation = shown.pose.rotation * own_turn;
    let axis = |x, y, z| Vec3::from_array(rotation.rotate(crate::vec3(x, y, z)).f32());
    let axes = [axis(1, 0, 0), axis(0, 1, 0), axis(0, 0, 1)];
    let front = Mat3::from_rotation_y(front);
    let axes = Mat3::from_cols_array_2d(&axes.map(|axis| axis.to_array())) * front;
    let axes = [axes.x_axis, axes.y_axis, axes.z_axis];
    let by = Vec3::from_array(shown.model.stretch(own).f32()) * Vec3::from_array(shown.scale);
    let mut origin = Vec3::from_array(shown.pose.position);
    if shown.model.stance.standing {
        // The box is the file's as it was last cooked, so an edited model still stands.
        let [low, high] = [file.low, file.high].map(Vec3::from_array);
        let mut foot = ((low + high) * 0.5).with_y(low.y);
        if shown.model.stance.tip != crate::Angle::ZERO {
            // One that leans stands on its lowest corner, as its collider does.
            foot = (low + high) * 0.5;
            let up = Vec3::from_array(shown.pose.rotation.axes()[1].f32());
            origin += up * (shown.model.reaches_down().float() * shown.scale[1]);
        }
        let foot = foot * by;
        origin -= axes[0] * foot.x + axes[1] * foot.y + axes[2] * foot.z;
    }
    Mat4::from_cols(
        (axes[0] * by.x).extend(0.0),
        (axes[1] * by.y).extend(0.0),
        (axes[2] * by.z).extend(0.0),
        origin.extend(1.0),
    )
}

pub(super) fn look(material: Material) -> InstanceLook {
    let [r, g, b, _] = material.color.0.map(Num::float);
    if material.cover.under == Under::Own {
        return InstanceLook::Own([r, g, b].map(|channel| channel.max(0.0)));
    }
    let shine = material.glow.float() * GLOW;
    InstanceLook::Painted {
        colour: [r, g, b].map(|channel| channel.clamp(0.0, 1.0)),
        roughness: material.roughness.float().clamp(0.0, 1.0),
        metalness: f32::from(u8::from(material.metal)),
        glow: [r * shine, g * shine, b * shine],
    }
}

impl Props {
    /// Add one copy to a picture's list, if the model is an asset.
    pub(super) fn add(
        &self,
        (into, joints): (&mut Vec<ModelInstance>, &mut Vec<[[f32; 4]; 4]>),
        (models, shades): (&[CatalogModel], Option<&Surfaces>),
        shown: &Shown<'_>,
    ) {
        let Solid::Asset(asset) = shown.model.solid else {
            return;
        };
        let id = asset.name.id();
        let Some(index) = self.order.position(id) else {
            self.tell(id, 0, || {
                crate::game::assets::missing_model("a rule", asset)
            });
            return;
        };
        let file = &models[index];
        let transform = transform(shown, file, asset);
        let volume = transform.determinant();
        if !(transform.is_finite() && volume.is_finite() && volume.abs() > 1e-18) {
            return;
        }
        let drawn = shown.held.map_or(transform, |held| {
            let [x, y, z, at] = transform.to_cols_array_2d();
            let axes = [x, y, z].map(|[x, y, z, _]| [x, y, z]);
            let [x, y, z] = held
                .basis(axes)
                .map(|axis| Vec3::from_array(axis).extend(0.0));
            let at = held.point([at[0], at[1], at[2]]);
            Mat4::from_cols(x, y, z, Vec3::from_array(at).extend(1.0))
        });
        let clip = |(clip, seconds, looping): (ModelClip, f32, bool)| {
            let found = self.order.clip(index, clip.clip.id);
            if found.is_none() {
                self.tell(id, clip.clip.id, || {
                    crate::game::assets::missing_model_clip("a rule", asset, clip)
                });
            }
            found.map(|clip| InstanceClip {
                clip,
                seconds,
                looping,
            })
        };
        let pose = shown.played.and_then(|played| {
            Some(InstancePose::Clips(InstanceClips {
                to: clip(played.to)?,
                from: played.from.and_then(clip),
                blend: played.blend,
            }))
        });
        // A figure's body has what its model plays in it, unless a frame function plays it.
        let walked = shown.figure.filter(|figure| !figure.joints.is_empty());
        let walked = walked.map(|walked| {
            let first = joints.len();
            joints.extend_from_slice(walked.joints);
            InstancePose::Joints {
                first,
                reach: walked.reach,
                worn: walked.worn,
            }
        });
        let pose = walked.or(pose);
        into.push(ModelInstance {
            model: index,
            key: shown.key,
            life: shown.life,
            transform: drawn.to_cols_array_2d(),
            look: look(shown.material),
            pose,
            normals: shown
                .held
                .map(|_| Mat3::from_mat4(transform).to_cols_array_2d()),
            casts_shadows: shown.held.is_none(),
            audience_mask: shown.audience_mask,
            of_carrier: shown.of_carrier,
            stands: shown.stands,
            worn: shades.and_then(|shades| shades.worn(&shown.material, false)),
        });
    }

    /// Write the list of one picture, and say which models it shows.
    pub(super) fn show(
        &self,
        (models, shades): (&[CatalogModel], Option<&Surfaces>),
        solids: &Solids,
        game: crate::game::PublishedView<'_>,
        source: SourceTick,
        alpha: f32,
    ) -> BTreeSet<usize> {
        let Some(page) = Some(game.page())
            .filter(|page| page.id().tick == source.tick && page.timeline() == source.timeline)
        else {
            return BTreeSet::new();
        };
        let looks = game.presentation.eye().looks.borrow();
        let showing = game.standing().showing(alpha, Some(&looks));
        let (mut list, mut joints) = self.spare.take();
        page.bind::<Stored<Model>>().visit(|handle, id, model| {
            if !matches!(model.0.solid, Solid::Asset(_)) {
                return;
            }
            let entity = Entity(id.0);
            let Some(shown) = game
                .resolved_model(showing, entity, handle, model.0.clone())
                .filter(|shown| !shown.hidden)
            else {
                return;
            };
            if game.presentation.eye().figures.waits(entity) {
                return;
            }
            let own = shown.model.material;
            let material = looks
                .models
                .get(entity)
                .map_or(own, |dressing| dressing.material(own));
            let shown = Shown {
                model: &shown.model,
                material,
                pose: shown.pose,
                scale: shown.scale,
                played: shown.played,
                figure: game.presentation.eye().figures.drawn(entity),
                held: shown.held,
                key: u64::from(handle.slot),
                life: solids.life(handle, shown.held.is_some()),
                of_carrier: looks.lamps.carries(entity),
                audience_mask: if shown.own_eyes {
                    u8::MAX
                } else {
                    !(1 << game.presentation.eye().viewer)
                },
                stands: false,
            };
            self.add((&mut list, &mut joints), (models, shades), &shown);
        });
        super::wheels::from_assets(game, page, showing, |handle, wheel| {
            let shown = Shown {
                model: &wheel.model,
                material: wheel.model.material,
                pose: wheel.pose,
                scale: wheel.scale,
                played: None,
                figure: None,
                held: None,
                key: wheel.key,
                life: solids.life(handle, false),
                of_carrier: false,
                audience_mask: u8::MAX,
                stands: false,
            };
            self.add((&mut list, &mut joints), (models, shades), &shown);
        });
        let state = game.state();
        let time = (
            game.tick(),
            state.way_through(alpha),
            game.definition.program().rate(),
        );
        for piece in pieces(&state.environment.level3d, time) {
            self.add((&mut list, &mut joints), (models, shades), &piece);
        }
        // One by one: collected at once, a set first lists and sorts every copy.
        let mut shown = BTreeSet::new();
        for copy in &list {
            shown.insert(copy.model);
        }
        for (_, wood) in state.environment.level3d.woods() {
            if let Solid::Asset(asset) = wood.model().solid {
                shown.extend(self.order.position(asset.name.id()));
            }
        }
        self.spare.replace(self.list.show_posed(list, joints));
        shown
    }
}

impl Source {
    /// Give the figures the gaits and the cloths that the renderer holds.
    pub(super) fn lend_gaits(&self, viewers: &mut [impl AsMut<figures::Figures>]) {
        let Some(props) = &self.assets.props else {
            return;
        };
        props.list.visit_rigs(|index, gaits, garments, clips| {
            let Some(model) = self.assets.catalog.models.get(index) else {
                return;
            };
            if model.no_figure.is_none() {
                for viewer in &mut *viewers {
                    viewer.as_mut().take_gaits(model.id, gaits, garments, clips);
                }
            }
        });
    }

    /// Show the picture's models.
    pub(super) fn show_props(&self, source: SourceTick, alpha: f32) {
        if let (Some(props), Some(solids)) = (&self.assets.props, &self.solids) {
            let models = &self.assets.catalog.models;
            let made = (&models[..], self.assets.shades.surfaces.as_ref());
            let shown = props.show(
                made,
                solids,
                self.game.borrow_mut().published_view(),
                source,
                alpha,
            );
            if let Some(loading) = &self.assets.loading {
                loading.borrow_mut().shown(&shown);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, ModelAsset, Transform3d};

    const CART: ModelAsset = ModelAsset::new("cart", [0.0, 1.0, 0.0], [2.0, 2.0, 4.0]);

    fn cart() -> CatalogModel {
        CatalogModel::new("cart".into(), [0.0, 1.0, 0.0], [2.0, 2.0, 4.0], Vec::new())
    }

    fn shown(model: &Model) -> Shown<'_> {
        let pose = Transform3d::at(5, 0, 0).turned_y(crate::Angle::degrees(90));
        Shown {
            model,
            material: model.material,
            pose: Pose3d::sample(pose, None, 1.0, false, false),
            scale: [1.0; 3],
            played: None,
            figure: None,
            held: None,
            key: 0,
            life: 1,
            of_carrier: false,
            audience_mask: u8::MAX,
            stands: false,
        }
    }

    fn at(model: &Model, point: Vec3) -> Vec3 {
        transform(&shown(model), &cart(), CART).transform_point3(point)
    }

    #[test]
    fn missing_models_and_clips_are_reported_once_for_each_prepared_list() {
        let models = Models::from(vec![cart(), cart()]);
        let absent = ModelAsset::new("missing", [0.0; 3], [1.0; 3]);
        let run = ModelClip::new("cart", "Run", 0.8);
        let model = Model::new(CART);
        let mut shown = shown(&model);
        shown.played = Some(PlayedPose {
            to: (run, 0.0, true),
            from: None,
            blend: 1.0,
        });
        for _ in 0..2 {
            let props = Props::new(&models, Some(LINK)).unwrap();
            assert!(props.told.borrow().is_empty());
            let mut list = Vec::new();
            let mut joints = Vec::new();
            for _ in 0..2 {
                assert!(props.stands(&Model::new(absent), &models).is_none());
                props.add((&mut list, &mut joints), (&models, None), &shown);
            }
            assert_eq!(list.len(), 2);
            assert_eq!(
                *props.told.borrow(),
                BTreeSet::from([(absent.name.id(), 0), (CART.name.id(), run.clip.id),])
            );
        }
    }

    #[test]
    fn a_model_keeps_its_files_origin_or_stands_on_the_middle_of_its_foot() {
        let near = |got: Vec3, want: [f32; 3]| {
            assert!(got.distance(want.into()) < 1e-5, "{got} is not {want:?}");
        };
        let model = Model::new(CART);
        near(at(&model, Vec3::ZERO), [5.0, 0.0, 0.0]);
        near(at(&model, Vec3::X), [5.0, 0.0, -1.0]);
        let foot = Vec3::new(1.0, 1.0, 2.0);
        near(at(&model.clone().standing(), foot), [5.0, 0.0, 0.0]);
        let tall = model.clone().standing().height(3);
        near(at(&tall, foot), [5.0, 0.0, 0.0]);
        near(at(&tall, foot + Vec3::Y), [5.0, 3.0, 0.0]);
        near(at(&tall, foot + Vec3::Z), [8.0, 0.0, 0.0]);
        let wide = model.clone().size(6, 1, 4);
        near(at(&wide, Vec3::X), [5.0, 0.0, -3.0]);
        // The entity faces -x. A file that faces +z shows its back until it is turned, and its
        // collider turns with it.
        let front = Vec3::new(1.0, 1.0, 4.0);
        near(at(&model, front), [9.0, 1.0, -1.0]);
        let turned = model.turned_y(crate::Angle::degrees(180));
        near(at(&turned, front), [1.0, 1.0, 1.0]);
        near(at(&turned.clone().standing(), front), [3.0, 0.0, 0.0]);
        near(turned.centre().f32().into(), [-1.0, 1.5, -2.0]);
        assert_eq!(turned.collider().parts()[0].offset, turned.centre());
    }

    #[test]
    fn a_levels_file_models_are_shown_where_they_stand() -> crate::Result {
        use crate::prelude::*;
        const ROLL: ModelClip = ModelClip::new("cart", "Roll", 2.0);
        fn build(mut level: LevelMut3d<'_>) {
            level.place(Model::cuboid(1, 1, 1), vec3(9, 0, 0));
            level.place(Model::new(CART).playing(ROLL), vec3(1, 2, 3));
            level.add(
                Model::new(CART).material(Material::matte(Color::RED)),
                Transform3d::at(5, 0, 0).scaled(2),
                Layer::new("solid"),
            );
        }
        let game = Game::new("Yard")
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.on_enter(build);
            })
            .test()?;
        let level = &game.session.world().state().environment.level3d;
        let shown: Vec<_> = pieces(level, (30, 1.0, 60)).collect();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].pose.position, [1.0, 2.0, 3.0]);
        assert!(shown[0].played.is_some_and(|played| played.to.1 > 0.4));
        assert_eq!(shown[1].material, Material::matte(Color::RED));
        assert_eq!(shown[1].scale, [2.0; 3]);
        assert!(shown.iter().all(|piece| piece.key > u64::from(u32::MAX)));
        assert_ne!(shown[0].key, shown[1].key);
        Ok(())
    }

    #[test]
    fn a_tint_keeps_the_files_materials_and_a_material_paints_over_them() {
        assert_eq!(look(Model::new(CART).material), InstanceLook::Own([1.0; 3]));
        let InstanceLook::Painted { glow, .. } = look(Material::glowing(Color::WHITE)) else {
            panic!("painted");
        };
        assert_eq!(glow, [GLOW; 3]);
    }
}
