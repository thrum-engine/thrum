//! Authored lamps and their meaning in a level, a saved image and a frame.
use crate::{Angle, Color, Num};

/// The most lights one picture may hold unless the scene's [`Lighting2d::lights`] says otherwise.
const DEFAULT_LIGHTS: u32 = 256;

/// A light on an entity, at its transform: a look, like [`Sprite`](crate::Sprite). It lights
/// a lit scene round its entity, its brightness falling smoothly from its full colour inside
/// its inner radius to nothing at its radius. A cone points along its entity's turn.
///
/// It is world state: a rule lights it, moves it and puts it out, the same on every machine,
/// in saves and in the digest. A frame function dresses it for one picture through
/// `Shown<Light2d>`, for a flicker. In a scene that is not lit it draws nothing.
///
/// ```
/// use thrum::prelude::*;
/// let lamp = Light2d::point(Color::rgb(1.0, 0.8, 0.5), 4).inner(1).strength(1.5);
/// let beam = Light2d::cone(Color::WHITE, 12, Angle::degrees(30));
/// # let _ = (lamp, beam);
/// ```
#[derive(crate::Component)]
#[thrum_schema("thrum::Light2d", "frame::light")]
pub struct Light2d {
    pub(crate) color: Color,
    pub(crate) radius: Num,
    pub(crate) inner: Num,
    pub(crate) strength: Num,
    pub(crate) cone: Option<Angle>,
}

impl Light2d {
    /// A round light of a colour, reaching `radius` world units. A colour's channels may be
    /// above one for a light brighter than white.
    ///
    /// ```
    /// let _lamp = thrum::Light2d::point(thrum::Color::rgb(1.0, 0.8, 0.5), 4);
    /// ```
    pub fn point(color: Color, radius: impl Into<Num>) -> Self {
        Self {
            color,
            radius: radius.into(),
            inner: Num::ZERO,
            strength: Num::ONE,
            cone: None,
        }
    }

    /// A cone of light reaching `radius` world units, `angle` wide between its sides. It points
    /// along its entity's turn, or along a drawn light's [`LightDraw::turn`](crate::LightDraw::turn). Its sides are as
    /// soft as its end.
    ///
    /// ```
    /// use thrum::{Angle, Color, Light2d};
    /// let _beam = Light2d::cone(Color::WHITE, 12, Angle::degrees(30));
    /// ```
    pub fn cone(color: Color, radius: impl Into<Num>, angle: Angle) -> Self {
        Self {
            cone: Some(angle),
            ..Self::point(color, radius)
        }
    }

    /// Multiply the light's colour by a strength. One is the colour as given.
    ///
    /// ```
    /// let _bright = thrum::Light2d::point(thrum::Color::WHITE, 4).strength(2);
    /// ```
    #[must_use]
    pub fn strength(mut self, strength: impl Into<Num>) -> Self {
        self.strength = strength.into();
        self
    }

    /// Give the light its full colour out to this many world units, falling to nothing at its
    /// radius beyond.
    ///
    /// ```
    /// let _pool = thrum::Light2d::point(thrum::Color::WHITE, 4).inner(1.5);
    /// ```
    #[must_use]
    pub fn inner(mut self, radius: impl Into<Num>) -> Self {
        self.inner = radius.into();
        self
    }
}

/// That a 2D scene is lit, with the ambient colour it starts with: the light that falls
/// everywhere, so the whole picture, the background included, is darkened to it, and each
/// [`Light2d`] adds to it. White leaves every colour as authored.
///
/// A scene declares it with one line, `scene.lighting(Lighting2d::ambient(Color::NIGHT))`.
/// Through `Screen<Lighting2d>` a frame function sets this screen's `ambient` colour, for a
/// flash of lightning or a dawn. It lasts until set again, and is the scene's own when the
/// scene is entered again.
///
/// ```
/// use thrum::prelude::*;
/// fn night(scene: &mut Scene) {
///     scene.lighting(Lighting2d::ambient(Color::NIGHT));
/// }
/// fn lightning(mut lighting: Screen<Lighting2d>) {
///     lighting.ambient = Color::WHITE;
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting2d {
    /// The colour of the light that falls everywhere, scene-linear. Black is no light at all.
    ///
    /// ```
    /// let mut lighting = thrum::Lighting2d::ambient(thrum::Color::NIGHT);
    /// lighting.ambient = thrum::Color::GREY;
    /// ```
    pub ambient: Color,
    pub(crate) sharp: bool,
    pub(crate) lights: u32,
}

