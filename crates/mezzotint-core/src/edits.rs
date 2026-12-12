//! Library changes the window makes, as data: `OpenLibrary::apply` performs an `Edit` and returns the edit that undoes
//! it, built from what actually happened (only stars that changed, the `.trash` entries the moves made, the names a
//! restore chose). The app keeps those in its undo and redo stacks; nothing here is kept anywhere.

use crate::gallery::{gallery_name, picture_name, write_stars};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::trash::parse_trash_dir;
use indexmap::IndexMap;
use std::collections::HashSet;

/// One library change the window makes. `apply` performs it and returns the edit that undoes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// (gallery, file, starred): each picture to that state.
    Stars(Vec<(String, String, bool)>),
    SetAside(Vec<(String, String)>),
    Restore(Vec<(String, String)>),
    /// Folder names.
    TrashGalleries(Vec<String>),
    /// `.trash` entries.
    RestoreGalleries(Vec<String>),
    /// Several edits as one action (the Trash screen's Restore all: pictures and galleries), undone as one.
    Batch(Vec<Edit>),
    // The organising files (`organise.rs`, ADR 0014): each list is the whole new value, each undo the whole old one.
    /// (gallery, its tags): `tags.json`.
    Tags(Vec<(String, Vec<String>)>),
    /// (gallery, file, its tags): `picture-tags.json`; no tags drops the file's key.
    PictureTags(Vec<(String, String, Vec<String>)>),
    /// (gallery, text): `note.txt` ("" writes an empty one).
    Note(String, String),
    /// (gallery, file): `cover.json` (None writes no `file`, `{}`); a file not in the gallery is refused.
    Cover(String, Option<String>),
    /// (gallery, files in order): `order.json`, written as given (`[]`: no custom order); files left out have no
    /// place and follow (`OpenLibrary::order_with` builds a whole order from a few moved files). The undo is the file
    /// as it was.
    Order(String, Vec<String>),
    /// (gallery, title): `gallery.json` `title`, cleaned (trimmed, `MAX_TITLE`); a blank one is refused. Never a
    /// folder rename.
    Title(String, String),
    // Regrouping (`regroup.rs`): refused for a gallery in use (`apply_in`).
    /// Every picture of `from` goes into `into`, then `from` goes to the trash.
    Merge {
        from: String,
        into: String,
    },
    /// `files` of `from` go into a new gallery titled `title`; their copies in `from` are set aside.
    Split {
        from: String,
        files: Vec<String>,
        title: String,
    },
    /// The plain collections (`collections.rs`), replaced whole; entries Mezzotint doesn't understand are kept.
    Collections(Vec<crate::collections::Collection>),
    /// A merge's marks of some pictures in `gallery`'s files (its undo takes them out, `add: false`; redo puts them
    /// back): their `gallery.json` records and the sources the merge added, their stars, hidden flags, tags and
    /// order places. Refused for a gallery in use.
    Traces {
        gallery: String,
        traces: Box<crate::regroup::Traces>,
        add: bool,
    },
    /// `files` of `twin` linked (or copied) into `gallery` under the same names: a merge's redo.
    Link {
        gallery: String,
        twin: String,
        files: Vec<String>,
    },
    /// `gallery`'s copies of `files` removed where `twin` holds the same picture (one file under two names, or the same
    /// bytes): a merge's or a split's undo, so the pictures that joined neither stay nor show in its Trash. One `twin`
    /// no longer holds stays, and the batch stops there (a split's new gallery is then kept, never trashed).
    Unlink {
        gallery: String,
        twin: String,
        files: Vec<String>,
    },
    // Mezzotint's own labels (`labels.rs`, ADR 0017): each list is the whole new value, each undo the whole old one.
    /// (gallery or picture, rating 1 to 5; 0 clears): `labels.json`.
    Ratings(Vec<(crate::labels::Rated, u8)>),
    /// (gallery, colour label; None clears): `labels.json`.
    ColourLabels(Vec<(String, Option<crate::labels::Colour>)>),
    /// The tag groups, replaced whole (`tag-groups.json` `groups`).
    TagGroups(Vec<crate::labels::TagGroup>),
    /// The smart folders, replaced whole (`smart-folders.json` `folders`, `smart.rs`).
    SmartFolders(Vec<crate::smart::SmartFolder>),
    /// The automation rules, replaced whole (`rules.json` `rules`, `rules/mod.rs`, ADR 0025).
    Rules(Vec<crate::rules::Rule>),
    // Out of sight (`shown.rs`, ADR 0019): gallery marks in `labels.json`, each undo the old values.
    /// (gallery, hidden): `labels.json` `hide`.
    Hide(Vec<(String, bool)>),
    /// (gallery, marked safe): `labels.json` `safe`.
    Safe(Vec<(String, bool)>),
    /// (gallery, starred): `labels.json` `star`, a gallery's own star (not its pictures' `starred.json`).
    GalleryStars(Vec<(String, bool)>),
    // A plugin's new pictures (ADR 0023): stored as an import stores a file, never a delete either way.
    /// New pictures in an existing gallery, appended to its `gallery.json` `files` with no `sources` entry (Repair
    /// never fetches them). Bytes that aren't a picture are left out. Its undo sets the pictures written aside.
    /// With `after` (Blur faces' original) and a stored `order.json`, they go just after it there, and the undo
    /// puts the order back too.
    AddPictures {
        gallery: String,
        pictures: Vec<PictureBytes>,
        after: Option<String>,
    },
    /// A new gallery under a free name, titled and tagged, holding these pictures (a picture already in the library
    /// is skipped, as an import skips it). Its undo moves the gallery to the Trash.
    Imported {
        title: String,
        tags: Vec<String>,
        pictures: Vec<PictureBytes>,
    },
    // Collages (`collage/`, ADR 0039).
    /// Collages made from `source`: into a new gallery titled `title` under a free name, with `collage.json` (the
    /// recipe and `source`) and `source`'s Hidden and Safe marks; or, with `into`, added to that gallery (an empty
    /// rebuilt collage gallery being filled). Its undo moves the new gallery to the Trash, or sets the added
    /// pictures aside.
    Collage {
        source: String,
        title: String,
        recipe: Box<crate::collage::Recipe>,
        pictures: Vec<PictureBytes>,
        into: Option<String>,
    },
}

