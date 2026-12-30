//! Surfaces made by rule: what lies on a shape, in what colours, at what size and how old.
mod shade;
use crate::{
    Angle, Color, Data, Num, ShaderAsset, ShaderInput, SpriteAsset,
    data::{DataReader, DataWriter, InvalidData},
};
pub(crate) use shade::Shade;
#[cfg(not(thrum_flat))]
mod soil;

/// How a surface takes light: its colour, how rough it is, whether it is a metal and how much it
/// glows.
///
/// A colour on its own is a matte material wherever one is asked for.
///
/// ```
/// use thrum::prelude::*;
/// let _wet_stone = Material::matte(Color::hex(0x55585c)).roughness(0.3);
/// ```
#[derive(Data, Copy)]
#[thrum_schema("thrum::Material", "frame::model")]
pub struct Material {
    pub(crate) color: Color,
    pub(crate) roughness: Num,
    pub(crate) metal: bool,
    pub(crate) glow: Num,
    pub(crate) cover: Cover,
}

impl Material {
    pub(crate) fn plain_ground() -> Self {
        Self::matte(Color::GREY)
    }

    /// A dull surface, such as cloth, soil or painted wood.
    ///
    /// ```
    /// let _clay = thrum::Material::matte(thrum::Color::hex(0xb5651d));
    /// ```
    pub fn matte(color: Color) -> Self {
        Self {
            color,
            roughness: Num::ratio(17, 20),
            metal: false,
            glow: Num::ZERO,
            cover: Cover::PLAIN,
        }
    }

    /// The materials in an asset's own file, their colours multiplied by this one. White leaves
    /// them as they are, which is how [`Model::new`](crate::Model::new) starts. Roughness and glow stay the file's.
    /// A built-in shape has no materials of its own, and is matte.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # const FLAG: ModelAsset = ModelAsset::new("flag", [0.0; 3], [1.0, 2.0, 0.1]);
    /// let _blue_flag = Model::new(FLAG).material(Material::own(Color::BLUE));
    /// ```
    pub fn own(color: Color) -> Self {
        Self {
            cover: Cover::OWN,
            ..Self::matte(color)
        }
    }

    /// A polished metal, which reflects the sky and the Sun in its own colour.
    ///
    /// ```
    /// let _coin = thrum::Material::metal(thrum::Color::GOLD);
    /// ```
    pub fn metal(color: Color) -> Self {
        Self {
            roughness: Num::ratio(1, 4),
            metal: true,
            ..Self::matte(color)
        }
    }

    /// A surface that shines with its own colour by day and by night. Give its entity a
    /// [`Light3d::glow`](crate::Light3d::glow) to light what is round it.
    ///
    /// ```
    /// let _lamp = thrum::Material::glowing(thrum::Color::hex(0xffd58a));
    /// ```
    pub fn glowing(color: Color) -> Self {
        Self::matte(color).glow(1)
    }

    /// Set how rough the surface is, from polished at 0 to chalk at 1.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _worn_steel = Material::metal(Color::GREY).roughness(0.6);
    /// ```
    #[must_use]
    pub fn roughness(mut self, roughness: impl Into<Num>) -> Self {
        self.roughness = roughness.into().max(Num::ZERO).min(Num::ONE);
        self
    }

    /// Set how strongly the surface shines with its own colour: 0 not at all, 1 as
    /// [`glowing`](Self::glowing) does, and more for a brighter one.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _embers = Material::matte(Color::hex(0x7a2410)).glow(0.3);
    /// ```
    #[must_use]
    pub fn glow(mut self, amount: impl Into<Num>) -> Self {
        self.glow = amount.into().max(Num::ZERO);
        self
    }

    pub(crate) fn tinted(mut self, tint: Color) -> Self {
        let change = |color: &mut Color| {
            for (channel, by) in color.0.iter_mut().zip(tint.0) {
                *channel *= by;
            }
        };
        change(&mut self.color);
        if let Some(laid) = self.cover.laid_mut() {
            change(&mut laid.second);
        }
        self
    }
}

impl From<Color> for Material {
    fn from(color: Color) -> Self {
        Self::matte(color)
    }
}