impl Default for Lighting2d {
    fn default() -> Self {
        Self::ambient(Color::WHITE)
    }
}

impl Lighting2d {
    /// A lit scene with this ambient colour.
    ///
    /// ```
    /// let _night = thrum::Lighting2d::ambient(thrum::Color::NIGHT);
    /// ```
    pub const fn ambient(color: Color) -> Self {
        Self {
            ambient: color,
            sharp: false,
            lights: DEFAULT_LIGHTS,
        }
    }

    /// Keep the scene's light at the picture's own resolution rather than half of it on each
    /// axis, for a cone whose edge must be as sharp as the pixels. It costs four times the
    /// light's pixels.
    ///
    /// ```
    /// let _sharp = thrum::Lighting2d::ambient(thrum::Color::NIGHT).sharp();
    /// ```
    #[must_use]
    pub const fn sharp(mut self) -> Self {
        self.sharp = true;
        self
    }

    /// How many lights in view one picture may hold, 256 unless set. A light past it is not drawn and
    /// is named in the screen's diagnostics.
    ///
    /// ```
    /// let _few = thrum::Lighting2d::ambient(thrum::Color::NIGHT).lights(16);
    /// ```
    #[must_use]
    pub const fn lights(mut self, count: u32) -> Self {
        self.lights = count;
        self
    }
}

/// How far from the middle of a cone its light is whole, as a share of its half angle.
const WHOLE_CONE: f32 = 0.6;

/// A lamp on an entity, at its `Transform3d`. It lights what is round it, or what is ahead of it
/// for a [`cone`](Self::cone), and fades to nothing at its reach.
///
/// Its brightness is in lumens, as on a bulb's box: a candle gives 12, a household bulb 800 and a
/// street lamp 5,000. On an entity that also shows a [`Model`](crate::Model), the light leaves the whole model, so
/// the model does not shade it.
///
/// It is world state: a rule lights it, moves it and puts it out, the same on every machine, and
/// saves keep it. A frame function dresses it for one picture through `Shown<Light3d>`, for a
/// flicker. A 2D scene has [`Light2d`] instead.
///
/// ```
/// use thrum::prelude::*;
/// const WARM: Color = Color::rgb(1.0, 0.75, 0.45);
/// fn street(mut entities: Entities) {
///     // A lamp head that glows and lights the street below it.
///     entities.spawn((
///         Transform3d::at(0, 4, 0),
///         Model::sphere(0.15).material(Material::glowing(WARM)),
///         Light3d::glow(12).lumens(3000),
///     ));
/// }
/// ```
#[derive(crate::Component)]
#[thrum_schema("thrum::Light3d", "frame::light3d")]
pub struct Light3d {
    /// `None` takes the colour of the entity's model.
    pub(crate) color: Option<Color>,
    /// How much light the lamp gives, in lumens. Zero is out.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn put_out(light: &mut Light3d) { light.lumens = num(0.0); }
    /// ```
    pub lumens: Num,
    /// How far the lamp reaches, in metres. The light is gone there.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn widen(light: &mut Light3d) { light.reach += num(1.0); }
    /// ```
    pub reach: Num,
    pub(crate) cone: Option<Angle>,
}

impl Light3d {
    /// The most lamps one picture shows unless the game's [`Look`](crate::Look) says otherwise.
    ///
    /// ```
    /// assert_eq!(thrum::Light3d::MOST, 64);
    /// ```
    pub const MOST: u32 = 64;

