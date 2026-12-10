//! `library.write`: organising writes and new pictures, collected during the call and turned into one
//! `Edit::Batch` only after it returns ok (the window applies it through `apply_edit`, so one call is one undo
//! step). Nothing here writes, and nothing deletes: no set aside, no trash, no merge.

use mezzotint_core::collections::{Collection, MAX_COLLECTIONS, MAX_NAME, new_collection_id};
use mezzotint_core::edits::{Edit, PictureBytes};
use mezzotint_core::import::{MAX_PICTURE_BYTES, picture_mime};
use mezzotint_core::labels::{MAX_RATING, Rated};
use mezzotint_core::organise::{clean_note, clean_tags};

use super::{Item, LibraryCaps};
use crate::runtime::{Error, Gallery, Picture};

/// New pictures' bytes one call may hand over, all together.
pub const MAX_ADDED: u64 = 2 << 30;

/// A gallery an importer makes in this call.
#[derive(Debug, Default)]
struct NewGallery {
    title: String,
    tags: Vec<String>,
    pictures: Vec<PictureBytes>,
}

/// What one call asked to write, in the order it asked, the last value for each thing winning.
#[derive(Debug, Default)]
pub struct Collected {
    new: Vec<NewGallery>,
    titles: Vec<(String, String)>,
    tags: Vec<(String, Vec<String>)>,
    notes: Vec<(String, String)>,
    picture_tags: Vec<(String, String, Vec<String>)>,
    ratings: Vec<(String, u8)>,
    added: Vec<(String, Vec<PictureBytes>)>,
    collections: Vec<(String, String)>,
    added_bytes: u64,
}

/// Sets `value` for `key` in a list of pairs: the last write wins, the first one's place kept.
fn put<K: PartialEq, V>(list: &mut Vec<(K, V)>, key: K, value: V) {
    match list.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => list.push((key, value)),
    }
}

/// The title as `organise` keeps it: trimmed, control characters out, at most 200 characters.
fn clean_title(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(mezzotint_core::organise::MAX_TITLE)
        .collect()
}

impl Collected {
    /// A gallery an importer returned: its title (or "Imported"), its tags, its pictures.
    pub fn push_import(&mut self, title: &str, tags: &[String], pictures: Vec<PictureBytes>) {
        let title = clean_title(title);
        self.new.push(NewGallery {
            title: if title.is_empty() { "Imported".into() } else { title },
            tags: clean_tags(tags.iter().map(String::as_str)),
            pictures,
        });
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts(&[]).is_empty()
    }

    /// Every collected write as one edit (a batch, undone as one), or `None` when there is nothing to write.
    /// `collections` is the library's list now: additions are made to it, a missing collection added by name.
    #[must_use]
    pub fn to_edit(&self, collections: &[Collection]) -> Option<Edit> {
        let parts = self.parts(collections);
        (!parts.is_empty()).then_some(Edit::Batch(parts))
    }

    fn parts(&self, collections: &[Collection]) -> Vec<Edit> {
        let mut parts = Vec::new();
        for g in &self.new {
            if !g.pictures.is_empty() {
                parts.push(Edit::Imported {
                    title: g.title.clone(),
                    tags: g.tags.clone(),
                    pictures: g.pictures.clone(),
                });
            }
        }
        for (g, t) in &self.titles {
            parts.push(Edit::Title(g.clone(), t.clone()));
        }
        if !self.tags.is_empty() {
            parts.push(Edit::Tags(self.tags.clone()));
        }
        for (g, n) in &self.notes {
            parts.push(Edit::Note(g.clone(), n.clone()));
        }
        if !self.picture_tags.is_empty() {
            parts.push(Edit::PictureTags(self.picture_tags.clone()));
        }
        if !self.ratings.is_empty() {
            parts.push(Edit::Ratings(
                self.ratings
                    .iter()
                    .map(|(f, n)| (Rated::Picture(f.clone()), *n))
                    .collect(),
            ));
        }
        for (g, pictures) in &self.added {
            parts.push(Edit::AddPictures {
                gallery: g.clone(),
                pictures: pictures.clone(),
                after: None,
            });
        }
        if let Some(list) = self.with_collections(collections) {
            parts.push(Edit::Collections(list));
        }
        parts
    }

    /// The collections list with this call's additions, or `None` when they change nothing.
    fn with_collections(&self, collections: &[Collection]) -> Option<Vec<Collection>> {
        let mut list = collections.to_vec();
        let mut changed = false;
        for (gallery, name) in &self.collections {
            let at = list.iter().position(|c| c.name.trim().eq_ignore_ascii_case(name));
            match at {
                Some(i) if list[i].galleries.contains(gallery) => {}
                Some(i) => {
                    list[i].galleries.push(gallery.clone());
                    changed = true;
                }
                None if list.len() < MAX_COLLECTIONS => {
                    let id = new_collection_id(&list);
                    list.push(Collection {
                        id,
                        name: name.clone(),
                        galleries: vec![gallery.clone()],
                    });
                    changed = true;
                }
                None => {}
            }
        }
        changed.then_some(list)
    }
}

