//! Model construction, collision and the bounded display copies of shaped meshes.
use super::{Asked, Form, Made};
#[cfg(not(thrum_flat))]
use crate::Collider3d;
use crate::{
    Angle, Num, Vec2, Vec3,
    definition::model::{Model, Solid},
    num, vec3,
};

fn points<P: Into<Vec3>>(points: impl IntoIterator<Item = P>) -> Vec<Vec3> {
    points.into_iter().map(Into::into).collect()
}

/// Shapes made from a few numbers. Make one where a scene begins and share its immutable recipe.
impl Model {
    fn of(asked: Asked) -> Self {
        let made = asked.keep();
        let size = made.0.size();
        Self::solid(Solid::Made(made), size)
    }

    /// A ring that lies flat, by its radius to the outside and the thickness of its bar.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _handle = Model::ring(0.06, 0.01).lying();
    /// ```
    pub fn ring(radius: impl Into<Num>, thickness: impl Into<Num>) -> Self {
        let bar = (thickness.into() / 2).max(0);
        let middle = (radius.into() - bar).max(bar);
        Self::of(Asked::new(Form::Ring, Vec::new(), vec3(middle, bar, 0)))
    }

    /// A shape turned on a lathe: points of its outline from the foot to the top, each as how far out from
    /// the middle it is and how high. A smooth one curves through them.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _cup = Model::lathe([[0.03, 0.0], [0.04, 0.09]]).hollow(0.004);
    /// let _vase = Model::lathe([[0.05, 0.0], [0.1, 0.12], [0.03, 0.25], [0.05, 0.3]]).smooth().hollow(0.006);
    /// ```
    pub fn lathe<P: Into<Vec2>>(outline: impl IntoIterator<Item = P>) -> Self {
        let outline = outline.into_iter().map(Into::into);
        let mut outline: Vec<_> = outline.map(|at: Vec2| vec3(at.x.max(0), at.y, 0)).collect();
        // A list that begins at the top is the same shape.
        if let [first, .., last] = outline[..]
            && first.y > last.y
        {
            outline.reverse();
        }
        Self::of(Asked::new(Form::Turned, outline, Vec3::ZERO))
    }

    /// A round bar through some points, bent at each: a pipe, a rail or a rope. The points are counted from
    /// the entity.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _pipe = Model::pipe([[0, 0, 0], [0, 2, 0], [3, 2, 0]], 0.05).material(Material::rust(Color::GREY));
    /// let _rope = Model::pipe([[-1.0, 2.0, 0.0], [0.0, 1.6, 0.0], [1.0, 2.0, 0.0]], 0.02).smooth();
    /// ```
    pub fn pipe<P: Into<Vec3>>(along: impl IntoIterator<Item = P>, radius: impl Into<Num>) -> Self {
        let radius = radius.into();
        Self::of(Asked::new(Form::Pipe, points(along), vec3(radius, 0, 0)))
    }

    /// A strip that curves through some points, by its width and thickness: a rag, a banner, a rug or a
    /// strap. The points are counted from the entity, and its width is level.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let over_a_rail = [[0.0, -0.3, 0.05], [0.0, 0.0, 0.03], [0.0, 0.0, -0.03], [0.0, -0.4, -0.06]];
    /// let _rag = Model::band(over_a_rail, 0.3, 0.004).material(Material::cloth(Color::hex(0x9c8560)));
    /// ```
    pub fn band<P: Into<Vec3>>(
        along: impl IntoIterator<Item = P>,
        width: impl Into<Num>,
        thickness: impl Into<Num>,
    ) -> Self {
        let size = vec3(width, thickness, 0);
        Self::of(Asked {
            smooth: true,
            ..Asked::new(Form::Band, points(along), size)
        })
    }

    /// A block by its width, height and depth with a round-headed way through it, which leaves `side` metres
    /// of it on either side and overhead.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _gate = Model::arch(3, 3, 0.5, 0.6).standing().material(Material::stone(Color::GREY));
    /// ```
    pub fn arch(
        width: impl Into<Num>,
        height: impl Into<Num>,
        depth: impl Into<Num>,
        side: impl Into<Num>,
    ) -> Self {
        let size = vec3(width, height, depth);
        // Some way through is left, and something over it.
        let most = (size.x / 2).min(size.y) * num(0.98);
        Self::of(Asked {
            more: side.into().min(most),
            ..Asked::new(Form::Arch, Vec::new(), size)
        })
    }

