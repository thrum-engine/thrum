//! Asset identities and authored sprite and colour data. These values can
//! be decoded or validated without a viewer or a frame callback.
use crate::{
    Data, Num, Vec2,
    data::{DataReader, DataWriter, InvalidData, schema_id},
};

/// The printing, equality and encoding of a named asset, which is its identity.
macro_rules! named {
    ($kind:ident) => {
        impl std::fmt::Debug for $kind {
            fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                if let Some(label) = self.label {
                    output.write_str(label)
                } else {
                    write!(output, "{:032x}", { self.id })
                }
            }
        }

        impl PartialEq for $kind {
            fn eq(&self, other: &Self) -> bool {
                let (id, other) = (self.id, other.id);
                id == other
            }
        }

        impl Data for $kind {
            const SCHEMA: &'static str = concat!("thrum::", stringify!($kind));
            const MAX_ENCODED_BYTES: usize = 16;

            fn same_encoding(&self, other: &Self) -> bool {
                self == other
            }

            fn write(&self, writer: &mut DataWriter<'_, '_>) {
                { self.id }.write(writer);
            }

            #[cfg(feature = "dev")]
            fn dev_read(&self) -> crate::ids::FieldValue {
                // Both authored and decoded handles have the same stable identity.
                format!("0x{:032x}", { self.id }).into()
            }

            #[cfg(feature = "dev")]
            fn dev_decode(
                value: &crate::ids::FieldValue,
                _: &mut crate::ids::layer::EditNames<'_>,
            ) -> crate::Result<Self> {
                let name = value
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| {
                        crate::Error::invalid(
                            Self::SCHEMA,
                            "expected an asset name or hex identity",
                        )
                    })?;
                let id = if let Some(hex) = name.strip_prefix("0x") {
                    u128::from_str_radix(hex, 16).map_err(|_| {
                        crate::Error::invalid(Self::SCHEMA, "invalid asset identity")
                    })?
                } else {
                    schema_id(name, &[])
                };
                Ok(Self { id, label: None })
            }

            fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
                let id = u128::read(reader)?;
                Ok(Self {
                    id,
                    label: reader.asset_name(id),
                })
            }
        }
    };
}
pub(crate) use named;

impl Data for crate::ids::model::Name {
    const SCHEMA: &'static str = "thrum::Name";
    const MAX_ENCODED_BYTES: usize = 16;
    fn same_encoding(&self, other: &Self) -> bool {
        self == other
    }
    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.id().write(writer);
    }
    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        let id = u128::read(reader)?;
        Ok(Self::resolved(
            id,
            reader.asset_name(id),
            #[cfg(not(thrum_flat))]
            reader
                .content()
                .and_then(|catalog| catalog.scenery().source(id)),
        ))
    }
    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        format!("0x{:032x}", self.id()).into()
    }
    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result<Self> {
        let name = SpriteAsset::dev_decode(value, content)?;
        Ok(Self::resolved(name.id, name.label, None))
    }
}

macro_rules! assets {
    ($($kind:ident, $meaning:literal);+ $(;)?) => {$(
        #[doc = $meaning]
        #[doc = concat!("```\nlet _asset = thrum::", stringify!($kind), "::new(\"hero/idle\");\n```")]
        #[derive(Clone, Copy)]
        pub struct $kind {
            pub(crate) id: u128,
            pub(crate) label: Option<&'static str>,
        }

        impl $kind {
            /// Name a product of this kind in the asset catalog.
            #[doc = concat!("```\nconst ITEM: thrum::", stringify!($kind), " = thrum::", stringify!($kind), "::new(\"hero/idle\");\n```")]
            pub const fn new(name: &'static str) -> Self {
                Self { id: schema_id(name, &[]), label: Some(name) }
            }
        }

        named!($kind);
    )+};
}