impl Material {
    /// Hand the surface to one of the game's own shader files, whose `shade_surface` gets this material at
    /// each point and gives back what the scene lights: its colour, relief, roughness, metal and glow, and
    /// whether the point is there at all. It works on every shape, on models from files and on the ground.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art { pub const LAVA: thrum::ShaderAsset = thrum::ShaderAsset::new("lava"); }
    /// let _pool = Model::cuboid(6, 0.2, 6).material(Material::stone(Color::GREY).shaded(art::LAVA));
    /// ```
    #[must_use]
    pub fn shaded(mut self, shader: ShaderAsset) -> Self {
        self.cover.shade = Some(Shade::new(shader.0).over(self.cover.shade));
        self
    }

    /// Give one `f32` field of a surface shader's `Inputs` a value for the things of this material alone, up
    /// to four of them. What it does not name has the value of `Screen<ShaderInputs>`, which every thing
    /// shares. A material that wears another shader wears the field's from here on.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art {
    /// #     pub const DISSOLVE: thrum::ShaderAsset = thrum::ShaderAsset::new("dissolve");
    /// #     pub mod dissolve { pub const GONE: thrum::ShaderInput<f32> = thrum::__derive::shader_input("dissolve", "gone"); }
    /// # }
    /// let _half_gone = Material::brick(Color::RED).shaded(art::DISSOLVE).with(art::dissolve::GONE, 0.5);
    /// ```
    #[must_use]
    pub fn with(mut self, input: ShaderInput<f32>, value: impl Into<Num>) -> Self {
        self.cover.shade = Some(Shade::of(input, value.into()).over(self.cover.shade));
        self
    }
}

/// What is laid on a shape. The numbers are in saves.
#[derive(Data, Copy, Eq)]
#[thrum_schema("thrum::__internal::model::Pattern", "frame::model::surface")]
pub(crate) enum Pattern {
    /// Nothing: one material, which only the years change.
    Coat,
    Stripes,
    Checks,
    Paper,
    Wood,
    Planks,
    Tiles,
    Brick,
    Stone,
    Plaster,
    Cloth,
    Rust,
    /// The pictures of a soil, over and over.
    Soil,
    /// A picture of the game's own, once in the middle of each side.
    Hung,
    /// The same, over and over.
    Papered,
}

/// What a [`Material`] lays on its shape. Its first colour is the material's.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::model::Laid", "frame::model::surface")]
pub(crate) struct Laid {
    pub(crate) pattern: Pattern,
    /// The identity of the picture, or zeros.
    picture: [u32; 4],
    pub(crate) second: Color,
    pub(crate) size: Num,
    pub(crate) turn: Angle,
    pub(crate) age: Num,
}

impl Laid {
    /// The identity in the asset catalog of the picture that it shows.
    pub(crate) fn picture(&self) -> u128 {
        (0..4).fold(0, |id, part| {
            id | u128::from(self.picture[part]) << (32 * part)
        })
    }
}

/// What a model shows on its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Under {
    /// One material all over.
    Plain,
    /// An asset's own materials, with the colour multiplied over theirs.
    Own,
    Laid(Laid),
    View {
        name: crate::ViewName,
        window: bool,
    },
}

/// What covers a model, and the game's own shader over that, if it wears one.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Cover {
    pub(crate) under: Under,
    pub(crate) shade: Option<Shade>,
}

impl std::fmt::Debug for Cover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.under.fmt(f)?;
        self.shade
            .map_or(Ok(()), |shade| write!(f, " under {shade:?}"))
    }
}

impl Cover {
    pub(crate) const PLAIN: Self = Self {
        under: Under::Plain,
        shade: None,
    };
    pub(crate) const OWN: Self = Self {
        under: Under::Own,
        shade: None,
    };

    pub(crate) const fn laid(&self) -> Option<&Laid> {
        match &self.under {
            Under::Laid(laid) => Some(laid),
            _ => None,
        }
    }

    pub(crate) const fn laid_mut(&mut self) -> Option<&mut Laid> {
        match &mut self.under {
            Under::Laid(laid) => Some(laid),
            _ => None,
        }
    }
}

/// How much is added to the first byte of what is under a shader.
const SHADED: u8 = 3;
const _: () = assert!(crate::ViewName::MAX_ENCODED_BYTES < Laid::MAX_ENCODED_BYTES);