/// A new picture's plain bytes, shared so an edit stays cheap to clone. `Debug` shows only the length: no picture
/// reaches a log.
#[derive(Clone, PartialEq, Eq)]
pub struct PictureBytes(pub std::sync::Arc<Vec<u8>>);

impl PictureBytes {
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> PictureBytes {
        PictureBytes(std::sync::Arc::new(bytes))
    }
}

impl std::fmt::Debug for PictureBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PictureBytes({} bytes)", self.0.len())
    }
}

#[derive(Debug)]
pub struct Applied {
    /// Undoes what was done, from what actually happened: only pictures whose star changed, the entry names the
    /// move made, the names a restore chose. Empty lists when nothing was done.
    pub undo: Edit,
    pub done: usize,
    /// Items asked for but not done: no longer there (purged, moved), already in that state, or not reached when
    /// the batch stopped early.
    pub skipped: usize,
    /// Of `skipped`, those already in place: a picture to restore whose live copy is back (it stays set aside).
    pub already: usize,
    /// Why the batch stopped early (a drive unplugged, a sealed file that won't open), when it did after doing
    /// something; the window says so beside its undo.
    pub stopped: Option<LibraryError>,
}

impl Edit {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Edit::Stars(v) => v.len(),
            Edit::SetAside(v) | Edit::Restore(v) => v.len(),
            Edit::TrashGalleries(v) | Edit::RestoreGalleries(v) => v.len(),
            Edit::Batch(parts) => parts.iter().map(Edit::len).sum(),
            Edit::Tags(v) => v.len(),
            Edit::PictureTags(v) => v.len(),
            Edit::Link { files, .. } | Edit::Unlink { files, .. } => files.len(),
            Edit::Ratings(v) => v.len(),
            Edit::ColourLabels(v) => v.len(),
            Edit::Hide(v) | Edit::Safe(v) | Edit::GalleryStars(v) => v.len(),
            Edit::AddPictures { pictures, .. } => pictures.len(),
            // one list replaced, however long
            Edit::Note(..)
            | Edit::Cover(..)
            | Edit::Order(..)
            | Edit::Title(..)
            | Edit::Merge { .. }
            | Edit::Split { .. }
            | Edit::Collections(_)
            | Edit::TagGroups(_)
            | Edit::SmartFolders(_)
            | Edit::Rules(_)
            | Edit::Traces { .. }
            | Edit::Imported { .. }
            | Edit::Collage { .. } => 1,
        }
    }

    /// Whether it rewrites the `gallery.json` of a gallery in `in_use`, or adds or removes its pictures.
    fn touches<S: std::hash::BuildHasher>(&self, in_use: &HashSet<String, S>) -> bool {
        match self {
            Edit::Merge { from, into } => in_use.contains(from) || in_use.contains(into),
            Edit::Split { from, .. }
            | Edit::Title(from, _)
            | Edit::Traces { gallery: from, .. }
            | Edit::Link { gallery: from, .. }
            | Edit::Unlink { gallery: from, .. }
            | Edit::AddPictures { gallery: from, .. } => in_use.contains(from),
            Edit::Collage { into: Some(g), .. } => in_use.contains(g),
            Edit::Batch(parts) => parts.iter().any(|p| p.touches(in_use)),
            _ => false,
        }
    }

    /// Every name is one the library format allows, before anything is touched.
    #[allow(clippy::too_many_lines)] // one arm per variant, read as a table
    fn check(&self) -> Result<(), LibraryError> {
        // the field, never the name: a plain folder name is a slug of its title
        let bad = |field: &str| Err(LibraryError::BadName(field.to_string()));
        let picture = |g: &str, f: &str| gallery_name(g) && picture_name(f);
        match self {
            Edit::Stars(v) => match v.iter().find(|(g, f, _)| !picture(g, f)) {
                Some(_) => bad("picture"),
                None => Ok(()),
            },
            Edit::SetAside(v) | Edit::Restore(v) => match v.iter().find(|(g, f)| !picture(g, f)) {
                Some(_) => bad("picture"),
                None => Ok(()),
            },
            Edit::TrashGalleries(v) => v.iter().find(|n| !gallery_name(n)).map_or(Ok(()), |_| bad("gallery")),
            Edit::RestoreGalleries(v) => v
                .iter()
                .find(|n| parse_trash_dir(n).is_none())
                .map_or(Ok(()), |_| bad("gallery")),
            Edit::Batch(parts) => parts.iter().try_for_each(Edit::check),
            Edit::Collections(v) => {
                if v.iter().all(|c| crate::collections::collection_id(&c.id)) {
                    Ok(())
                } else {
                    bad("collection")
                }
            }
            Edit::Merge { from, into } => match [from, into].into_iter().find(|n| !gallery_name(n)) {
                Some(_) => bad("gallery"),
                None if from == into => bad("gallery"),
                None => Ok(()),
            },
            Edit::Split { from, files, .. } => match files.iter().find(|f| !picture(from, f)) {
                Some(_) => bad("picture"),
                None if files.is_empty() || !gallery_name(from) => bad("gallery"),
                None => Ok(()),
            },
            Edit::Traces { gallery, traces, .. } => {
                let files = traces
                    .files
                    .iter()
                    .chain(&traces.starred)
                    .chain(&traces.hidden)
                    .chain(traces.picture_tags.iter().map(|(f, _)| f));
                match files.into_iter().find(|f| !picture(gallery, f)) {
                    Some(_) => bad("picture"),
                    None if !gallery_name(gallery) => bad("gallery"),
                    None => Ok(()),
                }
            }
            Edit::Link { gallery, twin, files } | Edit::Unlink { gallery, twin, files } => {
                if !gallery_name(gallery) || !gallery_name(twin) || gallery == twin {
                    bad("gallery")
                } else if files.iter().any(|f| !picture_name(f)) {
                    bad("picture")
                } else {
                    Ok(())
                }
            }
            Edit::Tags(v) => v
                .iter()
                .find(|(g, _)| !gallery_name(g))
                .map_or(Ok(()), |_| bad("gallery")),
            Edit::PictureTags(v) => match v.iter().find(|(g, f, _)| !picture(g, f)) {
                Some(_) => bad("picture"),
                None => Ok(()),
            },
            Edit::Cover(g, Some(f)) if !picture(g, f) => bad("picture"),
            Edit::Order(g, files) => match files.iter().find(|f| !picture(g, f)) {
                Some(_) => bad("picture"),
                None if !gallery_name(g) => bad("gallery"),
                None => Ok(()),
            },
            Edit::Note(g, _) | Edit::Cover(g, _) | Edit::Title(g, _) => {
                if gallery_name(g) {
                    Ok(())
                } else {
                    bad("gallery")
                }
            }
            Edit::Ratings(_)
            | Edit::ColourLabels(_)
            | Edit::TagGroups(_)
            | Edit::Hide(_)
            | Edit::Safe(_)
            | Edit::GalleryStars(_) => crate::labels::check(self),
            Edit::SmartFolders(list) => crate::smart::check(list),
            Edit::Rules(list) => crate::rules::check(list),
            Edit::AddPictures { gallery, .. } => {
                if gallery_name(gallery) {
                    Ok(())
                } else {
                    bad("gallery")
                }
            }
            Edit::Imported { title, .. } => {
                if crate::organise::clean_title(title).is_empty() {
                    bad("title")
                } else {
                    Ok(())
                }
            }
            Edit::Collage {
                source, title, into, ..
            } => {
                if !gallery_name(source) || into.as_deref().is_some_and(|g| !gallery_name(g)) {
                    bad("gallery")
                } else if crate::organise::clean_title(title).is_empty() {
                    bad("title")
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// Pictures by gallery, galleries in the order first named.
pub(crate) fn by_gallery<'a, T: Clone>(items: impl Iterator<Item = (&'a String, T)>) -> IndexMap<&'a str, Vec<T>> {
    let mut out: IndexMap<&str, Vec<T>> = IndexMap::new();
    for (g, item) in items {
        out.entry(g.as_str()).or_default().push(item);
    }
    out
}

/// An error part-way through a batch: an error when nothing was done yet; else the batch stops there and says what
/// it did (and why it stopped), so that can still be undone (the index catches up at the next sync).
pub(crate) fn stop(e: LibraryError, done: usize) -> Result<LibraryError, LibraryError> {
    if done == 0 { Err(e) } else { Ok(e) }
}

impl OpenLibrary {
    /// `apply_in` with no gallery in use.
    pub fn apply(&self, edit: &Edit, now_ms: u64) -> Result<Applied, LibraryError> {
        self.apply_in(edit, now_ms, &HashSet::new())
    }

    #[allow(clippy::too_many_lines)] // one arm per variant, read as a table
    /// Groups by gallery, one write per gallery file. An item that fails is skipped, not fatal; an index or sealed
    /// file error is an error (once something was done, the batch stops there and returns what it did instead).
    /// A merge, split or rename of a gallery in `in_use` (a download writing its `gallery.json`; the app passes
    /// `galleries_in_use()`) is refused before anything is touched.
    pub fn apply_in<S: std::hash::BuildHasher>(
        &self,
        edit: &Edit,
        now_ms: u64,
        in_use: &HashSet<String, S>,
    ) -> Result<Applied, LibraryError> {
        edit.check()?;
        if edit.touches(in_use) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ResourceBusy,
                "a download is writing to that gallery",
            )
            .into());
        }
        self.paths().assert_available()?;
        let mut done = 0;
        let mut already = 0;
        let mut stopped = None;
        let undo = match edit {
            Edit::Stars(items) => {
                let mut undo = Vec::new();
                for (gallery, changes) in by_gallery(items.iter().map(|(g, f, on)| (g, (f.clone(), *on)))) {
                    // under the index lock, so a sync can't read the old starred.json between the write and the rows
                    let mut index = self.index();
                    let changed = match write_stars(self.paths(), self.key(), gallery, &changes) {
                        Ok(c) => c,
                        // the gallery is gone
                        Err(LibraryError::Io(_)) => continue,
                        Err(e) => {
                            stopped = Some(stop(e, done)?);
                            break;
                        }
                    };
                    done += changed.len();
                    undo.extend(changed.iter().map(|(f, on)| (gallery.to_string(), f.clone(), !on)));
                    if let Err(e) = index.set_starred_many(gallery, &changed) {
                        stopped = Some(stop(e, done)?);
                        break;
                    }
                }
                Edit::Stars(undo)
            }
            Edit::SetAside(items) | Edit::Restore(items) => {
                let aside = matches!(edit, Edit::SetAside(_));
                let mut undo = Vec::new();
                // every gallery at once (`move_many`): a gallery's error stops nothing else, so it is told after
                // everything moved is counted, and the undo holds all of it
                let groups: Vec<(&str, Vec<String>)> = by_gallery(items.iter().map(|(g, f)| (g, f.clone())))
                    .into_iter()
                    .collect();
                let mut first = None;
                for ((gallery, _), moved) in groups.iter().zip(self.move_many(&groups, aside, now_ms)?) {
                    done += moved.moved.len();
                    already += moved.already.len();
                    undo.extend(moved.moved.into_iter().map(|f| (gallery.to_string(), f)));
                    match moved.error {
                        // one file that wouldn't move: skipped
                        None | Some(LibraryError::Io(_)) => {}
                        Some(e) => {
                            first.get_or_insert(e);
                        }
                    }
                }
                if let Some(e) = first {
                    stopped = Some(stop(e, done)?);
                }
                if aside {
                    Edit::Restore(undo)
                } else {
                    Edit::SetAside(undo)
                }
            }
            Edit::TrashGalleries(names) => {
                let mut undo = Vec::new();
                for name in names {
                    match self.trash_gallery(name, now_ms) {
                        Ok(entry) => undo.push(entry),
                        Err(LibraryError::Io(_)) => {}
                        Err(e) => {
                            stopped = Some(stop(e, undo.len())?);
                            break;
                        }
                    }
                }
                done = undo.len();
                Edit::RestoreGalleries(undo)
            }
            Edit::RestoreGalleries(entries) => {
                let mut undo = Vec::new();
                for entry in entries {
                    match self.restore_gallery(entry) {
                        Ok(name) => undo.push(name),
                        Err(LibraryError::Io(_)) => {}
                        Err(e) => {
                            stopped = Some(stop(e, undo.len())?);
                            break;
                        }
                    }
                }
                done = undo.len();
                Edit::TrashGalleries(undo)
            }
            Edit::Batch(parts) => return self.apply_batch(edit, parts, now_ms),
            Edit::Merge { from, into } => return self.merge(from, into, now_ms),
            Edit::Split { from, files, title } => return self.split(from, files, title, now_ms),
            Edit::Collections(list) => return self.apply_collections(list),
            Edit::Traces { gallery, traces, add } => return self.apply_traces(gallery, traces, *add),
            Edit::Link { gallery, twin, files } => return self.link(gallery, twin, files, now_ms),
            Edit::Unlink { gallery, twin, files } => return self.unlink(gallery, twin, files),
            Edit::Tags(_)
            | Edit::PictureTags(_)
            | Edit::Note(..)
            | Edit::Cover(..)
            | Edit::Order(..)
            | Edit::Title(..) => return self.apply_organise(edit),
            Edit::Ratings(_)
            | Edit::ColourLabels(_)
            | Edit::TagGroups(_)
            | Edit::Hide(_)
            | Edit::Safe(_)
            | Edit::GalleryStars(_) => {
                return self.apply_labels(edit);
            }
            Edit::SmartFolders(list) => return self.apply_smart(list),
            Edit::Rules(list) => return self.apply_rules(list),
            Edit::AddPictures {
                gallery,
                pictures,
                after,
            } => {
                let added = self.add_pictures(gallery, pictures)?;
                done = added.len();
                let placed = match after {
                    Some(a) if !added.is_empty() && self.has_order(gallery)? => {
                        let order = self.order_moving(gallery, &added, None, Some(a))?;
                        Some(self.apply_organise(&Edit::Order(gallery.clone(), order))?.undo)
                    }
                    _ => None,
                };
                let aside = Edit::SetAside(added.into_iter().map(|f| (gallery.clone(), f)).collect());
                match placed {
                    Some(old_order) => Edit::Batch(vec![aside, old_order]),
                    None => aside,
                }
            }
            Edit::Imported { title, tags, pictures } => {
                let title = crate::organise::clean_title(title);
                let made = self.import_bytes(&title, tags, pictures)?;
                done = usize::from(made.is_some());
                Edit::TrashGalleries(made.into_iter().collect())
            }
            Edit::Collage {
                source,
                title,
                recipe,
                pictures,
                into,
            } => return self.apply_collage(source, title, recipe, pictures, into.as_deref()),
        };
        Ok(Applied {
            undo,
            done,
            skipped: edit.len().saturating_sub(done),
            already,
            stopped,
        })
    }

    /// Each part in turn; the undo runs the parts' undos in reverse. A part that stops (or fails after something was
    /// done) stops the batch there, as within one edit.
    fn apply_batch(&self, edit: &Edit, parts: &[Edit], now_ms: u64) -> Result<Applied, LibraryError> {
        let (mut undos, mut done, mut already, mut stopped) = (Vec::new(), 0, 0, None);
        for part in parts {
            match self.apply(part, now_ms) {
                Ok(a) => {
                    done += a.done;
                    already += a.already;
                    if !a.undo.is_empty() {
                        undos.push(a.undo);
                    }
                    if a.stopped.is_some() {
                        stopped = a.stopped;
                        break;
                    }
                }
                Err(e) => {
                    stopped = Some(stop(e, done)?);
                    break;
                }
            }
        }
        undos.reverse();
        Ok(Applied {
            undo: Edit::Batch(undos),
            done,
            skipped: edit.len().saturating_sub(done),
            already,
            stopped,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{Edit, OpenLibrary};
    use crate::gallery::STAR_WRITES;
    use std::time::{Duration, SystemTime};

    #[test]
    fn stars_one_write_per_gallery() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let dir = data.join("images/big");
        std::fs::create_dir_all(&dir).unwrap();
        let files: Vec<String> = (0..500).map(|i| format!("{i:012x}.png")).collect();
        for f in &files {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let starred = dir.join("starred.json");
        std::fs::write(&starred, b"[]").unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::open(&starred).unwrap().set_modified(long_ago).unwrap();
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        lib.sync().unwrap();

        STAR_WRITES.with(|w| w.set(0));
        let edit = Edit::Stars(files.iter().map(|f| ("big".to_string(), f.clone(), true)).collect());
        let applied = lib.apply(&edit, 0).unwrap();
        assert_eq!((applied.done, applied.skipped), (500, 0));
        assert_eq!(
            STAR_WRITES.with(std::cell::Cell::get),
            1,
            "one write for the whole batch"
        );
        assert!(std::fs::metadata(&starred).unwrap().modified().unwrap() > long_ago);
        insta::assert_snapshot!(std::fs::read_to_string(&starred).unwrap());
        let pictures = lib.pictures("big").unwrap();
        assert_eq!(pictures.iter().filter(|p| p.starred).count(), 500);

        // and back: one more write
        lib.apply(&applied.undo, 0).unwrap();
        assert_eq!(STAR_WRITES.with(std::cell::Cell::get), 2);
        assert!(lib.pictures("big").unwrap().iter().all(|p| !p.starred));
    }

    #[test]
    fn batch_undo_reverses() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images/g")).unwrap();
        std::fs::write(data.join("images/g/aaaaaaaaaaaa.png"), b"x").unwrap();
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        lib.sync().unwrap();
        let star = Edit::Stars(vec![("g".into(), "aaaaaaaaaaaa.png".into(), true)]);
        let batch = Edit::Batch(vec![
            Edit::Note("g".into(), "one".into()),
            star,
            Edit::Note("g".into(), "two".into()),
        ]);
        let a = lib.apply(&batch, 0).unwrap();
        assert_eq!(
            a.undo,
            Edit::Batch(vec![
                Edit::Note("g".into(), "one".into()),
                Edit::Stars(vec![("g".into(), "aaaaaaaaaaaa.png".into(), false)]),
                Edit::Note("g".into(), String::new()),
            ]),
            "the parts' undos, last first"
        );
        lib.apply(&a.undo, 0).unwrap();
        let g = lib.galleries().unwrap().pop().unwrap();
        assert_eq!(g.note, None, "the first note's undo ran last");
        assert!(!lib.pictures("g").unwrap()[0].starred);
    }

    #[test]
    fn len_and_empty() {
        assert!(Edit::Stars(Vec::new()).is_empty());
        let e = Edit::SetAside(vec![("a".into(), "aaaaaaaaaaaa.png".into()); 3]);
        assert_eq!((e.len(), e.is_empty()), (3, false));
        assert_eq!(Edit::RestoreGalleries(vec!["x".into()]).len(), 1);
    }

    #[test]
    fn bad_names_refused_before_anything() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images/a")).unwrap();
        std::fs::write(data.join("images/a/aaaaaaaaaaaa.png"), b"x").unwrap();
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        let e = Edit::SetAside(vec![
            ("a".into(), "aaaaaaaaaaaa.png".into()),
            ("a".into(), "../x.png".into()),
        ]);
        assert!(lib.apply(&e, 0).is_err());
        assert!(data.join("images/a/aaaaaaaaaaaa.png").is_file());
        assert!(lib.apply(&Edit::RestoreGalleries(vec!["junk".into()]), 0).is_err());
        assert!(lib.apply(&Edit::TrashGalleries(vec!["A".into()]), 0).is_err());
    }
}