assets!(
    SpriteAsset, "One named frame of a cooked sheet.";
    ClipAsset, "One named animation of a cooked sheet.";
    TileAsset, "One tile of a cooked tile sheet.";
    TilesAsset, "The name of a cooked tile sheet.";
    EffectAsset, "One screen effect.";
    SoundAsset, "One cooked sound.";
);

impl From<TilesAsset> for String {
    fn from(asset: TilesAsset) -> Self {
        asset.label.unwrap_or("").into()
    }
}

impl From<TileAsset> for String {
    fn from(asset: TileAsset) -> Self {
        asset.label.unwrap_or("").into()
    }
}

impl From<TilesAsset> for std::sync::Arc<str> {
    fn from(asset: TilesAsset) -> Self {
        asset.label.unwrap_or("").into()
    }
}

/// Linear RGBA components for a look.
///
/// Write a colour as an art tool shows it with [`Color::hex`] or [`Color::srgb`], or in linear
/// light with [`Color::rgb`] and [`Color::rgba`].
///
/// ```
/// let cream = thrum::Color::hex(0xefe6d2);
/// let _linear = thrum::Color::rgb(0.3, 0.4, 0.5);
/// let _ = cream;
/// ```
#[derive(Data, Copy)]
#[thrum_schema("thrum::Color", "frame::look")]
pub struct Color(pub(crate) [Num; 4]);

impl Color {
    /// White without a colour multiplier.
    ///
    /// ```
    /// assert_eq!(thrum::Color::WHITE, thrum::Color::rgb(1.0, 1.0, 1.0));
    /// ```
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);

    /// A dark blue background.
    ///
    /// ```
    /// let background = thrum::Color::NIGHT;
    /// ```
    pub const NIGHT: Self = Self::rgb(0.035, 0.055, 0.1);

    /// A neutral grey.
    ///
    /// ```
    /// assert_eq!(thrum::Color::GREY, thrum::Color::rgb(0.5, 0.5, 0.5));
    /// ```
    pub const GREY: Self = Self::rgb(0.5, 0.5, 0.5);

    /// Black.
    ///
    /// ```
    /// assert_eq!(thrum::Color::BLACK, thrum::Color::rgb(0.0, 0.0, 0.0));
    /// ```
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);

    /// A warm red.
    ///
    /// ```
    /// let _apple = thrum::Color::RED;
    /// ```
    pub const RED: Self = Self::hex(0xd9_38_2e);

    /// A leaf green.
    ///
    /// ```
    /// let _grass = thrum::Color::GREEN;
    /// ```
    pub const GREEN: Self = Self::hex(0x5f_a0_4b);

    /// A clear blue.
    ///
    /// ```
    /// let _team = thrum::Color::BLUE;
    /// ```
    pub const BLUE: Self = Self::hex(0x3b_76_d6);

    /// The yellow of gold.
    ///
    /// ```
    /// let _coin = thrum::Color::GOLD;
    /// ```
    pub const GOLD: Self = Self::hex(0xff_c9_4f);

    /// Make an opaque colour from linear RGB values.
    ///
    /// For a colour copied from an art tool, use [`Color::hex`] or [`Color::srgb`].
    ///
    /// ```
    /// let _red = thrum::Color::rgb(1.0, 0.0, 0.0);
    /// ```
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self([crate::num(r), crate::num(g), crate::num(b), Num::ONE])
    }

    /// Make an opaque colour from sRGB channels in `0.0..=1.0`, as an art tool shows them.
    ///
    /// ```
    /// let cream = thrum::Color::srgb(0.937, 0.902, 0.824);
    /// let _tint = thrum::Sprite::named("hero/idle").tint(cream);
    /// ```
    pub const fn srgb(r: f32, g: f32, b: f32) -> Self {
        Self::rgb(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b))
    }

    /// Make an opaque colour from a `0xRRGGBB` sRGB hex value, as an art tool gives it.
    ///
    /// ```
    /// let cream = thrum::Color::hex(0xefe6d2);
    /// let _tint = thrum::Sprite::named("hero/idle").tint(cream);
    /// ```
    pub const fn hex(rgb: u32) -> Self {
        let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
        let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
        let b = (rgb & 0xff) as f32 / 255.0;
        Self::srgb(r, g, b)
    }

    /// The colour as a page writes it, solid.
    pub(crate) fn css(self) -> String {
        let [r, g, b, _] = self.0.map(|channel| {
            let linear = channel.float().clamp(0.0, 1.0);
            let curved = if linear <= 0.003_130_8 {
                12.92 * linear
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            };
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "it is from 0 to 255"
            )]
            let byte = (curved * 255.0).round() as u8;
            byte
        });
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// Make a colour from linear RGB values with an opacity from 0 (clear) to 1 (opaque), as most
    /// 2D engines' tints take one. An opacity outside that range is clamped to it. On an entity's
    /// [`Sprite`] the opacity is world state, like the colour: every screen shows it.
    ///
    /// ```
    /// let half_seen = thrum::Color::rgba(1.0, 1.0, 1.0, 0.5);
    /// assert_eq!(thrum::Color::rgba(1.0, 1.0, 1.0, 1.5), thrum::Color::WHITE);
    /// let _ghost = thrum::Sprite::named("hero/idle").tint(half_seen);
    /// ```
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self([
            crate::num(r),
            crate::num(g),
            crate::num(b),
            crate::num(opacity(a)),
        ])
    }

    pub(crate) fn alpha(self) -> f32 {
        self.0[3].float()
    }
}

