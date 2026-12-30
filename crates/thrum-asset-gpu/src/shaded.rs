//! Things that wear a game's own surface shader ([`SurfaceShader`](thrum_render::hook::SurfaceShader)): the scene's own shapes
//! ([`ShadedShapes`]) and the models beside them.
//!
//! Each file is one small shader for the pictures of such surfaces, which the scene lights
//! ([`SurfaceStage`](thrum_render::synthetic::surfaces::SurfaceStage)), and one more for their shadows where the file has holes in them or moves their points.
//! Both are compiled when the scene is prepared and when a file is saved, and never in between. A scene that
//! has no such file links this and prepares none of it.

pub(crate) mod programs;
mod shapes;
pub use shapes::{ShadedShapes, ShapeView};

#[cfg(test)]
mod tests;
