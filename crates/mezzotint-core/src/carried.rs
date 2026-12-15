//! What an import carries in beside the pictures (ADR 0042, M48 decision 4): the sidecars found next to a picture in
//! a picked folder, read from the disk without following a link and capped, and the one `Edit::Batch` that lands
//! them on the new gallery once it is made. The parsing itself is `sidecars.rs` (pure); this is the disk and the
//! mapping onto the library's edits.

use crate::edits::Edit;
use crate::labels::Rated;
use crate::sidecars::{GalleryCarried, MAX_SIDECAR, PictureCarried};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

/// A folder's own sidecar: its gallery's title, tags, note, rating and source.
pub const GALLERY_XMP: &str = "gallery.xmp";

/// The sidecar names a picture file `X.ext` may have beside it, in the order they are joined: XMP first (its
/// rating, star and source win), then Hydrus's `.txt`, then gallery-dl's `.json`.
fn sidecar_names(picture: &str) -> [String; 4] {
    let stem = picture.rfind('.').map_or(picture, |i| &picture[..i]);
    [
        format!("{picture}.xmp"),
        format!("{stem}.xmp"),
        format!("{picture}.txt"),
        format!("{picture}.json"),
    ]
}

/// Of `others` (a folder's files that aren't pictures), the names that are a sidecar of one of `pictures` or the
/// folder's `gallery.xmp`.
#[must_use]
pub fn sidecars_among(pictures: &[String], others: &[String]) -> BTreeSet<String> {
    let wanted: BTreeSet<String> = pictures
        .iter()
        .flat_map(|p| sidecar_names(p))
        .chain(std::iter::once(GALLERY_XMP.to_string()))
        .collect();
    others.iter().filter(|n| wanted.contains(*n)).cloned().collect()
}

/// A file's bytes, opened without following a link; `None` when it holds more than `cap` (nothing more is read).
pub(crate) fn read_capped(path: &Path, cap: usize) -> std::io::Result<Option<Vec<u8>>> {
    let file = crate::import::open_nofollow(path)?;
    let mut bytes = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() <= cap).then_some(bytes))
}

/// What one folder carries: the gallery's, each picture's that carries anything (by its path), and how many
/// sidecars wouldn't read (left out and counted, never an error).
#[derive(Debug, Default)]
pub struct FolderCarried {
    pub gallery: GalleryCarried,
    pub pictures: BTreeMap<PathBuf, PictureCarried>,
    pub unread: usize,
}

/// Reads `folder`'s `gallery.xmp` and each picture's sidecars among `sidecars` (the names `sidecars_among` found),
/// each at most `MAX_SIDECAR`.
#[must_use]
pub fn carried_in(folder: &Path, pictures: &[PathBuf], sidecars: &BTreeSet<String>) -> FolderCarried {
    let unread = std::cell::Cell::new(0);
    let read = |name: &str| -> Option<Vec<u8>> {
        if !sidecars.contains(name) {
            return None;
        }
        let got = read_capped(&folder.join(name), MAX_SIDECAR).ok().flatten();
        if got.is_none() {
            unread.set(unread.get() + 1);
        }
        got
    };
    let not_read = || unread.set(unread.get() + 1);
    let mut out = FolderCarried::default();
    if let Some(bytes) = read(GALLERY_XMP) {
        match crate::sidecars::read_xmp_gallery(&bytes) {
            Some(g) => out.gallery = g,
            None => not_read(),
        }
    }
    for path in pictures {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let [xmp_full, xmp_stem, txt, json] = sidecar_names(name);
        let mut carried = PictureCarried::default();
        // `X.ext.xmp` first; `X.xmp` only when there is none
        let xmp = if sidecars.contains(&xmp_full) {
            read(&xmp_full)
        } else {
            read(&xmp_stem)
        };
        if let Some(bytes) = xmp {
            match crate::sidecars::read_xmp_picture(&bytes) {
                Some(p) => carried.join(p),
                None => not_read(),
            }
        }
        if let Some(bytes) = read(&txt) {
            carried.join(crate::sidecars::read_txt(&bytes));
        }
        if let Some(bytes) = read(&json) {
            match crate::sidecars::read_json_tags(&bytes) {
                Some(p) => carried.join(p),
                // JSON without tags is fine; only bytes that aren't JSON count as unread
                None if serde_json::from_slice::<serde_json::Value>(&bytes).is_ok() => {}
                None => not_read(),
            }
        }
        if !carried.is_empty() {
            out.pictures.insert(path.clone(), carried);
        }
    }
    out.unread = unread.get();
    out
}

/// The edit that lands what a new gallery carried, mapped from each source file to the name it was stored under:
/// its tags, note, ratings (the gallery's, then each picture's), picture tags and stars, empty parts left out.
/// `None` when nothing is carried.
#[must_use]
pub fn landing(gallery: &str, carried: &GalleryCarried, pictures: &[(String, &PictureCarried)]) -> Option<Edit> {
    let mut parts = Vec::new();
    if !carried.tags.is_empty() {
        parts.push(Edit::Tags(vec![(gallery.to_string(), carried.tags.clone())]));
    }
    if let Some(note) = &carried.note {
        parts.push(Edit::Note(gallery.to_string(), note.clone()));
    }
    let mut ratings = Vec::new();
    if carried.rating > 0 {
        ratings.push((Rated::Gallery(gallery.to_string()), carried.rating.min(5)));
    }
    ratings.extend(
        pictures
            .iter()
            .filter(|(_, p)| p.rating > 0)
            .map(|(f, p)| (Rated::Picture(f.clone()), p.rating.min(5))),
    );
    if !ratings.is_empty() {
        parts.push(Edit::Ratings(ratings));
    }
    let tags: Vec<_> = pictures
        .iter()
        .filter(|(_, p)| !p.tags.is_empty())
        .map(|(f, p)| (gallery.to_string(), f.clone(), p.tags.clone()))
        .collect();
    if !tags.is_empty() {
        parts.push(Edit::PictureTags(tags));
    }
    let stars: Vec<_> = pictures
        .iter()
        .filter(|(_, p)| p.starred)
        .map(|(f, _)| (gallery.to_string(), f.clone(), true))
        .collect();
    if !stars.is_empty() {
        parts.push(Edit::Stars(stars));
    }
    (!parts.is_empty()).then_some(Edit::Batch(parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_names_of_a_picture() {
        assert_eq!(
            sidecar_names("a.png"),
            ["a.png.xmp", "a.xmp", "a.png.txt", "a.png.json"]
        );
        let found = sidecars_among(
            &["a.png".into()],
            &[
                "a.xmp".into(),
                "a.png.txt".into(),
                "readme.txt".into(),
                "gallery.xmp".into(),
                "b.xmp".into(),
            ],
        );
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            ["a.png.txt", "a.xmp", "gallery.xmp"]
        );
    }

    #[test]
    fn landing_leaves_empty_parts_out() {
        assert_eq!(landing("g", &GalleryCarried::default(), &[]), None);
        let p = PictureCarried {
            starred: true,
            ..PictureCarried::default()
        };
        assert_eq!(
            landing("g", &GalleryCarried::default(), &[("f.png".into(), &p)]),
            Some(Edit::Batch(vec![Edit::Stars(vec![("g".into(), "f.png".into(), true)])]))
        );
    }
}
