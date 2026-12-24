//! Draws wallpapers. Everything runs on one thread owned by [`Renderer`].
mod audio;
pub mod clip;
mod constants;
mod encode;
pub mod gif;
mod gpu;
mod pacing;
pub mod picture;
mod renderer;
mod surface;
mod video;

pub use renderer::{Content, Renderer, SurfaceId, Target};

/// Names of the built-in shader scenes.
pub fn scene_names() -> impl Iterator<Item = &'static str> {
    gpu::SCENES.iter().map(|(name, _)| *name)
}