/// Convert one sRGB channel to linear light using the IEC 61966-2-1 transfer function.
const fn srgb_to_linear(channel: f32) -> f32 {
    if channel.is_nan() || channel <= 0.0 {
        return 0.0;
    }
    if channel <= 0.04045 {
        return channel / 12.92;
    }
    let x = (channel as f64 + 0.055) / 1.055;
    // x^2.4 = x^2 * (x^(1/5))^2; solve y^5 = x in f64 with Newton's method.
    let mut y = if x > 1.0 { x } else { 1.0 };
    let mut step = 0;
    while step < 24 {
        let y2 = y * y;
        let y4 = y2 * y2;
        y = (4.0 * y + x / y4) * 0.2;
        step += 1;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "sRGB transfer output rounds to binary32 for Color storage"
    )]
    let linear = ((x * x) * (y * y)) as f32;
    linear
}

/// Clamp an opacity to 0..=1, reading a value that is not a number as opaque.
pub(crate) const fn opacity(alpha: f32) -> f32 {
    if alpha.is_nan() || alpha > 1.0 {
        1.0
    } else if alpha < 0.0 {
        0.0
    } else {
        alpha
    }
}

/// An entity's authored sprite frame or tick-timed animation.
///
/// ```
/// let sprite = thrum::Sprite::new(thrum::SpriteAsset::new("hero/idle"));
/// ```
#[derive(crate::Component)]
#[thrum_schema("thrum::Sprite", "frame::look")]
pub struct Sprite {
    pub(crate) asset: SpriteAsset,
    pub(crate) clip: Option<ClipAsset>,
    pub(crate) layer: i32,
    pub(crate) tint: Color,
    pub(crate) unlit: bool,
    pub(crate) glow: Num,
}

impl Sprite {
    /// Use a frame from the game's typed catalog.
    ///
    /// ```
    /// let _hero = thrum::Sprite::new(thrum::SpriteAsset::new("hero/idle"));
    /// ```
    pub const fn new(asset: SpriteAsset) -> Self {
        Self {
            asset,
            clip: None,
            layer: 0,
            tint: Color::WHITE,
            unlit: false,
            glow: Num::ZERO,
        }
    }

    /// Use a frame named by its authored path.
    ///
    /// ```
    /// let _hero = thrum::Sprite::named("hero/idle");
    /// ```
    pub const fn named(name: &'static str) -> Self {
        Self::new(SpriteAsset::new(name))
    }