    /// A lamp of a level file: as bright towards what it lights as it is there, in candela, and in a
    /// cone of these half angles, if it is one.
    pub(crate) fn from_file(
        color: Color,
        candela: f32,
        reach: f32,
        cone: Option<[f32; 2]>,
    ) -> Self {
        let wide = cone.map(|[_, outer]| outer * 2.0);
        let angle = wide.map(|wide| Angle::degrees(crate::num(wide.to_degrees())));
        let lumens = candela * solid(wide.map(rim));
        Self::new(Some(color), crate::num(reach), angle).lumens(crate::num(lumens))
    }

    fn new(color: Option<Color>, reach: Num, cone: Option<Angle>) -> Self {
        Self {
            color,
            lumens: Num::ratio(800, 1),
            reach,
            cone,
        }
    }

    /// A lamp that shines all round, in a colour, as far as `reach` metres.
    ///
    /// ```
    /// let _bulb = thrum::Light3d::point(thrum::Color::rgb(1.0, 0.8, 0.5), 8);
    /// ```
    pub fn point(color: Color, reach: impl Into<Num>) -> Self {
        Self::new(Some(color), reach.into(), None)
    }

    /// A lamp that shines the way its entity faces, in a cone `angle` wide between its sides.
    /// Turn it with [`Transform3d::facing`](crate::Transform3d::facing). The same lumens in a narrower cone are brighter. An
    /// [`Angle`] counts less than a whole turn, so 360 degrees is no cone at all: for light all
    /// round use [`point`](Self::point).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _torch = Light3d::cone(Color::WHITE, 20, Angle::degrees(40));
    /// let _ceiling = (
    ///     Transform3d::at(0, 3, 0).facing(vec3(0, -1, 0)),
    ///     Light3d::cone(Color::WHITE, 6, Angle::degrees(100)),
    /// );
    /// ```
    pub fn cone(color: Color, reach: impl Into<Num>, angle: Angle) -> Self {
        Self::new(Some(color), reach.into(), Some(angle))
    }

    /// A lamp in the colour of the [`Model`](crate::Model) on the same entity. The two are one thing: a tint of
    /// the model colours the light, and dimming or hiding the light dims the model's glow too.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn ember(mut entities: Entities) {
    ///     let coal = Model::sphere(0.1).material(Material::glowing(Color::hex(0xff5a1f)));
    ///     entities.spawn((Transform3d::at(1, 0, 0), coal, Light3d::glow(3).lumens(60)));
    /// }
    /// ```
    pub fn glow(reach: impl Into<Num>) -> Self {
        Self::new(None, reach.into(), None)
    }

    /// Set how much light the lamp gives, in lumens. It is 800, a household bulb, unless set.
    ///
    /// ```
    /// let _candle = thrum::Light3d::point(thrum::Color::rgb(1.0, 0.6, 0.3), 3).lumens(12);
    /// ```
    #[must_use]
    pub fn lumens(mut self, lumens: impl Into<Num>) -> Self {
        self.lumens = lumens.into().max(Num::ZERO);
        self
    }
}

/// The half angles within which a cone as wide as `angle` is at its full strength, and lights.
pub(crate) fn rim(angle: f32) -> [f32; 2] {
    let outer = (angle / 2.0).clamp(0.02, std::f32::consts::PI);
    [outer * WHOLE_CONE, outer]
}

/// The light a cone holds, or a lamp that shines all round, as a solid angle at its full strength:
/// whole to its inner angle, then falling as the square of the cosine's share, whose integral over
/// the rim is a third of the rim's solid angle.
pub(crate) fn solid(cone: Option<[f32; 2]>) -> f32 {
    cone.map_or(2.0, |[inner, outer]| {
        let (inner, outer) = (inner.cos(), outer.cos());
        (1.0 - inner) + (inner - outer) / 3.0
    }) * std::f32::consts::TAU
}