/// The first byte is the one that said, before there were surfaces, whether a material was an asset's
/// own. One with a shader starts with another byte, so that every other material is kept as it was.
impl Data for Cover {
    const __SURFACE_STORAGE: usize = size_of::<Self>() - size_of::<Under>();
    const SCHEMA: &'static str = "thrum::__internal::model::Cover";
    const FORMER_SCHEMA: &'static str = "thrum::Cover";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;
    const __INPUT_BYTES: usize = 1 + Laid::MAX_ENCODED_BYTES;
    const MAX_ENCODED_BYTES: usize = Self::__INPUT_BYTES + Shade::MAX_ENCODED_BYTES;

    fn same_encoding(&self, other: &Self) -> bool {
        let under = match (&self.under, &other.under) {
            (Under::Laid(a), Under::Laid(b)) => a.same_encoding(b),
            (a, b) => a == b,
        };
        let shade = match (&self.shade, &other.shade) {
            (Some(a), Some(b)) => a.same_encoding(b),
            (a, b) => a.is_none() && b.is_none(),
        };
        under && shade
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        // Bytes 0 through 5 are the historical combinations. A camera
        // surface has a separate tag, followed by its channel name.
        let shaded = u8::from(self.shade.is_some());
        match &self.under {
            Under::Plain => (shaded * SHADED).write(writer),
            Under::Own => (1 + shaded * SHADED).write(writer),
            Under::Laid(laid) => {
                (2 + shaded * SHADED).write(writer);
                laid.write(writer);
            }
            Under::View { name, window } => {
                (2 * SHADED + shaded).write(writer);
                name.write(writer);
                window.write(writer);
            }
        }
        if let Some(shade) = &self.shade {
            shade.write(writer);
        }
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        let first = u8::read(reader)?;
        if first == 2 * SHADED || first == 2 * SHADED + 1 {
            let under = Under::View {
                name: crate::ViewName::read(reader)?,
                window: bool::read(reader)?,
            };
            let shade = if first == 2 * SHADED + 1 {
                Some(Shade::read(reader)?)
            } else {
                None
            };
            return Ok(Self { under, shade });
        }
        let under = match first % SHADED {
            0 => Under::Plain,
            1 => Under::Own,
            _ => Under::Laid(Laid::read(reader)?),
        };
        let shade = match first / SHADED {
            0 => None,
            1 => Some(Shade::read(reader)?),
            _ => return Err(InvalidData),
        };
        Ok(Self { under, shade })
    }
}

fn darker(color: Color, by: Num) -> Color {
    let [r, g, b, a] = color.0;
    Color([r * by, g * by, b * by, a])
}

/// Surfaces that need no picture. Each lies on any shape and on any piece of a level at its true size in
/// metres, goes on from one piece of a level to the next, and has a relief that takes the light.
impl Material {
    fn lay(self, pattern: Pattern, second: Color, size: Num) -> Self {
        let laid = Laid {
            pattern,
            picture: [0; 4],
            second,
            size,
            turn: Angle::ZERO,
            age: Num::ZERO,
        };
        let cover = Cover {
            under: Under::Laid(laid),
            ..self.cover
        };
        Self { cover, ..self }
    }

    /// Upright stripes of two colours, a tenth of a metre wide each.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _wall = Model::cuboid(6, 3, 0.2)
    ///     .material(Material::stripes(Color::hex(0x6d7f6a), Color::hex(0x87967f)));
    /// ```
    pub fn stripes(first: Color, second: Color) -> Self {
        Self::matte(first).lay(Pattern::Stripes, second, Num::ratio(1, 10))
    }

    /// Smooth squares of two colours, 0.4 m wide each, as a stone floor has.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _hall = Model::cuboid(6, 0.1, 6).material(Material::checks(Color::WHITE, Color::hex(0x22201f)));
    /// ```
    pub fn checks(first: Color, second: Color) -> Self {
        let polished = Self::matte(first).roughness(Num::ratio(3, 10));
        polished.lay(Pattern::Checks, second, Num::ratio(2, 5))
    }

    /// Wallpaper with a figure of flowers in the second colour, which comes again every 0.4 m.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _wall = Model::cuboid(6, 3, 0.2)
    ///     .material(Material::paper(Color::hex(0x5c2f33), Color::hex(0x9a7550)));
    /// ```
    pub fn paper(first: Color, second: Color) -> Self {
        Self::matte(first).lay(Pattern::Paper, second, Num::ratio(2, 5))
    }

