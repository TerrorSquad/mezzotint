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

use crate::edits::{Applied, Edit, PictureBytes};
use crate::gallery::gallery_name;
use crate::key::Key;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::stored::{read_stored, write_stored};
use std::path::Path;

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
    #[error("faces haven't been looked for in these pictures yet")]
    NotLookedYet,
    #[error("no picture could be read")]
    Unreadable,
    #[error("stopped")]
    Stopped,
    #[error(transparent)]
    Library(#[from] LibraryError),
}

/// The recipe file in a collage gallery's folder: `{"source": <the gallery it was made from, or null>, "recipe": …}`,
/// sealed with a key. It is gallery data, like `tags.json`: backups carry it, a conversion renames its `source`
/// (`convert::FOLDER_REFS`), Start over keeps it.
pub const FILE: &str = "collage.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct File {
    #[serde(default)]
    source: Option<String>,
    recipe: serde_json::Value,
}

/// A gallery's recipe and the folder it was made from (`None`: not known, as after a rebuild without it). `None`
/// when the gallery isn't a collage gallery.
pub fn read_recipe(lib: &OpenLibrary, gallery: &str) -> Result<Option<(Option<String>, Recipe)>, CollageError> {
    if !gallery_name(gallery) {
        return Err(LibraryError::BadName("gallery".into()).into());
    }
    let path = lib.paths().images_dir.join(gallery).join(FILE);
    let bytes = match read_stored(&path, lib.key()) {
        Ok(b) => b,
        Err(e) if e.not_found() => return Ok(None),
        Err(e) => return Err(LibraryError::from(e).into()),
    };
    let f: File = serde_json::from_slice(&bytes).map_err(|_| CollageError::Damaged)?;
    let recipe = read(&serde_json::to_vec(&f.recipe).map_err(|_| CollageError::Damaged)?)?;
    Ok(Some((f.source.filter(|s| gallery_name(s)), recipe)))
}

/// Writes `gallery`'s recipe file, atomically and sealed with a key.
pub(crate) fn write_recipe(
    images: &Path,
    key: Option<&Key>,
    gallery: &str,
    source: Option<&str>,
    recipe: &Recipe,
) -> Result<(), LibraryError> {
    let f = File {
        source: source.map(String::from),
        recipe: serde_json::to_value(recipe).map_err(std::io::Error::other)?,
    };
    let json = serde_json::to_vec(&f).map_err(std::io::Error::other)?;
    Ok(write_stored(&images.join(gallery).join(FILE), &json, key)?)
}

impl OpenLibrary {
    /// `Edit::Collage`: the collages into a new gallery (its recipe beside them, the source's Hidden and Safe marks
    /// copied), or into an existing one (`into`, an empty rebuilt collage gallery). The undo trashes the new gallery,
    /// or sets the added pictures aside.
    pub(crate) fn apply_collage(
        &self,
        source: &str,
        title: &str,
        recipe: &Recipe,
        pictures: &[PictureBytes],
        into: Option<&str>,
    ) -> Result<Applied, LibraryError> {
        let applied = |undo: Edit, done: usize, stopped: Option<LibraryError>| Applied {
            undo,
            done,
            skipped: 1 - done,
            already: 0,
            stopped,
        };
        if let Some(g) = into {
            let added = self.add_pictures(g, pictures)?;
            let done = usize::from(!added.is_empty());
            let undo = Edit::SetAside(added.into_iter().map(|f| (g.to_string(), f)).collect());
            return Ok(applied(undo, done, None));
        }
        let title = crate::organise::clean_title(title);
        let Some(g) = self.import_bytes(&title, &[], pictures)? else {
            // every picture was one the library holds already: nothing made
            return Ok(applied(Edit::TrashGalleries(Vec::new()), 0, None));
        };
        // the gallery is made: what fails from here stops the edit, which still undoes
        let rest = || -> Result<(), LibraryError> {
            write_recipe(&self.paths().images_dir, self.key(), &g, Some(source), recipe)?;
            let marks = self.gallery_marks()?.get(source).copied().unwrap_or_default();
            if marks.hide {
                self.apply_labels(&Edit::Hide(vec![(g.clone(), true)]))?;
            }
            if marks.safe {
                self.apply_labels(&Edit::Safe(vec![(g.clone(), true)]))?;
            }
            Ok(())
        };
        let stopped = rest().err();
        Ok(applied(Edit::TrashGalleries(vec![g]), 1, stopped))
    }
}