    /// Sort the sprite on the given layer.
    ///
    /// ```
    /// let _hero = thrum::Sprite::named("hero/idle").layer(1);
    /// ```
    #[must_use]
    pub const fn layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }

    /// Multiply the frame colour.
    ///
    /// ```
    /// let _ghost = thrum::Sprite::named("hero/idle").tint(thrum::Color::GREY);
    /// ```
    #[must_use]
    pub const fn tint(mut self, tint: Color) -> Self {
        self.tint = tint;
        self
    }

    /// Draw the sprite at its own colours in a lit scene, whatever light falls on it: a flame,
    /// a lit window, a mark over a character. In a scene that is not lit it changes nothing.
    ///
    /// ```
    /// let _flame = thrum::Sprite::named("lamp/flame").unlit();
    /// ```
    #[must_use]
    pub const fn unlit(mut self) -> Self {
        self.unlit = true;
        self
    }

    /// Add the sprite's colour to what is under it rather than cover it, by an amount from 0
    /// (covers, as usual) to 1 (adds all of it), for a halo or a glow. A glow is not a light:
    /// it brightens only its own pixels, and in a lit scene it is lit like any sprite unless
    /// it is also [`unlit`](Self::unlit). An amount outside that range is clamped to it.
    ///
    /// ```
    /// let _halo = thrum::Sprite::named("lamp/halo").glow(1.0).unlit();
    /// ```
    #[must_use]
    pub const fn glow(mut self, amount: f32) -> Self {
        self.glow = crate::num(opacity(amount));
        self
    }

    /// Loop the supplied animation on the game's tick clock.
    ///
    /// ```
    /// let _coin = thrum::Sprite::named("coin/first").looping(thrum::ClipAsset::new("coin/spin"));
    /// ```
    #[must_use]
    pub const fn looping(mut self, clip: ClipAsset) -> Self {
        self.clip = Some(clip);
        self
    }
}

#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::look::Shape", "frame::look")]
pub(crate) enum Shape {
    Circle,
    Triangle,
    Rect,
}

/// A simple shape attached to an entity or drawn on the screen.
///
/// ```
/// let _rock = thrum::Shape2d::circle(0.5).color(thrum::Color::GREY);
/// ```
#[derive(crate::Component)]
#[thrum_schema("thrum::Shape2d", "frame::look")]
pub struct Shape2d {
    pub(crate) shape: Shape,
    pub(crate) size: Vec2,
    pub(crate) color: Color,
}

impl Shape2d {
    /// Make a circle with a radius in world units.
    ///
    /// ```
    /// let _rock = thrum::Shape2d::circle(0.5);
    /// ```
    pub fn circle(radius: impl Into<Num>) -> Self {
        let size = radius.into();
        Self {
            shape: Shape::Circle,
            size: crate::vec2(size + size, size + size),
            color: Color::WHITE,
        }
    }

    /// Make a triangle with the given width and height.
    ///
    /// ```
    /// let _ship = thrum::Shape2d::triangle(1);
    /// ```
    pub fn triangle(size: impl Into<Num>) -> Self {
        let size = size.into();
        Self {
            shape: Shape::Triangle,
            size: crate::vec2(size, size),
            color: Color::WHITE,
        }
    }

    /// Make a rectangle with width and height in world units.
    ///
    /// ```
    /// let _wall = thrum::Shape2d::rect(4, 2);
    /// ```
    pub fn rect(width: impl Into<Num>, height: impl Into<Num>) -> Self {
        Self {
            shape: Shape::Rect,
            size: crate::vec2(width, height),
            color: Color::WHITE,
        }
    }

    /// Set the shape's colour.
    ///
    /// ```
    /// let _rock = thrum::Shape2d::circle(1).color(thrum::Color::GREY);
    /// ```
    #[must_use]
    pub const fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

pub(crate) fn finite(value: f32, otherwise: f32) -> f32 {
    if value.is_finite() { value } else { otherwise }
}