    /// One piece of wood, its grain along its longest side: a table's top, a post or a door.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _leg = Model::cuboid(0.08, 0.7, 0.08).material(Material::wood(Color::hex(0x7a5233)));
    /// ```
    pub fn wood(color: Color) -> Self {
        let waxed = Self::matte(color).roughness(Num::ratio(3, 5));
        waxed.lay(Pattern::Wood, darker(color, Num::ratio(3, 10)), Num::ONE)
    }

    /// Boards of many lengths and tones, side by side and 0.14 m wide.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let floor = Material::planks(Color::hex(0x7a5233)).aged(0.4);
    /// let _upright = floor.turned(Angle::degrees(90));
    /// ```
    pub fn planks(color: Color) -> Self {
        let waxed = Self::matte(color).roughness(Num::ratio(11, 20));
        let gap = darker(color, Num::ratio(1, 10));
        waxed.lay(Pattern::Planks, gap, Num::ratio(7, 50))
    }

    /// Glazed square tiles of 0.15 m, with joints of the second colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _bath = Material::tiles(Color::hex(0xdfe6e2)).and(Color::hex(0x7d8480)).sized(0.1);
    /// ```
    pub fn tiles(color: Color) -> Self {
        let glazed = Self::matte(color).roughness(Num::ratio(9, 50));
        glazed.lay(Pattern::Tiles, Color::hex(0x8f_89_7e), Num::ratio(3, 20))
    }

    /// Bricks 0.22 m long, in mortar of the second colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _cellar = Material::brick(Color::hex(0x8a4634)).aged(0.6);
    /// ```
    pub fn brick(color: Color) -> Self {
        let mortar = Color::hex(0xa3_9a_8c);
        Self::matte(color).lay(Pattern::Brick, mortar, Num::ratio(11, 50))
    }

    /// Hewn stones of many sizes, about half a metre long, in mortar of the second colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _tower = Material::stone(Color::hex(0x8c877c)).sized(0.7);
    /// ```
    pub fn stone(color: Color) -> Self {
        let mortar = darker(color, Num::ratio(1, 2));
        Self::matte(color).lay(Pattern::Stone, mortar, Num::ratio(1, 2))
    }

    /// Plaster as a trowel left it. As it ages it cracks and comes away from bricks of the
    /// second colour.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _ceiling = Material::plaster(Color::hex(0xd8cfbf)).aged(0.5);
    /// ```
    pub fn plaster(color: Color) -> Self {
        let under = Color::hex(0x8a_5a_48);
        Self::matte(color).lay(Pattern::Plaster, under, Num::ratio(8, 5))
    }

    /// Woven cloth. With a second colour it is checked, in squares of 0.05 m.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _sack = Material::cloth(Color::hex(0x9c8560));
    /// let _tablecloth = Material::cloth(Color::RED).and(Color::WHITE);
    /// ```
    pub fn cloth(color: Color) -> Self {
        let dull = Self::matte(color).roughness(Num::ratio(19, 20));
        dull.lay(Pattern::Cloth, color, Num::ratio(1, 20))
    }

    /// Metal that half rusted away: less of it with a smaller [`aged`](Self::aged), more with a larger. The
    /// second colour is the rust's.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _pipe = Material::rust(Color::GREY).aged(0.3);
    /// ```
    pub fn rust(metal: Color) -> Self {
        let rust = Color::hex(0x74_42_28);
        let bare = Self::metal(metal).roughness(Num::ratio(2, 5));
        bare.lay(Pattern::Rust, rust, Num::ONE)
            .aged(Num::ratio(1, 2))
    }

    /// A picture of the game's own, one metre wide in the middle of each side of the shape and as high as
    /// its file has it: a poster, a painting, a sign. [`sized`](Self::sized) sets its width, and
    /// [`repeated`](Self::repeated) lays it over and over instead. What it does not cover is of the second
    /// colour, and so is what its file leaves clear.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art { pub const PORTRAIT: thrum::SpriteAsset = thrum::SpriteAsset::new("portrait"); }
    /// let _portrait = Model::cuboid(0.6, 0.8, 0.03).material(Material::picture(art::PORTRAIT).sized(0.6));
    /// ```
    pub fn picture(picture: SpriteAsset) -> Self {
        let paper = Self::matte(Color::WHITE).roughness(Num::ratio(7, 10));
        paper
            .lay(Pattern::Hung, Color::hex(0xd8_d2_c6), Num::ONE)
            .showing(picture.id)
    }