    /// Steps that climb toward ahead, solid down to the ground, by their whole width, height and depth and
    /// how many there are.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _stoop = Model::stairs(1.2, 0.6, 0.9, 3).standing().material(Material::stone(Color::GREY));
    /// ```
    pub fn stairs(
        width: impl Into<Num>,
        height: impl Into<Num>,
        depth: impl Into<Num>,
        steps: u32,
    ) -> Self {
        Self::of(Asked {
            more: Num::from(i32::try_from(steps.clamp(1, 256)).unwrap_or(1)),
            ..Asked::new(Form::Stairs, Vec::new(), vec3(width, height, depth))
        })
    }

    /// The capsule of this one's size in one piece, for a surface that goes on over all of it.
    pub(crate) fn whole_capsule(self) -> Self {
        let Vec3 { x, y, .. } = self.size;
        let made = Asked::new(Form::Capsule, Vec::new(), vec3(x / 2, y, 0)).keep();
        Self {
            solid: Solid::Made(made),
            ..self
        }
    }

    /// This shape with its faces cut into small ones, so that a shader which moves its points bends it.
    pub(crate) fn in_pieces(self) -> Self {
        let round = matches!(self.solid, Solid::Sphere | Solid::Capsule);
        let size = self.size;
        let made = if round { self.whole_capsule() } else { self };
        Self {
            // It stays as large as it is.
            size,
            ..made.shaped(|asked| asked.fine = true)
        }
    }

    /// Change what a shape is made from. A box, a cylinder and a cone become made shapes for it.
    fn shaped(self, change: impl FnOnce(&mut Asked)) -> Self {
        let Vec3 { x, y, z } = self.size;
        let mut asked = match self.solid {
            Solid::Made(ref made) => made.0.asked.clone(),
            Solid::Cuboid => Asked::new(Form::Block, Vec::new(), self.size),
            Solid::Cylinder | Solid::Cone => {
                let top = if matches!(self.solid, Solid::Cone) {
                    Num::ZERO
                } else {
                    x / 2
                };
                let outline = vec![vec3(x / 2, 0, 0), vec3(top, y, 0)];
                Asked::new(Form::Turned, outline, Vec3::ZERO)
            }
            Solid::Sphere | Solid::Capsule | Solid::Asset(_) => return self,
        };
        // A size that was set stays set.
        let stretched = match self.solid {
            Solid::Made(ref made) => made.0.size() != self.size,
            Solid::Cuboid => false,
            _ => x != z,
        };
        let flat = matches!(asked.form, Form::Pipe | Form::Band);
        change(&mut asked);
        let made = asked.keep();
        Self {
            size: if stretched && !flat {
                self.size
            } else {
                made.0.size()
            },
            solid: Solid::Made(made),
            ..self
        }
    }

    /// Narrow a shape toward its top, which is this share of its foot: 0.8 for a bucket upside down, 0 for a
    /// pyramid from a box, and more than 1 for a lampshade upside down. The collider of a ring, a pipe, a
    /// band, an arch or stairs stays as wide as before.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _pyramid = Model::cuboid(4, 3, 4).tapered(0);
    /// let _post = Model::cylinder(0.1, 1).tapered(0.7);
    /// ```
    #[must_use]
    pub fn tapered(self, top: impl Into<Num>) -> Self {
        let top = top.into();
        self.shaped(|asked| asked.top = top)
    }

    /// Round the edges of a box, a cylinder, a cone or a turned shape by a radius in metres. An edge that
    /// is a little round catches the light, as real ones do.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _soap = Model::cuboid(0.09, 0.03, 0.06).rounded(0.012);
    /// ```
    #[must_use]
    pub fn rounded(self, radius: impl Into<Num>) -> Self {
        let radius = radius.into();
        self.shaped(|asked| asked.round = radius)
    }

    /// Make a box, a cylinder or a turned shape hollow and open at the top, with walls and a floor this
    /// thick: a cup, a crate, a bath.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _bucket = Model::cylinder(0.12, 0.25).tapered(1.3).hollow(0.004);
    /// ```
    #[must_use]
    pub fn hollow(self, wall: impl Into<Num>) -> Self {
        let wall = wall.into();
        self.shaped(|asked| asked.wall = wall)
    }

    /// Curve a turned shape or a pipe through its points, where it had an edge or a bend at each.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _cable = Model::pipe([[0.0, 1.0, 0.0], [0.5, 0.0, 0.0], [1.0, 0.1, 0.4]], 0.01).smooth();
    /// ```
    #[must_use]
    pub fn smooth(self) -> Self {
        self.shaped(|asked| asked.smooth = true)
    }

    /// Lay the shape down, its top toward ahead. [`turned_y`](Self::turned_y) points it elsewhere, and
    /// [`standing`](Self::standing) lets it lie on the ground.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _log = Model::cylinder(0.2, 3).lying().standing().turned_y(Angle::degrees(30));
    /// ```
    #[must_use]
    pub fn lying(self) -> Self {
        self.leaning(Angle::degrees(90))
    }