/// A gallery handle's target: one in the library, or one this call is making.
enum Target {
    Live(String),
    New(usize),
}

impl LibraryCaps {
    /// A gallery handle that may be written: in sight now, or made in this call.
    fn writable_gallery(&self, handle: Gallery) -> Result<Target, Error> {
        match self.handles.get(handle)? {
            Item::Gallery(g) => {
                if self.lib.plugin_in_sight(g).unwrap_or(false) {
                    Ok(Target::Live(g.clone()))
                } else {
                    Err(Error::UnknownHandle)
                }
            }
            Item::NewGallery(i) => Ok(Target::New(*i)),
            Item::Picture { .. } => Err(Error::UnknownHandle),
        }
    }

    pub(super) fn write_tags(&mut self, handle: Gallery, tags: &[String]) -> Result<(), Error> {
        let tags = clean_tags(tags.iter().map(String::as_str));
        match self.writable_gallery(handle)? {
            Target::Live(g) => self.with_collected(|c| put(&mut c.tags, g, tags)),
            Target::New(i) => self.with_collected(|c| c.new[i].tags = tags),
        }
        Ok(())
    }

    pub(super) fn write_picture_tags(&mut self, handle: Picture, tags: &[String]) -> Result<(), Error> {
        let (gallery, row) = self.picture_of(handle)?;
        let tags = clean_tags(tags.iter().map(String::as_str));
        self.with_collected(|c| {
            match c
                .picture_tags
                .iter_mut()
                .find(|(g, f, _)| *g == gallery && *f == row.file)
            {
                Some(slot) => slot.2 = tags,
                None => c.picture_tags.push((gallery, row.file, tags)),
            }
        });
        Ok(())
    }

    pub(super) fn write_note(&mut self, handle: Gallery, note: &str) -> Result<(), Error> {
        let Target::Live(g) = self.writable_gallery(handle)? else {
            return Err(Error::Invalid);
        };
        let (note, _) = clean_note(note);
        self.with_collected(|c| put(&mut c.notes, g, note));
        Ok(())
    }

    pub(super) fn write_title(&mut self, handle: Gallery, title: &str) -> Result<(), Error> {
        let title = clean_title(title);
        if title.is_empty() {
            return Err(Error::Invalid);
        }
        match self.writable_gallery(handle)? {
            Target::Live(g) => self.with_collected(|c| put(&mut c.titles, g, title)),
            Target::New(i) => self.with_collected(|c| c.new[i].title = title),
        }
        Ok(())
    }

    pub(super) fn write_collection(&mut self, handle: Gallery, name: &str) -> Result<(), Error> {
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_owned();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(Error::Invalid);
        }
        let Target::Live(g) = self.writable_gallery(handle)? else {
            return Err(Error::Invalid);
        };
        self.with_collected(|c| {
            if !c
                .collections
                .iter()
                .any(|(cg, cn)| *cg == g && cn.eq_ignore_ascii_case(&name))
            {
                c.collections.push((g, name));
            }
        });
        Ok(())
    }

    pub(super) fn write_rating(&mut self, handle: Picture, stars: u8) -> Result<(), Error> {
        if stars > MAX_RATING {
            return Err(Error::Invalid);
        }
        let (_, row) = self.picture_of(handle)?;
        self.with_collected(|c| put(&mut c.ratings, row.file, stars));
        Ok(())
    }

    pub(super) fn write_picture(&mut self, handle: Gallery, bytes: Vec<u8>) -> Result<(), Error> {
        let target = self.writable_gallery(handle)?;
        if bytes.len() > MAX_PICTURE_BYTES {
            return Err(Error::TooLarge);
        }
        // a picture kind the library already takes, by its header; it is checked to decode when it is written
        if picture_mime(&bytes).is_none() {
            return Err(Error::Invalid);
        }
        let n = bytes.len() as u64;
        self.with_collected(|c| {
            if c.added_bytes + n > MAX_ADDED {
                return Err(Error::TooLarge);
            }
            c.added_bytes += n;
            let bytes = PictureBytes::new(bytes);
            match target {
                Target::Live(g) => match c.added.iter_mut().find(|(ag, _)| *ag == g) {
                    Some(slot) => slot.1.push(bytes),
                    None => c.added.push((g, vec![bytes])),
                },
                Target::New(i) => c.new[i].pictures.push(bytes),
            }
            Ok(())
        })
    }

    pub(super) fn write_new_gallery(&mut self, title: &str) -> Result<Gallery, Error> {
        if !self.may_make_galleries {
            return Err(Error::Denied);
        }
        let title = clean_title(title);
        if title.is_empty() {
            return Err(Error::Invalid);
        }
        let i = self.with_collected(|c| {
            c.new.push(NewGallery {
                title,
                ..NewGallery::default()
            });
            c.new.len() - 1
        });
        Ok(self.handles.mint(Item::NewGallery(i)))
    }
}
