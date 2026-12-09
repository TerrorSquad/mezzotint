//! `library.read`: what galleries and pictures say, through `OpenLibrary`'s plugin listings (never a hidden
//! gallery, whatever the window reveals; only safe ones in Safe mode), as handles: never a folder name or a path.

use std::collections::HashMap;

use stillroom_core::gallery::{GallerySummary, Picture as Row};
use stillroom_core::paths::LibraryError;

use super::{Item, LibraryCaps};
use crate::runtime::{Error, Gallery, GalleryInfo, Picture, PictureInfo};

/// A library error as the plugin sees it: out of sight or gone is a handle it can't use, anything else refused.
fn refused(e: &LibraryError) -> Error {
    match e {
        LibraryError::OutOfSight | LibraryError::BadName(_) => Error::UnknownHandle,
        _ => Error::Denied,
    }
}

/// The file kind from a picture's name: "jpeg", "png", ...
fn kind_of(file: &str) -> String {
    match file.rsplit_once('.').map_or("", |(_, e)| e) {
        "jpg" => "jpeg".into(),
        e => e.to_owned(),
    }
}

impl LibraryCaps {
    fn gallery_name(&self, handle: Gallery) -> Result<String, Error> {
        match self.handles.get(handle)? {
            Item::Gallery(g) => Ok(g.clone()),
            _ => Err(Error::UnknownHandle),
        }
    }

    pub(super) fn info_of(
        &mut self,
        g: &GallerySummary,
        labels: &HashMap<String, (u8, Option<stillroom_core::labels::Colour>)>,
    ) -> GalleryInfo {
        let (rating, colour) = labels.get(&g.name).copied().unwrap_or((0, None));
        GalleryInfo {
            handle: self.handles.mint(Item::Gallery(g.name.clone())),
            title: g.title.clone(),
            tags: g.tags.clone(),
            rating: (rating > 0).then_some(rating),
            colour: colour.and_then(|c| serde_json::to_value(c).ok()?.as_str().map(str::to_owned)),
            note: g.note.clone().unwrap_or_default(),
            // the site's name only, never the address' path or query
            site: g
                .sources
                .first()
                .and_then(|s| stillroom_core::ports::port_util::site_of(s).ok())
                .filter(|s| !s.is_empty()),
        }
    }

    pub(super) fn list_galleries(&mut self, query: &str) -> Result<Vec<GalleryInfo>, Error> {
        let q = if query.trim().is_empty() {
            None
        } else {
            Some(stillroom_core::query::parse(query).map_err(|_| Error::Invalid)?)
        };
        let rows = self
            .lib
            .plugin_galleries(q.as_ref(), &self.now)
            .map_err(|e| refused(&e))?;
        let labels = self.lib.gallery_labels().map_err(|e| refused(&e))?;
        Ok(rows.iter().map(|g| self.info_of(g, &labels)).collect())
    }

    /// One gallery in sight now, by name.
    fn summary(&self, name: &str) -> Result<GallerySummary, Error> {
        self.lib
            .plugin_galleries(None, &self.now)
            .map_err(|e| refused(&e))?
            .into_iter()
            .find(|g| g.name == name)
            .ok_or(Error::UnknownHandle)
    }

    pub(super) fn gallery_info(&mut self, handle: Gallery) -> Result<GalleryInfo, Error> {
        let name = self.gallery_name(handle)?;
        let g = self.summary(&name)?;
        let labels = self.lib.gallery_labels().map_err(|e| refused(&e))?;
        Ok(self.info_of(&g, &labels))
    }

    fn picture_row(
        &mut self,
        gallery: &str,
        p: &Row,
        tags: &HashMap<String, Vec<String>>,
        ratings: &HashMap<String, u8>,
    ) -> PictureInfo {
        let rating = ratings.get(&p.file).copied().unwrap_or(0);
        PictureInfo {
            handle: self.handles.mint(Item::Picture {
                gallery: gallery.to_owned(),
                file: p.file.clone(),
            }),
            gallery: self.handles.mint(Item::Gallery(gallery.to_owned())),
            width: p.width.unwrap_or(0),
            height: p.height.unwrap_or(0),
            kind: kind_of(&p.file),
            tags: tags.get(&p.file).cloned().unwrap_or_default(),
            rating: (rating > 0).then_some(rating),
        }
    }

    pub(super) fn list_pictures(&mut self, handle: Gallery) -> Result<Vec<PictureInfo>, Error> {
        let name = self.gallery_name(handle)?;
        let rows = self.lib.plugin_pictures(&name).map_err(|e| refused(&e))?;
        let tags = self.lib.picture_tags(&name).map_err(|e| refused(&e))?;
        let ratings = self.lib.picture_ratings().map_err(|e| refused(&e))?;
        Ok(rows
            .iter()
            .map(|p| self.picture_row(&name, p, &tags, &ratings))
            .collect())
    }

    /// The picture behind a handle, while its gallery is in sight and the picture isn't hidden.
    pub(super) fn picture_of(&self, handle: Picture) -> Result<(String, Row), Error> {
        let Item::Picture { gallery, file } = self.handles.get(handle)?.clone() else {
            return Err(Error::UnknownHandle);
        };
        let row = self
            .lib
            .plugin_pictures(&gallery)
            .map_err(|e| refused(&e))?
            .into_iter()
            .find(|p| p.file == file)
            .ok_or(Error::UnknownHandle)?;
        Ok((gallery, row))
    }

    pub(super) fn picture_info(&mut self, handle: Picture) -> Result<PictureInfo, Error> {
        let (gallery, row) = self.picture_of(handle)?;
        let tags = self.lib.picture_tags(&gallery).map_err(|e| refused(&e))?;
        let ratings = self.lib.picture_ratings().map_err(|e| refused(&e))?;
        Ok(self.picture_row(&gallery, &row, &tags, &ratings))
    }
}