    fn showing(mut self, id: u128) -> Self {
        if let Some(laid) = self.cover.laid_mut() {
            laid.picture = std::array::from_fn(|part| {
                u32::try_from(id >> (32 * part) & u128::from(u32::MAX)).unwrap_or(0)
            });
        }
        self
    }

    /// Lay a [`picture`](Self::picture) over and over, as a paper that the game brings.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art { pub const VINES: thrum::SpriteAsset = thrum::SpriteAsset::new("vines"); }
    /// let _wall = Material::picture(art::VINES).sized(0.5).repeated();
    /// ```
    #[must_use]
    pub fn repeated(self) -> Self {
        self.change(|laid| {
            if laid.pattern == Pattern::Hung {
                laid.pattern = Pattern::Papered;
            }
        })
    }

    fn change(mut self, change: impl FnOnce(&mut Laid)) -> Self {
        if let Some(laid) = self.cover.laid_mut() {
            change(laid);
        }
        self
    }

    /// Set a surface's second colour: the joints of tiles, the mortar of bricks and stones, what is under
    /// plaster, or the other threads of cloth.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _white_joints = Material::brick(Color::hex(0x3a3634)).and(Color::hex(0xd6d0c4));
    /// ```
    #[must_use]
    pub fn and(self, second: Color) -> Self {
        self.change(|laid| laid.second = second)
    }

    /// Set the size of a surface's pieces in metres: how wide a stripe, a board, a tile or a picture is, how
    /// long a brick or a stone, and how far it is until a paper, plaster or a soil comes again.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _small_tiles = Material::tiles(Color::WHITE).sized(0.05);
    /// ```
    #[must_use]
    pub fn sized(self, metres: impl Into<Num>) -> Self {
        let metres = metres.into();
        self.change(|laid| laid.size = metres.max(Num::ratio(1, 1000)))
    }

    /// Set how old a surface is, from new at 0 to worn out at 1. It gets stained and scratched, its edges
    /// wear first, its joints open, plaster cracks and metal rusts. A plain material ages too.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _old_door = Material::matte(Color::hex(0x35503f)).aged(0.7);
    /// ```
    #[must_use]
    pub fn aged(self, share: impl Into<Num>) -> Self {
        let share = share.into().max(Num::ZERO).min(Num::ONE);
        let laid = match self.cover.under {
            Under::Plain if self.metal => {
                let cover = Cover {
                    under: Self::rust(self.color).cover.under,
                    ..self.cover
                };
                Self { cover, ..self }
            }
            Under::Plain => self.lay(Pattern::Coat, self.color, Num::ONE),
            Under::Own | Under::Laid(_) | Under::View { .. } => self,
        };
        laid.change(|laid| laid.age = share)
    }

    /// Turn a surface on its shape, to the left for a positive angle. Boards lie level until then.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _upright_boards = Material::planks(Color::hex(0x6b4a2f)).turned(Angle::degrees(90));
    /// ```
    #[must_use]
    pub fn turned(self, angle: Angle) -> Self {
        self.change(|laid| laid.turn = angle)
    }
}

impl Material {
    /// Show the finished picture from a named camera. Adjust its brightness with [`Self::glow`].
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _glass = Material::monitor(ViewName::new("gate")).glow(0.4);
    /// ```
    #[must_use]
    pub fn monitor(name: crate::ViewName) -> Self {
        let mut material = Self::glowing(Color::WHITE).glow(1);
        material.cover.under = Under::View {
            name,
            window: false,
        };
        material
    }

    /// Show the light through a scope or mirror in the viewer's exposure.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _mirror = Material::window_onto(ViewName::new("rear"));
    /// ```
    #[must_use]
    pub fn window_onto(name: crate::ViewName) -> Self {
        let mut material = Self::monitor(name);
        material.cover.under = Under::View { name, window: true };
        material
    }
}