    /// Lean the shape from upright, its top toward ahead. [`turned_y`](Self::turned_y) makes it lean another
    /// way.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _ladder = Model::cuboid(0.4, 3, 0.05).leaning(Angle::degrees(15)).standing();
    /// ```
    #[must_use]
    pub fn leaning(mut self, angle: Angle) -> Self {
        self.stance.tip = angle;
        self
    }

    /// How far a made shape is stretched from its own size on each axis.
    pub(crate) fn drawn_out(&self, made: &Made) -> Vec3 {
        let by = |size: Num, own: Num| if own > 0 { size / own } else { Num::ONE };
        let own = made.0.size();
        vec3(
            by(self.size.x, own.x),
            by(self.size.y, own.y),
            by(self.size.z, own.z),
        )
    }

    /// How far the shape reaches down from its middle, however it leans.
    pub(crate) fn reaches_down(&self) -> Num {
        if self.stance.tip == Angle::ZERO {
            return self.size.y / 2;
        }
        let half = self.size / 2;
        // Down, on the shape's own axes.
        let down = self.facing().inverse().rotate(-Vec3::UP);
        let round =
            |radius: Vec3| vec3(down.x * radius.x, down.y * radius.y, down.z * radius.z).length();
        match self.solid {
            Solid::Sphere => round(half),
            Solid::Capsule => {
                round(vec3(half.x, half.x, half.z)) + down.y.abs() * (half.y - half.x).max(0)
            }
            Solid::Cylinder => round(vec3(half.x, 0, half.z)) + down.y.abs() * half.y,
            Solid::Cone => (down.y * half.y).max(round(vec3(half.x, 0, half.z)) - down.y * half.y),
            Solid::Made(ref made) => made.0.support(down, self.drawn_out(made)),
            Solid::Cuboid | Solid::Asset(_) => {
                down.x.abs() * half.x + down.y.abs() * half.y + down.z.abs() * half.z
            }
        }
    }

    /// Where the middle of a shape that is not standing is from its transform, on its own axes.
    pub(crate) fn off_centre(&self) -> Vec3 {
        let Solid::Made(ref made) = self.solid else {
            return Vec3::ZERO;
        };
        if !made.0.has_origin() {
            return Vec3::ZERO;
        }
        let (middle, by) = (made.0.middle(), self.drawn_out(made));
        vec3(middle.x * by.x, middle.y * by.y, middle.z * by.z)
    }

    /// The collider of a made shape about its middle.
    #[cfg(not(thrum_flat))]
    pub(in crate::definition::model) fn made_collider(&self, made: &Made) -> Collider3d {
        let parts = made.0.colliders(self.drawn_out(made));
        Collider3d::compound(&parts)
    }
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
/// Only geometry contributes. Different colours and rotations share a cut.
#[derive(PartialEq, Eq, Hash)]
struct Cut {
    fine: bool,
    kind: std::mem::Discriminant<Solid>,
    size: [u32; 3],
    recipe: Option<u128>,
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(crate) struct SurfaceCuts {
    limit: usize,
    entries: std::cell::RefCell<std::collections::HashMap<Cut, Solid>>,
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl SurfaceCuts {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            entries: std::cell::RefCell::default(),
        }
    }

    pub(crate) fn clear(&self) {
        self.entries.borrow_mut().clear();
    }

    /// A covered capsule is seamless. A moving shader also needs
    /// interior vertices. Keep these cuts with this scene's mesh budget.
    pub(crate) fn whole(&self, model: &Model, moving: &[u32]) -> Model {
        let cover = &model.material.cover;
        let fine = cover
            .shade
            .is_some_and(|shade| moving.contains(&shade.shader));
        let seamless =
            model.solid == Solid::Capsule && (cover.laid().is_some() || cover.shade.is_some());
        if (!fine && !seamless) || matches!(model.solid, Solid::Asset(_)) {
            return model.clone();
        }
        let key = Cut {
            fine,
            kind: std::mem::discriminant(&model.solid),
            size: model.size.f32().map(f32::to_bits),
            recipe: match &model.solid {
                Solid::Made(made) => Some(made.0.id()),
                _ => None,
            },
        };
        let mut held = self.entries.borrow_mut();
        if let Some(solid) = held.get(&key) {
            let mut shown = model.clone();
            shown.solid = solid.clone();
            return shown;
        }
        let shown = if fine {
            model.clone().in_pieces()
        } else {
            model.clone().whole_capsule()
        };
        if held.len() == self.limit {
            held.clear();
        }
        held.insert(key, shown.solid.clone());
        shown
    }
}
