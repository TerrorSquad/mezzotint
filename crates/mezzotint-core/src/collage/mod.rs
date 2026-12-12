//! Collages (ADR 0039): new pictures made of a gallery's pictures, laid out by a seeded recipe and drawn in memory.
//! The pictures land as a new gallery through `Edit::Collage`; its recipe stays beside them as `collage.json`.

mod layout;
mod make;
mod recipe;
mod render;

pub use layout::{Place, layout, layout_on, per_collage, pick};
pub use make::{draw, make, sources};
pub use render::{Prepare, QUALITY, jpeg, load_pieces, render, side_to_cover};

pub use recipe::{
    Background, CANVASES, Canvas, Corners, LAYOUT_VERSION, Layout, Look, MAX_COUNT, MAX_PIECES, MAX_SIDE, MIN_SIDE,
    Order, Recipe, clean, read,
};

use crate::paths::LibraryError;

#[derive(Debug, thiserror::Error)]
pub enum CollageError {
    #[error("this collage recipe was made by a newer Mezzotint")]
    Newer,
    #[error("the collage recipe is damaged")]
    Damaged,
    #[error("this gallery has no pictures")]
    NoPictures,
    #[error("this gallery has no starred pictures")]
    NoStarred,
    #[error("no picture could be read")]
    Unreadable,
    #[error("stopped")]
    Stopped,
    #[error(transparent)]
    Library(#[from] LibraryError),
}
