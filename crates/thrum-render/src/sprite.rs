//! Display-referred 2D scenes. World X points right and world Y points up.

mod exported;
mod geometry;
pub(crate) mod graph;
mod hook;
pub(crate) mod interface;
mod light;
mod paint;
mod pass;
mod pick;
mod picture;
mod pipeline;
mod scene;
mod shader;
mod sheets;
mod values;
mod world;
pub use crate::render_config::sprite::SpriteSampling;
pub use geometry::{
    SpriteAppearanceChange, SpriteFrame, SpriteFrameSelection, SpritePose, SpriteRow, SpriteView,
};
pub(crate) use graph::{PreparedSprites, SpriteTarget};
pub use hook::SpriteShaderUpdate;
pub(crate) use hook::UpdateError as SpriteUpdateError;
pub use light::{
    CONE_FULL_FRACTION, DEFAULT_LIGHT_CAPACITY, SpriteCone, SpriteLight, SpriteLighting,
    SpritePictureLighting,
};
pub use paint::{
    GlyphSheet, GlyphTile, InterfaceConfig, InterfaceFrameStats, InterfaceSheets, PaintClip,
    PaintList, Plate,
};
pub use picture::{SpriteFrameStats, SpritePicture};
pub use scene::SpriteScene;
pub use shader::SpriteShader;
pub use sheets::{
    CookedSpriteSheet, EmbeddedSheet, NamedSheet, PaintStamp, SpriteRect, SpriteSheetPage,
    SpriteSheetPublication, SpriteSheetSource,
};
pub use values::SpritePictureShader;
pub use world::SpriteSink;
